//! Persistent sequential squad runs. Every state transition and audit event commits together.

use std::fmt;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{Store, now};

const MAX_STEPS: usize = 10;
const MAX_ID_BYTES: usize = 256;
const MAX_REQUEST_ID_BYTES: usize = 128;
const MAX_PROMPT_BYTES: usize = 32_768;
const MAX_ROLE_BYTES: usize = 128;
const MAX_INSTRUCTION_BYTES: usize = 8_192;
const MAX_NOTE_BYTES: usize = 4_096;
const MAX_OUTPUT_BYTES: usize = 16_384;
const MAX_RUNS: usize = 50;
const INTERRUPTED: &str =
    "The gateway restarted and could not resume the previous collaboration process.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollaborationStepInput {
    pub agent: String,
    pub role: String,
    pub instruction: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationRun {
    pub id: String,
    pub squad_id: String,
    pub prompt: String,
    pub request_id: String,
    pub status: String,
    pub cancel_requested: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub steps: Vec<CollaborationStep>,
    pub events: Vec<CollaborationEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationStep {
    pub id: String,
    pub position: usize,
    pub agent: String,
    pub role: String,
    pub instruction: String,
    pub status: String,
    pub conversation_id: Option<String>,
    pub output: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationEvent {
    pub id: i64,
    pub kind: String,
    pub note: String,
    pub created_at: i64,
    pub step_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationStart {
    pub run: CollaborationRun,
    pub duplicate: bool,
}

#[derive(Debug)]
pub enum CollaborationError {
    Database(rusqlite::Error),
    NotFound,
    Busy,
    InvalidInput(String),
    RequestConflict,
    InvalidTransition,
    StaleStep,
}

impl fmt::Display for CollaborationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(_) => f.write_str("could not persist or read collaboration data"),
            Self::NotFound => f.write_str("collaboration run or squad not found"),
            Self::Busy => f.write_str("this squad already has a running collaboration"),
            Self::InvalidInput(message) => f.write_str(message),
            Self::RequestConflict => f.write_str("requestId was already used with different input"),
            Self::InvalidTransition => {
                f.write_str("action is unavailable in the current collaboration state")
            }
            Self::StaleStep => {
                f.write_str("this step does not own the current collaboration execution")
            }
        }
    }
}

impl std::error::Error for CollaborationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for CollaborationError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

type Result<T> = std::result::Result<T, CollaborationError>;

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS collaboration_runs (
            id TEXT PRIMARY KEY,
            squad_id TEXT NOT NULL REFERENCES squads(id) ON DELETE CASCADE,
            prompt TEXT NOT NULL,
            request_id TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('running','review','done','rejected','failed','cancelled')),
            cancel_requested INTEGER NOT NULL DEFAULT 0 CHECK(cancel_requested IN (0,1)),
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            UNIQUE(squad_id,request_id)
        );
        CREATE UNIQUE INDEX IF NOT EXISTS collaboration_one_active_run
            ON collaboration_runs(squad_id) WHERE status='running';
        CREATE INDEX IF NOT EXISTS collaboration_runs_by_squad ON collaboration_runs(squad_id,created_at DESC);
        CREATE TABLE IF NOT EXISTS collaboration_steps (
            run_id TEXT NOT NULL REFERENCES collaboration_runs(id) ON DELETE CASCADE,
            id TEXT NOT NULL,
            position INTEGER NOT NULL CHECK(position BETWEEN 0 AND 9),
            agent TEXT NOT NULL,
            role TEXT NOT NULL,
            instruction TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('pending','running','done','failed','skipped')),
            conversation_id TEXT UNIQUE,
            output TEXT NOT NULL DEFAULT '',
            error TEXT NOT NULL DEFAULT '',
            PRIMARY KEY(run_id,id),
            UNIQUE(run_id,position)
        );
        CREATE UNIQUE INDEX IF NOT EXISTS collaboration_one_active_step
            ON collaboration_steps(run_id) WHERE status='running';
        CREATE TABLE IF NOT EXISTS collaboration_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            run_id TEXT NOT NULL REFERENCES collaboration_runs(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            note TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            step_id TEXT,
            FOREIGN KEY(run_id,step_id) REFERENCES collaboration_steps(run_id,id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS collaboration_events_by_run ON collaboration_events(run_id,id);",
    )
}

fn bounded_text(value: &str, field: &str, max_bytes: usize, required: bool) -> Result<()> {
    if value.len() > max_bytes || value.contains('\0') || (required && value.trim().is_empty()) {
        let minimum = if required { "nonempty and " } else { "" };
        return Err(CollaborationError::InvalidInput(format!(
            "{field} must be {minimum}at most {max_bytes} bytes and contain no NUL"
        )));
    }
    Ok(())
}

fn read_run(conn: &Connection, run_id: &str) -> Result<Option<CollaborationRun>> {
    let run = conn
        .query_row(
            "SELECT id,squad_id,prompt,request_id,status,cancel_requested,created_at,updated_at
         FROM collaboration_runs WHERE id=?1",
            [run_id],
            |row| {
                Ok(CollaborationRun {
                    id: row.get(0)?,
                    squad_id: row.get(1)?,
                    prompt: row.get(2)?,
                    request_id: row.get(3)?,
                    status: row.get(4)?,
                    cancel_requested: row.get(5)?,
                    created_at: row.get(6)?,
                    updated_at: row.get(7)?,
                    steps: Vec::new(),
                    events: Vec::new(),
                })
            },
        )
        .optional()?;
    let Some(mut run) = run else { return Ok(None) };
    run.steps = conn
        .prepare(
            "SELECT id,position,agent,role,instruction,status,conversation_id,output,error
         FROM collaboration_steps WHERE run_id=?1 ORDER BY position",
        )?
        .query_map([run_id], |row| {
            Ok(CollaborationStep {
                id: row.get(0)?,
                position: row.get(1)?,
                agent: row.get(2)?,
                role: row.get(3)?,
                instruction: row.get(4)?,
                status: row.get(5)?,
                conversation_id: row.get(6)?,
                output: row.get(7)?,
                error: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    run.events = conn.prepare(
        "SELECT id,kind,note,created_at,step_id FROM collaboration_events WHERE run_id=?1 ORDER BY id",
    )?.query_map([run_id], |row| Ok(CollaborationEvent {
        id: row.get(0)?, kind: row.get(1)?, note: row.get(2)?,
        created_at: row.get(3)?, step_id: row.get(4)?,
    }))?.collect::<rusqlite::Result<_>>()?;
    Ok(Some(run))
}

fn run_state(conn: &Connection, run_id: &str) -> Result<(String, bool)> {
    conn.query_row(
        "SELECT status,cancel_requested FROM collaboration_runs WHERE id=?1",
        [run_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or(CollaborationError::NotFound)
}

// The first unfinished step is the only step allowed to bind a conversation or finish.
fn current_step(conn: &Connection, run_id: &str) -> Result<Option<(String, String, String)>> {
    Ok(conn
        .query_row(
            "SELECT id,status,agent FROM collaboration_steps
         WHERE run_id=?1 AND status IN ('pending','running') ORDER BY position LIMIT 1",
            [run_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

fn record_event(
    tx: &Transaction<'_>,
    run_id: &str,
    kind: &str,
    note: &str,
    step_id: Option<&str>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO collaboration_events(run_id,kind,note,created_at,step_id)
         SELECT id,?2,?3,updated_at,?4 FROM collaboration_runs WHERE id=?1",
        params![run_id, kind, note, step_id],
    )?;
    Ok(())
}

fn set_state(
    tx: &Transaction<'_>,
    run_id: &str,
    status: &str,
    cancel_requested: bool,
) -> Result<()> {
    tx.execute(
        "UPDATE collaboration_runs SET status=?2,cancel_requested=?3,updated_at=MAX(updated_at+1,?4)
         WHERE id=?1",
        params![run_id, status, cancel_requested, now()],
    )?;
    Ok(())
}

fn skip_pending(tx: &Transaction<'_>, run_id: &str, reason: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO collaboration_events(run_id,kind,note,created_at,step_id)
         SELECT s.run_id,'step_skipped',?2,r.updated_at,s.id
         FROM collaboration_steps s JOIN collaboration_runs r ON r.id=s.run_id
         WHERE s.run_id=?1 AND s.status='pending' ORDER BY s.position",
        params![run_id, reason],
    )?;
    tx.execute(
        "UPDATE collaboration_steps SET status='skipped' WHERE run_id=?1 AND status='pending'",
        [run_id],
    )?;
    Ok(())
}

fn commit_run(tx: Transaction<'_>, run_id: &str) -> Result<CollaborationRun> {
    let run = read_run(&tx, run_id)?.ok_or(CollaborationError::NotFound)?;
    tx.commit()?;
    Ok(run)
}

impl Store {
    pub fn collaboration_start(
        &self,
        squad_id: &str,
        prompt: &str,
        request_id: &str,
        steps: &[CollaborationStepInput],
    ) -> Result<CollaborationStart> {
        bounded_text(squad_id, "squadId", MAX_ID_BYTES, true)?;
        bounded_text(request_id, "requestId", MAX_REQUEST_ID_BYTES, true)?;
        bounded_text(prompt, "prompt", MAX_PROMPT_BYTES, true)?;
        if !(1..=MAX_STEPS).contains(&steps.len()) {
            return Err(CollaborationError::InvalidInput(
                "steps must contain 1..10 entries".into(),
            ));
        }
        for step in steps {
            bounded_text(&step.agent, "agent", MAX_ID_BYTES, true)?;
            bounded_text(&step.role, "role", MAX_ROLE_BYTES, true)?;
            bounded_text(
                &step.instruction,
                "instruction",
                MAX_INSTRUCTION_BYTES,
                false,
            )?;
        }

        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let previous: Option<String> = tx
            .query_row(
                "SELECT id FROM collaboration_runs WHERE squad_id=?1 AND request_id=?2",
                params![squad_id, request_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = previous {
            let run = read_run(&tx, &id)?.ok_or(CollaborationError::NotFound)?;
            // The frozen ordered inputs form an exact, collision-free request fingerprint.
            if run.prompt != prompt
                || run.steps.len() != steps.len()
                || !run.steps.iter().zip(steps).all(|(stored, input)| {
                    stored.agent == input.agent
                        && stored.role == input.role
                        && stored.instruction == input.instruction
                })
            {
                return Err(CollaborationError::RequestConflict);
            }
            tx.commit()?;
            return Ok(CollaborationStart {
                run,
                duplicate: true,
            });
        }
        let squad_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM squads WHERE id=?1)",
            [squad_id],
            |row| row.get(0),
        )?;
        if !squad_exists {
            return Err(CollaborationError::NotFound);
        }
        let busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM collaboration_runs WHERE squad_id=?1 AND status='running')",
            [squad_id], |row| row.get(0),
        )?;
        if busy {
            return Err(CollaborationError::Busy);
        }
        let mut membership = tx
            .prepare("SELECT EXISTS(SELECT 1 FROM squad_members WHERE squad_id=?1 AND agent=?2)")?;
        for step in steps {
            // Same one-shot adapter set as agker-agents::capabilities. The store has no launcher dependency.
            if !matches!(step.agent.as_str(), "claude" | "codex" | "gemini") {
                return Err(CollaborationError::InvalidInput(
                    "step agent must support conversations".into(),
                ));
            }
            let member: bool =
                membership.query_row(params![squad_id, step.agent], |row| row.get(0))?;
            if !member {
                return Err(CollaborationError::InvalidInput(
                    "step agent must belong to this squad".into(),
                ));
            }
        }
        drop(membership);

        let run_id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO collaboration_runs(id,squad_id,prompt,request_id,status,created_at,updated_at)
             VALUES(?1,?2,?3,?4,'running',?5,?5)",
            params![run_id, squad_id, prompt, request_id, now()],
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO collaboration_steps(run_id,id,position,agent,role,instruction,status)
                 VALUES(?1,?2,?3,?4,?5,?6,'pending')",
            )?;
            for (position, step) in steps.iter().enumerate() {
                let step_id = uuid::Uuid::new_v4().to_string();
                insert.execute(params![
                    run_id,
                    step_id,
                    position,
                    step.agent,
                    step.role,
                    step.instruction
                ])?;
            }
        }
        record_event(&tx, &run_id, "run_started", "Collaboration started.", None)?;
        let run = commit_run(tx, &run_id)?;
        Ok(CollaborationStart {
            run,
            duplicate: false,
        })
    }

    pub fn collaboration_get(&self, run_id: &str) -> Result<Option<CollaborationRun>> {
        bounded_text(run_id, "runId", MAX_ID_BYTES, true)?;
        let tx = self.conn.unchecked_transaction()?;
        let run = read_run(&tx, run_id)?;
        tx.commit()?;
        Ok(run)
    }

    pub fn collaboration_list(
        &self,
        squad_id: &str,
        limit: usize,
    ) -> Result<Vec<CollaborationRun>> {
        bounded_text(squad_id, "squadId", MAX_ID_BYTES, true)?;
        let tx = self.conn.unchecked_transaction()?;
        let ids: Vec<String> = tx.prepare(
            "SELECT id FROM collaboration_runs WHERE squad_id=?1 ORDER BY created_at DESC,rowid DESC LIMIT ?2",
        )?.query_map(params![squad_id, limit.clamp(1, MAX_RUNS)], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let runs = ids
            .iter()
            .map(|id| read_run(&tx, id)?.ok_or(CollaborationError::NotFound))
            .collect::<Result<_>>()?;
        tx.commit()?;
        Ok(runs)
    }

    pub fn collaboration_step_start(
        &self,
        run_id: &str,
        step_id: &str,
        conversation_id: &str,
    ) -> Result<CollaborationRun> {
        bounded_text(run_id, "runId", MAX_ID_BYTES, true)?;
        bounded_text(step_id, "stepId", MAX_ID_BYTES, true)?;
        bounded_text(conversation_id, "conversationId", MAX_ID_BYTES, true)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let (status, cancel_requested) = run_state(&tx, run_id)?;
        let Some((current_id, step_status, agent)) = current_step(&tx, run_id)? else {
            return Err(CollaborationError::StaleStep);
        };
        if status != "running"
            || cancel_requested
            || current_id != step_id
            || step_status != "pending"
        {
            return Err(CollaborationError::StaleStep);
        }
        let bindable: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND agent=?2 AND archived=0)
             AND NOT EXISTS(SELECT 1 FROM collaboration_steps WHERE conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM task_discussion_conversations WHERE conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM task_events WHERE conversation_id=?1 AND kind='conversation_attached')",
            params![conversation_id, agent],
            |row| row.get(0),
        )?;
        if !bindable {
            return Err(CollaborationError::InvalidInput(
                "step requires an available conversation for its agent".into(),
            ));
        }
        tx.execute(
            "UPDATE collaboration_steps SET status='running',conversation_id=?3 WHERE run_id=?1 AND id=?2",
            params![run_id, step_id, conversation_id],
        )?;
        set_state(&tx, run_id, "running", false)?;
        record_event(&tx, run_id, "step_started", "Step started.", Some(step_id))?;
        commit_run(tx, run_id)
    }

    /// Error details may contain provider responses. Only their presence is recorded.
    /// A pending step can report a setup failure before its conversation is bound.
    pub fn collaboration_step_finish(
        &self,
        run_id: &str,
        step_id: &str,
        output: &str,
        error: Option<&str>,
    ) -> Result<CollaborationRun> {
        bounded_text(run_id, "runId", MAX_ID_BYTES, true)?;
        bounded_text(step_id, "stepId", MAX_ID_BYTES, true)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let (status, cancel_requested) = run_state(&tx, run_id)?;
        let Some((current_id, step_status, _)) = current_step(&tx, run_id)? else {
            return Err(CollaborationError::StaleStep);
        };
        if status != "running"
            || current_id != step_id
            || (step_status != "running" && error.is_none())
        {
            return Err(CollaborationError::StaleStep);
        }

        let failed = error.is_some();
        let step_error = match (failed, step_status.as_str()) {
            (true, "pending") => "The collaboration step could not be started.",
            (true, _) => "The collaboration step failed.",
            _ => "",
        };
        // Preserve any assistant output produced before a failed step. Provider error
        // details are deliberately discarded; only separately supplied output is stored.
        // Bound the input before allocating, then account for expansion from NUL replacement.
        let prefix = &output[..output.floor_char_boundary(MAX_OUTPUT_BYTES)];
        let mut bounded_output = prefix.replace('\0', "�");
        let output_truncated =
            prefix.len() < output.len() || bounded_output.len() > MAX_OUTPUT_BYTES;
        bounded_output.truncate(bounded_output.floor_char_boundary(MAX_OUTPUT_BYTES));
        tx.execute(
            "UPDATE collaboration_steps SET status=?3,output=?4,error=?5 WHERE run_id=?1 AND id=?2",
            params![
                run_id,
                step_id,
                if failed { "failed" } else { "done" },
                bounded_output,
                step_error
            ],
        )?;
        let next = if failed {
            "failed"
        } else if cancel_requested {
            "cancelled"
        } else if current_step(&tx, run_id)?.is_some() {
            "running"
        } else {
            "review"
        };
        set_state(&tx, run_id, next, cancel_requested)?;
        if failed {
            let note = if output_truncated {
                "Step failed. Stored partial output was truncated."
            } else {
                step_error
            };
            record_event(&tx, run_id, "step_failed", note, Some(step_id))?;
        } else {
            let note = if output_truncated {
                "Step finished. Stored output was truncated."
            } else {
                "Step finished."
            };
            record_event(&tx, run_id, "step_finished", note, Some(step_id))?;
        }
        match next {
            "cancelled" => {
                skip_pending(&tx, run_id, "Skipped after cancellation was requested.")?;
                record_event(
                    &tx,
                    run_id,
                    "cancelled",
                    "Collaboration stopped after the current step returned.",
                    None,
                )?;
            }
            "failed" => {
                skip_pending(&tx, run_id, "Skipped after a previous step failed.")?;
                record_event(
                    &tx,
                    run_id,
                    "failed",
                    "Collaboration stopped after a step failed.",
                    None,
                )?;
            }
            "review" => record_event(
                &tx,
                run_id,
                "review",
                "All steps finished. Awaiting human review.",
                None,
            )?,
            _ => {}
        }
        commit_run(tx, run_id)
    }

    pub fn collaboration_cancel(&self, run_id: &str) -> Result<CollaborationRun> {
        bounded_text(run_id, "runId", MAX_ID_BYTES, true)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let (status, cancel_requested) = run_state(&tx, run_id)?;
        if status == "cancelled" || (status == "running" && cancel_requested) {
            return commit_run(tx, run_id);
        }
        if status != "running" {
            return Err(CollaborationError::InvalidTransition);
        }
        let step_running =
            current_step(&tx, run_id)?.is_some_and(|(_, status, _)| status == "running");
        if step_running {
            set_state(&tx, run_id, "running", true)?;
            record_event(
                &tx,
                run_id,
                "cancel_requested",
                "The current step may continue. Later steps will be skipped.",
                None,
            )?;
        } else {
            set_state(&tx, run_id, "cancelled", true)?;
            record_event(
                &tx,
                run_id,
                "cancel_requested",
                "Cancellation requested between steps.",
                None,
            )?;
            skip_pending(&tx, run_id, "Skipped after cancellation was requested.")?;
            record_event(
                &tx,
                run_id,
                "cancelled",
                "Collaboration stopped before starting another step.",
                None,
            )?;
        }
        commit_run(tx, run_id)
    }

    pub fn collaboration_review(
        &self,
        run_id: &str,
        accept: bool,
        note: Option<&str>,
    ) -> Result<CollaborationRun> {
        bounded_text(run_id, "runId", MAX_ID_BYTES, true)?;
        let note = note.unwrap_or_default();
        bounded_text(note, "review note", MAX_NOTE_BYTES, !accept)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let (status, cancel_requested) = run_state(&tx, run_id)?;
        if status != "review" {
            return Err(CollaborationError::InvalidTransition);
        }
        let next = if accept { "done" } else { "rejected" };
        let note = if note.trim().is_empty() {
            "Collaboration accepted."
        } else {
            note
        };
        set_state(&tx, run_id, next, cancel_requested)?;
        record_event(&tx, run_id, next, note, None)?;
        commit_run(tx, run_id)
    }

    /// Call once at gateway startup, after acquiring the exclusive home lock.
    pub fn collaboration_recover_interrupted(&self) -> Result<usize> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM collaboration_runs WHERE status='running' ORDER BY rowid")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in &ids {
            let (_, cancel_requested) = run_state(&tx, id)?;
            let running_step = current_step(&tx, id)?.filter(|(_, status, _)| status == "running");
            set_state(&tx, id, "failed", cancel_requested)?;
            if let Some((step_id, _, _)) = &running_step {
                tx.execute(
                    "UPDATE collaboration_steps SET status='failed',error=?3 WHERE run_id=?1 AND id=?2",
                    params![id, step_id, INTERRUPTED],
                )?;
            }
            record_event(
                &tx,
                id,
                "interrupted",
                INTERRUPTED,
                running_step
                    .as_ref()
                    .map(|(step_id, _, _)| step_id.as_str()),
            )?;
            skip_pending(&tx, id, "Skipped after the gateway restarted.")?;
        }
        tx.commit()?;
        Ok(ids.len())
    }
}

#[cfg(test)]
#[path = "collaboration_tests.rs"]
mod tests;
