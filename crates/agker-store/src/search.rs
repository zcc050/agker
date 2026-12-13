//! FTS5 substring index. Encoded Unicode 1/2/3-grams keep short and CJK queries indexed too.
use crate::{Store, backend::BackendError};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::BTreeSet;

fn grams(text: &str, lengths: &[usize]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut terms = BTreeSet::new();
    for &size in lengths {
        for window in chars.windows(size) {
            let mut token = String::from("g");
            for ch in window {
                use std::fmt::Write;
                // Writing to a String cannot fail.
                let _ = write!(token, "{:x}x", *ch as u32);
            }
            terms.insert(token);
        }
    }
    terms.into_iter().collect::<Vec<_>>().join(" ")
}

pub(crate) fn index_document(
    conn: &Connection,
    cid: &str,
    source: &str,
    text: &str,
) -> rusqlite::Result<()> {
    let normalized = text.to_lowercase();
    conn.execute("INSERT INTO search_documents(conversation_id,source,original,normalized,terms) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(source) DO UPDATE SET original=excluded.original, normalized=excluded.normalized, terms=excluded.terms", params![cid,source,text,normalized,grams(&normalized,&[1,2,3])])?;
    Ok(())
}

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let indexed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='search_documents')",
        [],
        |r| r.get(0),
    )?;
    conn.execute_batch(r#"
CREATE INDEX IF NOT EXISTS conversations_by_updated ON conversations(updated_at DESC,id);
CREATE INDEX IF NOT EXISTS chat_runs_by_conversation ON chat_runs(conversation_id);
CREATE INDEX IF NOT EXISTS task_details_by_conversation ON task_details(conversation_id);
CREATE TABLE IF NOT EXISTS search_documents (
 id INTEGER PRIMARY KEY,
 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 source TEXT NOT NULL UNIQUE, original TEXT NOT NULL, normalized TEXT NOT NULL, terms TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS search_documents_by_conversation ON search_documents(conversation_id);
CREATE VIRTUAL TABLE IF NOT EXISTS conversation_search USING fts5(terms, content='search_documents', content_rowid='id');
CREATE TRIGGER IF NOT EXISTS search_document_insert AFTER INSERT ON search_documents BEGIN
 INSERT INTO conversation_search(rowid,terms) VALUES(new.id,new.terms);
END;
CREATE TRIGGER IF NOT EXISTS search_document_delete AFTER DELETE ON search_documents BEGIN
 INSERT INTO conversation_search(conversation_search,rowid,terms) VALUES('delete',old.id,old.terms);
END;
CREATE TRIGGER IF NOT EXISTS search_document_update AFTER UPDATE ON search_documents BEGIN
 INSERT INTO conversation_search(conversation_search,rowid,terms) VALUES('delete',old.id,old.terms);
 INSERT INTO conversation_search(rowid,terms) VALUES(new.id,new.terms);
END;
CREATE TRIGGER IF NOT EXISTS search_message_delete AFTER DELETE ON messages BEGIN
 DELETE FROM search_documents WHERE source='message:' || old.id;
END;
"#)?;
    if !indexed {
        let mut stmt = conn.prepare("SELECT id,title FROM conversations")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, title) = row?;
            index_document(conn, &id, &format!("title:{id}"), &title)?;
        }
        let mut stmt = conn.prepare("SELECT id,conversation_id,text FROM messages")?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (id, cid, text) = row?;
            index_document(conn, &cid, &format!("message:{id}"), &text)?;
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct ConversationSearchHit {
    pub id: String,
    pub title: String,
    pub agent: Option<String>,
    pub updated_at: i64,
    pub snippet: String,
    pub archived: bool,
}

// First reduce indexed matches to one document per conversation, then sort/limit;
// only the bounded final result's original text is transferred to Rust.
const SEARCH_SQL: &str = "WITH hits AS MATERIALIZED (
 SELECT d.conversation_id, MIN(d.id) AS document_id
 FROM conversation_search JOIN search_documents d ON d.id=conversation_search.rowid
 WHERE conversation_search MATCH ?1 AND instr(d.normalized,?2)>0
 GROUP BY d.conversation_id
) SELECT c.id,c.title,c.agent,c.updated_at,c.archived,d.original
 FROM hits h JOIN conversations c ON c.id=h.conversation_id JOIN search_documents d ON d.id=h.document_id
 ORDER BY c.updated_at DESC,c.id LIMIT ?3";

fn snippet(text: &str, query: &str) -> String {
    let folded = text.to_lowercase();
    let Some(byte_at) = folded.find(query) else {
        return text.chars().take(160).collect();
    };
    // Lowercasing can expand scalars, so map the folded byte offset back to a
    // character offset in the original text before slicing.
    let folded_at = folded[..byte_at].chars().count();
    let mut folded_seen = 0;
    let mut at = 0;
    for (index, ch) in text.chars().enumerate() {
        if folded_seen >= folded_at {
            at = index;
            break;
        }
        folded_seen += ch.to_lowercase().count();
        at = index + 1;
    }
    let start = at.saturating_sub(40);
    text.chars()
        .skip(start)
        .take(160)
        .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
        .collect()
}

impl Store {
    pub fn search_conversations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ConversationSearchHit>, BackendError> {
        let query = query.trim();
        if query.chars().count() > 200 || query.chars().any(char::is_control) {
            return Err(BackendError::InvalidInput(
                "query must contain at most 200 characters and no control characters".into(),
            ));
        }
        if limit == 0 {
            return Err(BackendError::InvalidInput(
                "limit must be a positive integer".into(),
            ));
        }
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let query = query.to_lowercase();
        let terms = grams(&query, &[query.chars().count().min(3)]).replace(' ', " AND ");
        let mut stmt = self.conn.prepare(SEARCH_SQL)?;
        let rows = stmt.query_map(params![terms, query, limit.min(50) as i64], |r| {
            let original: String = r.get(5)?;
            Ok(ConversationSearchHit {
                id: r.get(0)?,
                title: r.get(1)?,
                agent: r.get(2)?,
                updated_at: r.get(3)?,
                archived: r.get(4)?,
                snippet: snippet(&original, &query),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
