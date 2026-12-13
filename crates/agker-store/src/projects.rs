use super::{Store, now};
use agker_protocol::workspace::Project;
use rusqlite::{OptionalExtension, params};

impl Store {
    /// Registering the same canonical path is idempotent; renaming keeps its id.
    pub fn save_project(&self, name: &str, path: &str) -> rusqlite::Result<Project> {
        let id = uuid::Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO projects(id,name,path,created_at) VALUES(?1,?2,?3,?4) ON CONFLICT(path) DO UPDATE SET name=excluded.name",
            params![id, name, path, now()],
        )?;
        self.conn.query_row(
            "SELECT id,name,path,created_at FROM projects WHERE path=?1",
            [path],
            read_project,
        )
    }

    pub fn list_projects(&self) -> rusqlite::Result<Vec<Project>> {
        self.conn
            .prepare("SELECT id,name,path,created_at FROM projects ORDER BY name,path")?
            .query_map([], read_project)?
            .collect()
    }

    pub fn get_project(&self, id: &str) -> rusqlite::Result<Option<Project>> {
        self.conn
            .query_row(
                "SELECT id,name,path,created_at FROM projects WHERE id=?1",
                [id],
                read_project,
            )
            .optional()
    }

    /// This only removes the registry entry, never files or Git worktrees.
    /// Refuses while a conversation still selects the project.
    pub fn forget_project(&self, id: &str) -> Result<bool, crate::ProjectReferenceError> {
        self.forget_unreferenced_project(id)
    }
}

fn read_project(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        created_at: row.get(3)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_is_idempotent_and_forget_does_not_touch_files() {
        let store = Store::open_memory().unwrap();
        let a = store.save_project("First", "/test/project").unwrap();
        let b = store.save_project("Renamed", "/test/project").unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(store.list_projects().unwrap().len(), 1);
        assert_eq!(store.get_project(&a.id).unwrap().unwrap().name, "Renamed");
        assert!(store.forget_project(&a.id).unwrap());
        assert!(!store.forget_project(&a.id).unwrap());
    }
}
