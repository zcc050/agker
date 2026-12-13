//! Task navigation is a relation, not a title convention or the last execution pointer.
use crate::{Conversation, Store, TaskWorkflowError, now};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::Serialize;

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_discussion_conversations (
            conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE RESTRICT,
            task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RESTRICT,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS task_discussions_by_task
            ON task_discussion_conversations(task_id,created_at,conversation_id);
        CREATE INDEX IF NOT EXISTS task_execution_conversations
            ON task_events(conversation_id,task_id,run_id) WHERE kind='conversation_attached';
        CREATE TRIGGER IF NOT EXISTS retain_task_execution_history BEFORE DELETE ON tasks
        WHEN EXISTS(SELECT 1 FROM task_events WHERE task_id=OLD.id AND kind='conversation_attached')
        BEGIN SELECT RAISE(ABORT,'task is retained by execution conversation history'); END;",
    )
}

/// One proven edge. Multiple attempts may refer to the same conversation; keep their run IDs.
/// Missing conversations remain as historical edges, never as actionable navigation targets.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskConversationLink {
    pub task_id: String,
    pub conversation_id: String,
    pub run_id: Option<String>,
    pub kind: String,
    pub source: String,
    pub created_at: i64,
    pub conversation_exists: bool,
}

/// Only server-side attachment audit is execution evidence. Later task decisions can carry the
/// previous attempt's pointer, so they MUST NOT manufacture additional execution links.
const LINKS: &str = "SELECT e.task_id,e.conversation_id,e.run_id,'execution' AS kind,
    'task_audit' AS source,MIN(e.created_at) AS created_at,
    EXISTS(SELECT 1 FROM conversations c WHERE c.id=e.conversation_id) AS conversation_exists
    FROM task_events e JOIN tasks t ON t.id=e.task_id
    WHERE e.kind='conversation_attached' AND e.conversation_id IS NOT NULL AND e.run_id IS NOT NULL
      AND (?1 IS NULL OR e.task_id=?1)
    GROUP BY e.task_id,e.conversation_id,e.run_id
    UNION ALL
    SELECT d.task_id,d.conversation_id,NULL,'discussion','explicit',d.created_at,
    EXISTS(SELECT 1 FROM conversations c WHERE c.id=d.conversation_id)
    FROM task_discussion_conversations d WHERE (?1 IS NULL OR d.task_id=?1)
    ORDER BY task_id,created_at,conversation_id,run_id";

/// Runtime writes cannot steal another task's conversation or turn a discussion/collaboration
/// into execution. Existing legacy ambiguous audit is readable, but new ambiguity is rejected.
pub(crate) fn execution_binding_available(
    conn: &Connection,
    task_id: &str,
    conversation_id: &str,
) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM task_discussion_conversations WHERE conversation_id=?1)
         AND NOT EXISTS(SELECT 1 FROM collaboration_steps WHERE conversation_id=?1)
         AND NOT EXISTS(SELECT 1 FROM task_events WHERE conversation_id=?1
             AND kind='conversation_attached' AND task_id<>?2)",
        params![conversation_id, task_id],
        |row| row.get(0),
    )
}

impl Store {
    /// Read-only navigation projection, including archived and missing execution conversations.
    /// No model, native session, workflow status or approval state is touched.
    pub fn task_conversation_links(
        &self,
        task_id: Option<&str>,
    ) -> Result<Vec<TaskConversationLink>, TaskWorkflowError> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(id) = task_id {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1)",
                [id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(TaskWorkflowError::NotFound(id.into()));
            }
        }
        let links = tx
            .prepare(LINKS)?
            .query_map([task_id], |row| {
                Ok(TaskConversationLink {
                    task_id: row.get(0)?,
                    conversation_id: row.get(1)?,
                    run_id: row.get(2)?,
                    kind: row.get(3)?,
                    source: row.get(4)?,
                    created_at: row.get(5)?,
                    conversation_exists: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(links)
    }

    /// Create and bind a NEW ordinary task discussion atomically; never reparent an existing chat.
    /// This is not an execution attempt and grants no task-plan or tool approval.
    pub fn create_task_conversation(
        &self,
        task_id: &str,
        title: &str,
        agent: Option<&str>,
    ) -> Result<Conversation, TaskWorkflowError> {
        if title.trim().is_empty() || title.len() > 4096 || title.contains('\0') {
            return Err(TaskWorkflowError::InvalidInput(
                "title must be nonempty and at most 4096 bytes".into(),
            ));
        }
        if agent.is_some_and(|value| {
            value.trim().is_empty() || value.len() > 256 || value.contains('\0')
        }) {
            return Err(TaskWorkflowError::InvalidInput(
                "agent must be nonempty and at most 256 bytes".into(),
            ));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1)",
            [task_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(TaskWorkflowError::NotFound(task_id.into()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let time = now();
        tx.execute("INSERT INTO conversations(id,title,agent,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)", params![id,title,agent,time])?;
        crate::search::index_document(&tx, &id, &format!("title:{id}"), title)?;
        tx.execute("INSERT INTO task_discussion_conversations(conversation_id,task_id,created_at) VALUES(?1,?2,?3)", params![id,task_id,time])?;
        tx.commit()?;
        Ok(Conversation {
            id,
            title: title.into(),
            agent: agent.map(str::to_owned),
            created_at: time,
            updated_at: time,
            archived: false,
        })
    }
}

#[cfg(test)]
#[path = "task_conversations_tests.rs"]
mod tests;
