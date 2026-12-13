//! Validated appearance settings and conversation management.
use crate::{Conversation, Store, now};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug)]
pub enum BackendError {
    InvalidInput(String),
    NotFound,
    Busy,
    Database(rusqlite::Error),
}
impl From<rusqlite::Error> for BackendError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}
impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(message) => f.write_str(message),
            Self::NotFound => f.write_str("conversation not found"),
            Self::Busy => f.write_str("conversation has a running chat or task"),
            Self::Database(_) => f.write_str("could not persist or read backend data"),
        }
    }
}
impl std::error::Error for BackendError {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AppearanceSettings {
    pub palette: String,
    pub mode: String,
    pub density: String,
    pub font_scale: f64,
    pub contrast: String,
    pub motion: String,
    pub message_width: String,
    pub rounding: String,
}
impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            palette: "terracotta".into(),
            mode: "system".into(),
            density: "comfortable".into(),
            font_scale: 1.0,
            contrast: "standard".into(),
            motion: "system".into(),
            message_width: "comfortable".into(),
            rounding: "subtle".into(),
        }
    }
}
impl AppearanceSettings {
    fn patch(&mut self, patch: &Value) -> Result<(), BackendError> {
        let invalid = |message: &str| BackendError::InvalidInput(message.into());
        let fields = patch
            .as_object()
            .ok_or_else(|| invalid("settings must be an object"))?;
        for (key, value) in fields {
            match key.as_str() {
                "palette" => {
                    let value = value
                        .as_str()
                        .filter(|s| {
                            matches!(
                                *s,
                                "terracotta" | "indigo" | "nord" | "paper" | "catppuccin"
                            )
                        })
                        .ok_or_else(|| {
                            invalid("palette must be terracotta, indigo, nord, paper or catppuccin")
                        })?;
                    self.palette = value.into();
                }
                "mode" => {
                    let value = value
                        .as_str()
                        .filter(|s| matches!(*s, "system" | "light" | "dark"))
                        .ok_or_else(|| invalid("mode must be system, light or dark"))?;
                    self.mode = value.into();
                }
                "density" => {
                    let value = value
                        .as_str()
                        .filter(|s| matches!(*s, "comfortable" | "compact"))
                        .ok_or_else(|| invalid("density must be comfortable or compact"))?;
                    self.density = value.into();
                }
                "fontScale" => {
                    self.font_scale = value
                        .as_f64()
                        .filter(|n| n.is_finite() && (0.85..=1.3).contains(n))
                        .ok_or_else(|| {
                            invalid("fontScale must be a finite number between 0.85 and 1.3")
                        })?;
                }
                "contrast" => {
                    self.contrast = value
                        .as_str()
                        .filter(|s| matches!(*s, "standard" | "high"))
                        .ok_or_else(|| invalid("contrast must be standard or high"))?
                        .into();
                }
                "motion" => {
                    self.motion = value
                        .as_str()
                        .filter(|s| matches!(*s, "system" | "reduced"))
                        .ok_or_else(|| invalid("motion must be system or reduced"))?
                        .into();
                }
                "messageWidth" => {
                    self.message_width = value
                        .as_str()
                        .filter(|s| matches!(*s, "comfortable" | "wide"))
                        .ok_or_else(|| invalid("messageWidth must be comfortable or wide"))?
                        .into();
                }
                "rounding" => {
                    self.rounding = value
                        .as_str()
                        .filter(|s| matches!(*s, "subtle" | "rounded"))
                        .ok_or_else(|| invalid("rounding must be subtle or rounded"))?
                        .into();
                }
                _ => {
                    return Err(invalid(
                        "unknown settings key; allowed: palette, mode, density, fontScale, contrast, motion, messageWidth, rounding",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn settings_from(conn: &Connection) -> Result<AppearanceSettings, BackendError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key='ui.appearance'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let mut settings = AppearanceSettings::default();
    if let Some(raw) = raw {
        let value = serde_json::from_str(&raw)
            .map_err(|_| BackendError::Database(rusqlite::Error::InvalidQuery))?;
        settings
            .patch(&value)
            .map_err(|_| BackendError::Database(rusqlite::Error::InvalidQuery))?;
    }
    Ok(settings)
}

pub(crate) fn conversation_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        agent: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        archived: row.get(5)?,
    })
}

impl Store {
    pub fn appearance_settings(&self) -> Result<AppearanceSettings, BackendError> {
        settings_from(&self.conn)
    }

    /// Merge under an immediate write lock; concurrent partial updates cannot lose keys.
    pub fn update_appearance_settings(
        &self,
        patch: &Value,
    ) -> Result<AppearanceSettings, BackendError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut settings = settings_from(&tx)?;
        settings.patch(patch)?;
        let raw = serde_json::to_string(&settings)
            .map_err(|_| BackendError::Database(rusqlite::Error::InvalidQuery))?;
        tx.execute("INSERT INTO settings(key,value) VALUES('ui.appearance',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [raw])?;
        tx.commit()?;
        Ok(settings)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<Conversation, BackendError> {
        // Check the raw input too: trimming must not hide control characters.
        let trimmed = title.trim();
        if title.chars().any(char::is_control)
            || trimmed.is_empty()
            || trimmed.chars().count() > 200
        {
            return Err(BackendError::InvalidInput(
                "title must contain 1..200 characters after trimming and no control characters"
                    .into(),
            ));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut conversation = self.get_conversation(id)?.ok_or(BackendError::NotFound)?;
        if conversation.title != trimmed {
            conversation.updated_at = now().max(conversation.updated_at.saturating_add(1));
            conversation.title = trimmed.into();
            tx.execute(
                "UPDATE conversations SET title=?1,updated_at=?2 WHERE id=?3",
                params![trimmed, conversation.updated_at, id],
            )?;
            crate::search::index_document(&tx, id, &format!("title:{id}"), trimmed)?;
        }
        tx.commit()?;
        Ok(conversation)
    }

    pub fn archive_conversation(
        &self,
        id: &str,
        archived: bool,
    ) -> Result<Conversation, BackendError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut conversation = self.get_conversation(id)?.ok_or(BackendError::NotFound)?;
        if conversation.archived != archived {
            conversation.archived = archived;
            conversation.updated_at = now().max(conversation.updated_at.saturating_add(1));
            tx.execute(
                "UPDATE conversations SET archived=?1,updated_at=?2 WHERE id=?3",
                params![archived, conversation.updated_at, id],
            )?;
        }
        tx.commit()?;
        Ok(conversation)
    }

    /// Missing IDs are a successful no-op. The immediate lock serializes deletion with
    /// chat/step binding; retained collaboration references cannot become dangling links.
    pub fn delete_conversation(&self, id: &str, confirm: bool) -> Result<(), BackendError> {
        if !confirm {
            return Err(BackendError::InvalidInput(
                "confirm:true is required".into(),
            ));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let busy: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM chat_runs WHERE conversation_id=?1 AND status='running') OR EXISTS(SELECT 1 FROM task_details d JOIN tasks t ON t.id=d.task_id WHERE d.conversation_id=?1 AND t.status='running')", [id], |r| r.get(0))?;
        if busy {
            return Err(BackendError::Busy);
        }
        let collaboration_reference: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM collaboration_steps WHERE conversation_id=?1)",
            [id],
            |row| row.get(0),
        )?;
        if collaboration_reference {
            return Err(BackendError::InvalidInput(
                "conversation is retained by collaboration history and cannot be deleted".into(),
            ));
        }
        let discussion_reference: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_discussion_conversations WHERE conversation_id=?1)",
            [id],
            |row| row.get(0),
        )?;
        if discussion_reference {
            return Err(BackendError::InvalidInput(
                "conversation is retained by a task discussion; archive it instead".into(),
            ));
        }
        // Tasks survive execution conversation deletion; append-only audit keeps historical IDs.
        tx.execute(
            "UPDATE task_details SET conversation_id=NULL WHERE conversation_id=?1",
            [id],
        )?;
        tx.execute("DELETE FROM conversations WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "backend_tests.rs"]
mod tests;
