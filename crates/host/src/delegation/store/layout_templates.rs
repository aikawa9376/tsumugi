use super::{Code, Error, Result, Store};
use tsumugi_model::{LayoutBody, LayoutTemplate};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS layout_templates (
 seq INTEGER PRIMARY KEY AUTOINCREMENT,
 id TEXT NOT NULL UNIQUE,
 project TEXT NOT NULL,
 label TEXT NOT NULL,
 body TEXT NOT NULL
);";

impl Store {
    pub fn save_layout(&mut self, layout: &LayoutTemplate) -> Result<()> {
        layout
            .validate()
            .map_err(|e| Error::new(Code::Invalid, e))?;
        let json = serde_json::to_string(&layout.body)
            .map_err(|_| Error::new(Code::Invalid, "Cannot encode layout"))?;
        let changed=self.connection.execute("INSERT INTO layout_templates(id,project,label,body) VALUES (?1,?2,?3,?4)
         ON CONFLICT(id) DO UPDATE SET label=excluded.label,body=excluded.body WHERE project=excluded.project",
            rusqlite::params![layout.id,layout.project.to_string_lossy(),layout.label.trim(),json])?;
        if changed != 1 {
            return Err(Error::new(
                Code::Invalid,
                "Layout belongs to another project",
            ));
        }
        Ok(())
    }

    pub fn layout_templates(&self) -> Result<Vec<LayoutTemplate>> {
        let mut query = self
            .connection
            .prepare("SELECT id,project,label,body FROM layout_templates ORDER BY seq")?;
        let mut rows = query.query([])?;
        let mut templates = vec![];
        while let Some(row) = rows.next()? {
            let json: String = row.get(3)?;
            if let Ok(body) = serde_json::from_str::<LayoutBody>(&json) {
                let layout = LayoutTemplate {
                    id: row.get(0)?,
                    project: row.get::<_, String>(1)?.into(),
                    label: row.get(2)?,
                    body,
                };
                if layout.validate().is_ok() {
                    templates.push(layout)
                }
            }
        }
        Ok(templates)
    }

    pub fn delete_layout(&mut self, id: &str) -> Result<()> {
        if self
            .connection
            .execute("DELETE FROM layout_templates WHERE id=?1", [id])?
            != 1
        {
            return Err(Error::new(Code::NotFound, "No layout has this id"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{TemplateNode, TemplateTab};

    #[test]
    fn layout_templates_migrate_twice_and_survive_reopen_rename_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        let db = Store::open(&path).unwrap();
        db.connection
            .execute_batch("DROP TABLE layout_templates; PRAGMA user_version=61;")
            .unwrap();
        drop(db);
        let mut db = Store::open(&path).unwrap();
        let mut layout = LayoutTemplate {
            id: "one".into(),
            project: "/p".into(),
            label: "first".into(),
            body: LayoutBody {
                version: 1,
                tabs: vec![TemplateTab {
                    title: None,
                    root: TemplateNode::Pane(Default::default()),
                    focus: 0,
                }],
            },
        };
        db.save_layout(&layout).unwrap();
        db.connection
            .execute_batch("PRAGMA user_version=61;")
            .unwrap();
        drop(db);
        let mut db = Store::open(&path).unwrap();
        assert_eq!(db.layout_templates().unwrap(), [layout.clone()]);
        layout.label = "second".into();
        db.save_layout(&layout).unwrap();
        assert_eq!(db.layout_templates().unwrap(), [layout]);
        db.delete_layout("one").unwrap();
        assert!(db.layout_templates().unwrap().is_empty());
    }
}
