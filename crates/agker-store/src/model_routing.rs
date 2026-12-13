//! Provider profiles and explicit per-agent model routes.
//!
//! Call `model_routing_init` after the settings schema exists. Authenticate writes and
//! discovery at the RPC boundary. Only `ProviderDto` and `AgentModelRoute` are wire
//! responses; `ProviderSecret` is server-only and intentionally cannot be serialized.

use std::{
    fmt,
    net::{Ipv4Addr, Ipv6Addr},
};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::Store;

const MAX_ID: usize = 128;
const MAX_NAME: usize = 256;
const MAX_URL: usize = 2048;
const MAX_KEY: usize = 4096;
const MAX_MODEL: usize = 256;
const LEGACY_MARKER: &str = "legacy_provider_v1";

/// The complete public provider response: no secret, hint, revision or timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDto {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub upstream_kind: String,
    pub enabled: bool,
    pub has_key: bool,
}

/// Full editable profile; a missing id creates a profile, an id edits an existing one.
/// Blank (including whitespace-only) API keys retain the previously stored key.
/// No Serialize or Debug implementation: this input contains a secret.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSave {
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub upstream_kind: String,
    #[serde(default)]
    pub api_key: String,
    pub enabled: bool,
}

/// Server-only configuration for discovery/execution. Never use this as an RPC response.
/// `revision` is an opaque nonsecret token changed whenever routing configuration changes.
pub struct ProviderSecret {
    pub id: String,
    pub base_url: String,
    pub upstream_kind: String,
    pub enabled: bool,
    pub api_key: String,
    pub revision: String,
}

impl fmt::Debug for ProviderSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderSecret")
            .field("id", &self.id)
            .field("api_key", &"[REDACTED]")
            .field("enabled", &self.enabled)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// Explicit binding. Empty providerId clears a binding and returns an empty modelId.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentModelRoute {
    pub agent: String,
    pub provider_id: String,
    #[serde(default)]
    pub model_id: String,
}

/// Domain errors have static, safe messages and never echo supplied configuration.
#[derive(Debug)]
pub enum ModelRoutingError {
    Database(rusqlite::Error),
    InvalidInput(&'static str),
    ProviderNotFound,
    ProviderDisabled,
    ProviderInUse,
    UnsupportedAgent,
}

impl fmt::Display for ModelRoutingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Database(_) => "model routing storage operation failed",
            Self::InvalidInput(message) => message,
            Self::ProviderNotFound => "provider not found",
            Self::ProviderDisabled => "provider is disabled",
            Self::ProviderInUse => {
                "provider is referenced by an agent route; clear the route first"
            }
            Self::UnsupportedAgent => "agent has no supported third-party provider adapter",
        })
    }
}

impl std::error::Error for ModelRoutingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for ModelRoutingError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

type Result<T> = std::result::Result<T, ModelRoutingError>;

/// Initializes tables and imports valid legacy provider.* settings exactly once.
/// Invalid/incomplete legacy settings are left untouched and are not made executable.
/// The marker is recorded even when there is nothing valid to import, so later edits
/// to the obsolete settings cannot resurrect a removed provider. No route is inferred:
/// the legacy settings do not identify a model.
pub fn model_routing_init(conn: &Connection) -> rusqlite::Result<()> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS model_providers (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            base_url TEXT NOT NULL,
            upstream_kind TEXT NOT NULL CHECK(upstream_kind IN ('openai_chat','openai_responses','anthropic')),
            enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
            api_key TEXT NOT NULL,
            revision TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS agent_model_routes (
            agent TEXT PRIMARY KEY NOT NULL CHECK(agent IN ('claude','codex')),
            provider_id TEXT NOT NULL REFERENCES model_providers(id) ON DELETE RESTRICT,
            model_id TEXT NOT NULL CHECK(length(trim(model_id)) > 0)
        );
        CREATE INDEX IF NOT EXISTS agent_model_routes_by_provider ON agent_model_routes(provider_id);
        CREATE TABLE IF NOT EXISTS model_routing_migrations (
            name TEXT PRIMARY KEY NOT NULL
        );
        CREATE TABLE IF NOT EXISTS model_routing_metadata (
            name TEXT PRIMARY KEY NOT NULL,
            value TEXT
        );",
    )?;
    let migrated: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM model_routing_migrations WHERE name=?1)",
        [LEGACY_MARKER],
        |row| row.get(0),
    )?;
    let existing_default: Option<Option<String>> = tx
        .query_row(
            "SELECT value FROM model_routing_metadata WHERE name='legacy_default_provider'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if existing_default.is_none() {
        let imported_id = if migrated {
            // The v1 marker never recorded profile identity, so don't infer it from editable rows.
            None
        } else {
            migrate_legacy(&tx)?
        };
        let configured: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key='provider.base_url' AND trim(value)<>'')",
            [],
            |row| row.get(0),
        )?;
        // Store NULL for clean installs and an empty ID for ambiguous legacy config.
        let default_id = imported_id.or_else(|| configured.then(String::new));
        tx.execute(
            "INSERT INTO model_routing_metadata(name,value) VALUES('legacy_default_provider',?1)",
            [default_id],
        )?;
    }
    if !migrated {
        tx.execute(
            "INSERT INTO model_routing_migrations(name) VALUES(?1)",
            [LEGACY_MARKER],
        )?;
    }
    tx.commit()
}

fn migrate_legacy(conn: &Connection) -> rusqlite::Result<Option<String>> {
    let setting = |key: &str| -> rusqlite::Result<Option<String>> {
        conn.query_row("SELECT value FROM settings WHERE key=?1", [key], |row| {
            row.get(0)
        })
        .optional()
    };
    let Some(base_url) = setting("provider.base_url")? else {
        return Ok(None);
    };
    let kind = setting("provider.kind")?.unwrap_or_else(|| "openai_chat".into());
    // Older parsers accepted these aliases; all new writes use canonical spellings.
    let upstream_kind = match kind.as_str() {
        "open_ai_chat" => "openai_chat".to_string(),
        "open_ai_responses" => "openai_responses".to_string(),
        _ => kind,
    };
    let edit = ProviderSave {
        id: None,
        name: "Legacy provider".into(),
        base_url,
        upstream_kind,
        api_key: setting("provider.api_key")?.unwrap_or_default(),
        enabled: setting("provider.enabled")?.as_deref() != Some("0"),
    };
    if validate_provider(&edit).is_err() {
        return Ok(None);
    }
    let provider_id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO model_providers(id,name,base_url,upstream_kind,enabled,api_key,revision)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![
            provider_id,
            edit.name.trim(),
            edit.base_url.trim(),
            edit.upstream_kind,
            edit.enabled,
            edit.api_key.trim(),
            uuid::Uuid::new_v4().to_string()
        ],
    )?;
    Ok(Some(provider_id))
}

impl Store {
    /// Explicit startup hook; must be called before model routing methods.
    pub fn model_routing_init(&self) -> rusqlite::Result<()> {
        model_routing_init(&self.conn)
    }

    /// Creates/updates a complete profile. Validation, key preservation and writes are atomic.
    pub fn save_provider(&self, edit: &ProviderSave) -> Result<ProviderDto> {
        validate_provider(edit)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let previous = match &edit.id {
            Some(id) => Some(secret_from(&tx, id)?.ok_or(ModelRoutingError::ProviderNotFound)?),
            None => None,
        };
        let id = edit
            .id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let api_key = if edit.api_key.trim().is_empty() {
            previous.as_ref().map_or("", |old| old.api_key.as_str())
        } else {
            edit.api_key.trim()
        };
        let revision = match &previous {
            Some(old)
                if old.base_url == edit.base_url.trim()
                    && old.upstream_kind == edit.upstream_kind
                    && old.enabled == edit.enabled
                    && old.api_key == api_key =>
            {
                old.revision.clone()
            }
            _ => uuid::Uuid::new_v4().to_string(),
        };
        tx.execute(
            "INSERT INTO model_providers(id,name,base_url,upstream_kind,enabled,api_key,revision)
             VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name,base_url=excluded.base_url,
             upstream_kind=excluded.upstream_kind,enabled=excluded.enabled,
             api_key=excluded.api_key,revision=excluded.revision",
            params![
                id,
                edit.name.trim(),
                edit.base_url.trim(),
                edit.upstream_kind,
                edit.enabled,
                api_key,
                revision
            ],
        )?;
        let dto = ProviderDto {
            id,
            name: edit.name.trim().into(),
            base_url: edit.base_url.trim().into(),
            upstream_kind: edit.upstream_kind.clone(),
            enabled: edit.enabled,
            has_key: !api_key.is_empty(),
        };
        tx.commit()?;
        Ok(dto)
    }

    /// Lists only redacted public DTOs; does not materialize keys in application memory.
    pub fn list_providers(&self) -> Result<Vec<ProviderDto>> {
        let mut statement = self.conn.prepare(
            "SELECT id,name,base_url,upstream_kind,enabled,(length(api_key)>0)
             FROM model_providers ORDER BY name COLLATE NOCASE,id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ProviderDto {
                id: row.get(0)?,
                name: row.get(1)?,
                base_url: row.get(2)?,
                upstream_kind: row.get(3)?,
                enabled: row.get(4)?,
                has_key: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Returns the imported profile ID, retained even after deletion.
    /// An empty ID requires explicit routing for an unbound legacy configuration.
    /// `None` allows native routing when no legacy provider was configured.
    pub fn legacy_default_provider_id(&self) -> Result<Option<String>> {
        Ok(self.conn.query_row(
            "SELECT value FROM model_routing_metadata WHERE name='legacy_default_provider'",
            [],
            |row| row.get(0),
        )?)
    }

    /// Retrieves server-only configuration, including disabled profiles for editing.
    /// Execution callers must reject `None` and `enabled == false`, not fall back to native auth.
    pub fn provider_secret(&self, id: &str) -> Result<Option<ProviderSecret>> {
        validate_id(id)?;
        Ok(secret_from(&self.conn, id)?)
    }

    /// Deletes an unreferenced profile. A referenced (even disabled) profile is rejected.
    pub fn delete_provider(&self, id: &str) -> Result<()> {
        validate_id(id)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let referenced: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_model_routes WHERE provider_id=?1)",
            [id],
            |row| row.get(0),
        )?;
        if referenced {
            return Err(ModelRoutingError::ProviderInUse);
        }
        if tx.execute("DELETE FROM model_providers WHERE id=?1", [id])? == 0 {
            return Err(ModelRoutingError::ProviderNotFound);
        }
        tx.commit()?;
        Ok(())
    }

    /// Returns all explicit bindings, including bindings whose provider was later disabled.
    pub fn get_agent_model_routes(&self) -> Result<Vec<AgentModelRoute>> {
        let mut statement = self
            .conn
            .prepare("SELECT agent,provider_id,model_id FROM agent_model_routes ORDER BY agent")?;
        let rows = statement.query_map([], route_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Returns a saved binding; absence alone means native/default routing is permissible.
    pub fn get_agent_model_route(&self, agent: &str) -> Result<Option<AgentModelRoute>> {
        validate_agent(agent)?;
        Ok(self
            .conn
            .query_row(
                "SELECT agent,provider_id,model_id FROM agent_model_routes WHERE agent=?1",
                [agent],
                route_from_row,
            )
            .optional()?)
    }

    /// Sets a binding to an enabled provider and nonempty model, or clears it with providerId="".
    /// Agent/upstream protocol compatibility must also be enforced by the execution adapter.
    pub fn set_agent_model_route(&self, route: &AgentModelRoute) -> Result<AgentModelRoute> {
        validate_agent(&route.agent)?;
        if route.provider_id.is_empty() {
            self.clear_agent_model_route(&route.agent)?;
            return Ok(AgentModelRoute {
                agent: route.agent.clone(),
                provider_id: String::new(),
                model_id: String::new(),
            });
        }
        validate_id(&route.provider_id)?;
        text(
            &route.model_id,
            MAX_MODEL,
            "modelId must be nonempty and at most 256 bytes",
        )?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let enabled: Option<bool> = tx
            .query_row(
                "SELECT enabled FROM model_providers WHERE id=?1",
                [&route.provider_id],
                |row| row.get(0),
            )
            .optional()?;
        match enabled {
            None => return Err(ModelRoutingError::ProviderNotFound),
            Some(false) => return Err(ModelRoutingError::ProviderDisabled),
            Some(true) => (),
        }
        let saved = AgentModelRoute {
            agent: route.agent.clone(),
            provider_id: route.provider_id.clone(),
            model_id: route.model_id.trim().into(),
        };
        tx.execute(
            "INSERT INTO agent_model_routes(agent,provider_id,model_id) VALUES(?1,?2,?3)
             ON CONFLICT(agent) DO UPDATE SET provider_id=excluded.provider_id,model_id=excluded.model_id",
            params![saved.agent, saved.provider_id, saved.model_id],
        )?;
        tx.commit()?;
        Ok(saved)
    }

    /// Idempotently clears one supported agent's binding.
    pub fn clear_agent_model_route(&self, agent: &str) -> Result<()> {
        validate_agent(agent)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM agent_model_routes WHERE agent=?1", [agent])?;
        tx.commit()?;
        Ok(())
    }
}

fn secret_from(conn: &Connection, id: &str) -> rusqlite::Result<Option<ProviderSecret>> {
    conn.query_row(
        "SELECT id,base_url,upstream_kind,enabled,api_key,revision FROM model_providers WHERE id=?1",
        [id], |row| Ok(ProviderSecret {
            id: row.get(0)?, base_url: row.get(1)?, upstream_kind: row.get(2)?,
            enabled: row.get(3)?, api_key: row.get(4)?, revision: row.get(5)?,
        }),
    ).optional()
}

fn route_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentModelRoute> {
    Ok(AgentModelRoute {
        agent: row.get(0)?,
        provider_id: row.get(1)?,
        model_id: row.get(2)?,
    })
}

fn text(value: &str, max: usize, error: &'static str) -> Result<()> {
    if value.trim().is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(ModelRoutingError::InvalidInput(error));
    }
    Ok(())
}

fn validate_id(id: &str) -> Result<()> {
    text(id, MAX_ID, "id must be nonempty and at most 128 bytes")?;
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(ModelRoutingError::InvalidInput(
            "id contains unsupported characters",
        ));
    }
    Ok(())
}

fn validate_agent(agent: &str) -> Result<()> {
    // Mirrors agker-agents capabilities; store deliberately has no dependency on agents.
    if !matches!(agent, "claude" | "codex") {
        return Err(ModelRoutingError::UnsupportedAgent);
    }
    Ok(())
}

fn validate_provider(edit: &ProviderSave) -> Result<()> {
    if let Some(id) = &edit.id {
        validate_id(id)?;
    }
    text(
        &edit.name,
        MAX_NAME,
        "name must be nonempty and at most 256 bytes",
    )?;
    text(
        &edit.base_url,
        MAX_URL,
        "baseUrl must be nonempty and at most 2048 bytes",
    )?;
    validate_url(edit.base_url.trim())?;
    if !matches!(
        edit.upstream_kind.as_str(),
        "openai_chat" | "openai_responses" | "anthropic"
    ) {
        return Err(ModelRoutingError::InvalidInput("unsupported upstream kind"));
    }
    if edit.api_key.len() > MAX_KEY
        || (!edit.api_key.trim().is_empty() && edit.api_key.chars().any(char::is_control))
    {
        return Err(ModelRoutingError::InvalidInput(
            "apiKey exceeds 4096 bytes or contains control characters",
        ));
    }
    Ok(())
}

fn validate_url(url: &str) -> Result<()> {
    let invalid = || {
        ModelRoutingError::InvalidInput(
            "baseUrl must be an absolute http(s) URL without credentials, query or fragment",
        )
    };
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(invalid)?;
    // Conservative ASCII grammar without a new dependency. Reject browser backslash
    // normalization, ambiguous authority escapes and credentials before passing to HTTP clients.
    if !url.is_ascii()
        || url
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        || url.contains(['\\', '?', '#'])
    {
        return Err(invalid());
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.is_empty() || authority.contains(['@', '%']) {
        return Err(invalid());
    }
    let (host, port) = if let Some(ipv6) = authority.strip_prefix('[') {
        let (ip, suffix) = ipv6.split_once(']').ok_or_else(invalid)?;
        ip.parse::<Ipv6Addr>().map_err(|_| invalid())?;
        let port = if suffix.is_empty() {
            None
        } else {
            Some(suffix.strip_prefix(':').ok_or_else(invalid)?)
        };
        (None, port)
    } else {
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        (Some(host), port)
    };
    if let Some(host) = host {
        let host = host.strip_suffix('.').unwrap_or(host);
        if host.is_empty()
            || host.len() > 253
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(invalid());
        }
        if host.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && host.parse::<Ipv4Addr>().is_err()
        {
            return Err(invalid());
        }
    }
    if let Some(port) = port
        && (port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok().is_none_or(|p| p == 0))
    {
        return Err(invalid());
    }
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%'
            && !(bytes.next().is_some_and(|b| b.is_ascii_hexdigit())
                && bytes.next().is_some_and(|b| b.is_ascii_hexdigit()))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let store = Store::open_memory().unwrap();
        store.model_routing_init().unwrap();
        store
    }

    fn legacy_store() -> Store {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL)")
            .unwrap();
        Store { conn }
    }

    fn edit() -> ProviderSave {
        ProviderSave {
            id: None,
            name: "Fixture provider".into(),
            base_url: "https://example.invalid/v1".into(),
            upstream_kind: "openai_chat".into(),
            api_key: "fixture-secret-not-a-real-key".into(),
            enabled: true,
        }
    }

    fn route(id: &str) -> AgentModelRoute {
        AgentModelRoute {
            agent: "claude".into(),
            provider_id: id.into(),
            model_id: "fixture-model".into(),
        }
    }

    #[test]
    fn legacy_migration_is_idempotent_and_does_not_modify_settings() {
        let store = legacy_store();
        store
            .set_settings(&[
                ("provider.base_url", "https://example.invalid/v1"),
                ("provider.api_key", "fixture-legacy"),
                ("provider.kind", "open_ai_responses"),
                ("provider.enabled", "0"),
            ])
            .unwrap();
        let before = store.provider_settings().unwrap();
        store.model_routing_init().unwrap();
        store.model_routing_init().unwrap();
        let providers = store.list_providers().unwrap();
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].upstream_kind, "openai_responses");
        assert!(!providers[0].enabled);
        assert!(providers[0].has_key);
        assert_eq!(
            store
                .provider_secret(&providers[0].id)
                .unwrap()
                .unwrap()
                .api_key,
            "fixture-legacy"
        );
        assert_eq!(store.provider_settings().unwrap(), before);
        assert!(store.get_agent_model_routes().unwrap().is_empty());
        store.delete_provider(&providers[0].id).unwrap();
        store.model_routing_init().unwrap();
        assert!(store.list_providers().unwrap().is_empty());
    }

    #[test]
    fn legacy_default_binding_survives_disable_delete_and_reopen() {
        let path = std::env::temp_dir().join(format!("agker-legacy-{}.db", uuid::Uuid::new_v4()));
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL)")
            .unwrap();
        let store = Store { conn };
        store
            .set_settings(&[
                ("provider.base_url", "https://legacy.invalid/v1"),
                ("provider.api_key", "legacy-fixture-key"),
                ("provider.kind", "open_ai_chat"),
            ])
            .unwrap();
        store.model_routing_init().unwrap();
        let id = store.legacy_default_provider_id().unwrap().unwrap();
        assert!(store.provider_secret(&id).unwrap().unwrap().enabled);
        let mut input = edit();
        input.id = Some(id.clone());
        input.enabled = false;
        input.api_key.clear();
        store.save_provider(&input).unwrap();
        drop(store);
        let store = Store::open(path.to_str().unwrap()).unwrap();
        assert_eq!(
            store.legacy_default_provider_id().unwrap().as_deref(),
            Some(id.as_str())
        );
        assert!(!store.provider_secret(&id).unwrap().unwrap().enabled);
        store.delete_provider(&id).unwrap();
        store.set_setting("provider.enabled", "1").unwrap();
        drop(store);
        let store = Store::open(path.to_str().unwrap()).unwrap();
        assert_eq!(
            store.legacy_default_provider_id().unwrap().as_deref(),
            Some(id.as_str())
        );
        assert!(store.provider_secret(&id).unwrap().is_none());
        assert!(store.list_providers().unwrap().is_empty());
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn already_migrated_marker_never_guesses_or_recreates_default() {
        for original_exists in [true, false] {
            let store = legacy_store();
            store
                .set_settings(&[
                    ("provider.base_url", "https://legacy.invalid/v1"),
                    ("provider.api_key", "legacy-fixture-key"),
                ])
                .unwrap();
            store.model_routing_init().unwrap();
            let id = store.legacy_default_provider_id().unwrap().unwrap();
            if !original_exists {
                store.delete_provider(&id).unwrap();
            }
            // Model the schema installed by the old migration implementation.
            store
                .conn
                .execute_batch("DROP TABLE model_routing_metadata")
                .unwrap();
            store.model_routing_init().unwrap();
            assert_eq!(
                store.legacy_default_provider_id().unwrap().as_deref(),
                Some("")
            );
            assert_eq!(
                store.list_providers().unwrap().len(),
                usize::from(original_exists)
            );
            store.model_routing_init().unwrap();
            assert_eq!(
                store.legacy_default_provider_id().unwrap().as_deref(),
                Some("")
            );
        }
    }

    #[test]
    fn clean_database_cannot_gain_a_default_from_obsolete_settings() {
        let store = store();
        assert!(store.legacy_default_provider_id().unwrap().is_none());
        store
            .set_settings(&[
                ("provider.base_url", "https://obsolete.invalid/v1"),
                ("provider.api_key", "obsolete-fixture-key"),
            ])
            .unwrap();
        store.model_routing_init().unwrap();
        assert!(store.legacy_default_provider_id().unwrap().is_none());
        assert!(store.list_providers().unwrap().is_empty());
        store
            .conn
            .execute("DELETE FROM model_routing_metadata", [])
            .unwrap();
        assert!(matches!(
            store.legacy_default_provider_id(),
            Err(ModelRoutingError::Database(_))
        ));
    }

    #[test]
    fn empty_or_invalid_legacy_settings_are_not_imported_later() {
        for base in [
            None,
            Some(""),
            Some("file:///tmp/provider"),
            Some("https://user:secret@example.invalid"),
        ] {
            let store = legacy_store();
            if let Some(base) = base {
                store.set_setting("provider.base_url", base).unwrap();
            }
            store.model_routing_init().unwrap();
            store
                .set_setting("provider.base_url", "https://example.invalid")
                .unwrap();
            store.model_routing_init().unwrap();
            assert!(store.list_providers().unwrap().is_empty());
        }
    }

    #[test]
    fn save_and_list_have_exact_redacted_camel_case_fields() {
        let store = store();
        let provider = store.save_provider(&edit()).unwrap();
        let expected = serde_json::json!({"id": provider.id, "name": "Fixture provider", "baseUrl": "https://example.invalid/v1",
            "upstreamKind": "openai_chat", "enabled": true, "hasKey": true});
        assert_eq!(serde_json::to_value(&provider).unwrap(), expected);
        assert_eq!(
            serde_json::to_value(store.list_providers().unwrap()).unwrap(),
            serde_json::json!([expected])
        );
        let secret = store.provider_secret(&provider.id).unwrap().unwrap();
        assert!(!format!("{secret:?}").contains("fixture-secret"));
    }

    #[test]
    fn blank_keys_preserve_secret_and_metadata_only_edits_preserve_revision() {
        let store = store();
        let mut edit = edit();
        let provider = store.save_provider(&edit).unwrap();
        let before = store.provider_secret(&provider.id).unwrap().unwrap();
        edit.id = Some(provider.id.clone());
        edit.api_key = " \t\n".into();
        edit.name = "Renamed".into();
        store.save_provider(&edit).unwrap();
        let after = store.provider_secret(&provider.id).unwrap().unwrap();
        assert_eq!(after.api_key, before.api_key);
        assert_eq!(after.revision, before.revision);
    }

    #[test]
    fn endpoint_kind_enabled_and_key_changes_rotate_revision() {
        let store = store();
        let mut edit = edit();
        edit.id = Some(store.save_provider(&edit).unwrap().id);
        let id = edit.id.clone().unwrap();
        for change in 0..4 {
            let before = store.provider_secret(&id).unwrap().unwrap().revision;
            match change {
                0 => edit.api_key = "fixture-replacement".into(),
                1 => edit.base_url = "http://localhost:4321/v1".into(),
                2 => edit.upstream_kind = "anthropic".into(),
                _ => edit.enabled = false,
            }
            store.save_provider(&edit).unwrap();
            assert_ne!(
                store.provider_secret(&id).unwrap().unwrap().revision,
                before
            );
        }
    }

    #[test]
    fn multiple_profiles_and_agent_bindings_are_independent() {
        let store = store();
        let first = store.save_provider(&edit()).unwrap();
        let second = store.save_provider(&edit()).unwrap();
        store.set_agent_model_route(&route(&first.id)).unwrap();
        let mut codex = route(&second.id);
        codex.agent = "codex".into();
        codex.model_id = "another-model".into();
        store.set_agent_model_route(&codex).unwrap();
        assert_eq!(store.list_providers().unwrap().len(), 2);
        assert_eq!(
            store.get_agent_model_routes().unwrap(),
            vec![route(&first.id), codex]
        );
    }

    #[test]
    fn invalid_provider_inputs_are_rejected_without_writes_or_secret_echoes() {
        let store = store();
        for invalid in 0..9 {
            let mut edit = edit();
            match invalid {
                0 => edit.name = " ".into(),
                1 => edit.name = "a".repeat(MAX_NAME + 1),
                2 => edit.base_url = "a".repeat(MAX_URL + 1),
                3 => edit.upstream_kind = "unknown".into(),
                4 => edit.api_key = "a".repeat(MAX_KEY + 1),
                5 => edit.api_key = "fixture\r\nsecret".into(),
                6 => edit.name = "fixture\0secret".into(),
                7 => edit.id = Some("../invalid".into()),
                _ => edit.id = Some("a".repeat(MAX_ID + 1)),
            }
            let error = store.save_provider(&edit).unwrap_err();
            assert!(!error.to_string().contains("fixture-secret"));
        }
        assert!(store.list_providers().unwrap().is_empty());
    }

    #[test]
    fn url_validation_rejects_credentials_ambiguous_authorities_and_bad_schemes() {
        let store = store();
        for url in [
            "",
            "ftp://example.invalid",
            "https:///missing",
            "https://user:fixture-secret@example.invalid/v1",
            "https://@example.invalid",
            "https://user%40example.invalid",
            "https://example.invalid\\@evil.invalid",
            "https://example.invalid:0",
            "https://example.invalid:65536",
            "https://example.invalid:bad",
            "https://example.invalid?key=fixture-secret",
            "https://example.invalid/#fragment",
            "https://example.invalid/a b",
            "https://[invalid]",
            "https://[::1]suffix",
            "https://example.invalid/%GG",
            "https://-invalid.test",
            "https://127.0.0.999",
        ] {
            let mut edit = edit();
            edit.base_url = url.into();
            assert!(
                matches!(
                    store.save_provider(&edit),
                    Err(ModelRoutingError::InvalidInput(_))
                ),
                "accepted {url}"
            );
        }
    }

    #[test]
    fn accepts_http_https_ipv6_and_all_supported_upstream_kinds_without_contact() {
        let store = store();
        for (url, kind) in [
            ("https://example.invalid/v1", "openai_chat"),
            ("http://localhost:4321/v1", "openai_responses"),
            ("http://[::1]:4321/v1", "anthropic"),
        ] {
            let mut edit = edit();
            edit.base_url = url.into();
            edit.upstream_kind = kind.into();
            edit.api_key.clear();
            assert!(!store.save_provider(&edit).unwrap().has_key);
        }
    }

    #[test]
    fn rejected_update_leaves_prior_profile_and_key_intact() {
        let store = store();
        let mut edit = edit();
        let provider = store.save_provider(&edit).unwrap();
        let before = store.provider_secret(&provider.id).unwrap().unwrap();
        edit.id = Some(provider.id.clone());
        edit.api_key = "fixture-replacement".into();
        edit.base_url = "javascript:invalid".into();
        assert!(store.save_provider(&edit).is_err());
        let after = store.provider_secret(&provider.id).unwrap().unwrap();
        assert_eq!(
            (after.base_url, after.api_key, after.revision),
            (before.base_url, before.api_key, before.revision)
        );
    }

    #[test]
    fn delete_referenced_provider_is_rejected_until_routes_are_cleared() {
        let store = store();
        let provider = store.save_provider(&edit()).unwrap();
        store.set_agent_model_route(&route(&provider.id)).unwrap();
        assert!(matches!(
            store.delete_provider(&provider.id),
            Err(ModelRoutingError::ProviderInUse)
        ));
        store.clear_agent_model_route("claude").unwrap();
        store.delete_provider(&provider.id).unwrap();
        assert!(store.provider_secret(&provider.id).unwrap().is_none());
        assert!(matches!(
            store.delete_provider(&provider.id),
            Err(ModelRoutingError::ProviderNotFound)
        ));
    }

    #[test]
    fn route_set_replaces_and_empty_provider_clears_idempotently() {
        let store = store();
        let provider = store.save_provider(&edit()).unwrap();
        let mut route = route(&provider.id);
        store.set_agent_model_route(&route).unwrap();
        route.model_id = "manual-model".into();
        assert_eq!(store.set_agent_model_route(&route).unwrap(), route);
        assert_eq!(
            store.get_agent_model_route("claude").unwrap(),
            Some(route.clone())
        );
        assert_eq!(
            serde_json::to_value(&route).unwrap(),
            serde_json::json!({"agent":"claude", "providerId": provider.id, "modelId":"manual-model"})
        );
        route.provider_id.clear();
        let cleared = store.set_agent_model_route(&route).unwrap();
        assert_eq!(cleared.model_id, "");
        store.clear_agent_model_route("claude").unwrap();
        assert!(store.get_agent_model_routes().unwrap().is_empty());
    }

    #[test]
    fn invalid_routes_do_not_replace_existing_route() {
        let store = store();
        let provider = store.save_provider(&edit()).unwrap();
        let saved = route(&provider.id);
        store.set_agent_model_route(&saved).unwrap();
        for invalid in 0..6 {
            let mut route = saved.clone();
            match invalid {
                0 => route.model_id = " ".into(),
                1 => route.model_id = "a".repeat(MAX_MODEL + 1),
                2 => route.model_id = "bad\0model".into(),
                3 => route.provider_id = "missing".into(),
                4 => route.agent = "gemini".into(),
                _ => route.agent = "unknown".into(),
            }
            assert!(store.set_agent_model_route(&route).is_err());
        }
        assert_eq!(store.get_agent_model_route("claude").unwrap(), Some(saved));
    }

    #[test]
    fn disabling_provider_retains_explicit_route_and_rejects_new_bindings() {
        let store = store();
        let mut edit = edit();
        let provider = store.save_provider(&edit).unwrap();
        let saved = route(&provider.id);
        store.set_agent_model_route(&saved).unwrap();
        edit.id = Some(provider.id.clone());
        edit.enabled = false;
        store.save_provider(&edit).unwrap();
        assert!(
            !store
                .provider_secret(&provider.id)
                .unwrap()
                .unwrap()
                .enabled
        );
        assert_eq!(
            store.get_agent_model_route("claude").unwrap(),
            Some(saved.clone())
        );
        assert!(matches!(
            store.set_agent_model_route(&saved),
            Err(ModelRoutingError::ProviderDisabled)
        ));
        assert!(matches!(
            store.delete_provider(&provider.id),
            Err(ModelRoutingError::ProviderInUse)
        ));
    }

    #[test]
    fn orphaned_route_reports_missing_provider_without_native_fallback() {
        let store = store();
        // Simulates a database damaged outside this module (foreign keys were not enforced),
        // not a state any Store method can create.
        store
            .conn
            .execute_batch(
                "PRAGMA foreign_keys=OFF;
                 INSERT INTO agent_model_routes(agent,provider_id,model_id)
                 VALUES('claude','missing-provider','fixture-model');",
            )
            .unwrap();
        assert_eq!(
            store.get_agent_model_route("claude").unwrap(),
            Some(AgentModelRoute {
                agent: "claude".into(),
                provider_id: "missing-provider".into(),
                model_id: "fixture-model".into()
            })
        );
        assert!(store.provider_secret("missing-provider").unwrap().is_none());
        assert!(matches!(
            store.set_agent_model_route(&route("missing-provider")),
            Err(ModelRoutingError::ProviderNotFound)
        ));
    }

    #[test]
    fn edits_with_unknown_ids_do_not_create_profiles() {
        let store = store();
        let mut edit = edit();
        edit.id = Some("missing".into());
        assert!(matches!(
            store.save_provider(&edit),
            Err(ModelRoutingError::ProviderNotFound)
        ));
        assert!(store.list_providers().unwrap().is_empty());
    }
}
