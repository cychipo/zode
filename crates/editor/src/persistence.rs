use anyhow::Result;
use db::{
    query,
    sqlez::{
        bindable::{Bind, Column, StaticColumnCount},
        domain::Domain,
        statement::Statement,
    },
    sqlez_macros::sql,
};
use fs::MTime;
use itertools::Itertools as _;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use workspace::{ItemId, WorkspaceDb, WorkspaceId};

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct SerializedEditor {
    pub(crate) abs_path: Option<PathBuf>,
    pub(crate) contents: Option<String>,
    pub(crate) language: Option<String>,
    pub(crate) mtime: Option<MTime>,
}

impl StaticColumnCount for SerializedEditor {
    fn column_count() -> usize {
        6
    }
}

impl Bind for SerializedEditor {
    fn bind(&self, statement: &Statement, start_index: i32) -> Result<i32> {
        let start_index = statement.bind(&self.abs_path, start_index)?;
        let start_index = statement.bind(
            &self
                .abs_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            start_index,
        )?;
        let start_index = statement.bind(&self.contents, start_index)?;
        let start_index = statement.bind(&self.language, start_index)?;

        let start_index = match self
            .mtime
            .and_then(|mtime| mtime.to_seconds_and_nanos_for_persistence())
        {
            Some((seconds, nanos)) => {
                let start_index = statement.bind(&(seconds as i64), start_index)?;
                statement.bind(&(nanos as i32), start_index)?
            }
            None => {
                let start_index = statement.bind::<Option<i64>>(&None, start_index)?;
                statement.bind::<Option<i32>>(&None, start_index)?
            }
        };
        Ok(start_index)
    }
}

impl Column for SerializedEditor {
    fn column(statement: &mut Statement, start_index: i32) -> Result<(Self, i32)> {
        let (abs_path, start_index): (Option<PathBuf>, i32) =
            Column::column(statement, start_index)?;
        let (_abs_path, start_index): (Option<PathBuf>, i32) =
            Column::column(statement, start_index)?;
        let (contents, start_index): (Option<String>, i32) =
            Column::column(statement, start_index)?;
        let (language, start_index): (Option<String>, i32) =
            Column::column(statement, start_index)?;
        let (mtime_seconds, start_index): (Option<i64>, i32) =
            Column::column(statement, start_index)?;
        let (mtime_nanos, start_index): (Option<i32>, i32) =
            Column::column(statement, start_index)?;

        let mtime = mtime_seconds
            .zip(mtime_nanos)
            .map(|(seconds, nanos)| MTime::from_seconds_and_nanos(seconds as u64, nanos as u32));

        let editor = Self {
            abs_path,
            contents,
            language,
            mtime,
        };
        Ok((editor, start_index))
    }
}

pub struct EditorDb(db::sqlez::thread_safe_connection::ThreadSafeConnection);

impl Domain for EditorDb {
    const NAME: &str = stringify!(EditorDb);

    // Current schema shape using pseudo-rust syntax:
    // editors(
    //   item_id: usize,
    //   workspace_id: usize,
    //   path: Option<PathBuf>,
    //   scroll_top_row: usize,
    //   scroll_vertical_offset: f32,
    //   scroll_horizontal_offset: f32,
    //   contents: Option<String>,
    //   language: Option<String>,
    //   mtime_seconds: Option<i64>,
    //   mtime_nanos: Option<i32>,
    // )
    //
    // editor_selections(
    //   item_id: usize,
    //   editor_id: usize,
    //   workspace_id: usize,
    //   start: usize,
    //   end: usize,
    // )
    //
    // editor_folds(
    //   item_id: usize,
    //   editor_id: usize,
    //   workspace_id: usize,
    //   start: usize,
    //   end: usize,
    //   start_fingerprint: Option<String>,
    //   end_fingerprint: Option<String>,
    // )

    const MIGRATIONS: &[&str] = &[
        sql! (
            CREATE TABLE editors(
                item_id INTEGER NOT NULL,
                workspace_id INTEGER NOT NULL,
                path BLOB NOT NULL,
                PRIMARY KEY(item_id, workspace_id),
                FOREIGN KEY(workspace_id) REFERENCES workspaces(workspace_id)
                ON DELETE CASCADE
                ON UPDATE CASCADE
            ) STRICT;
        ),
        sql! (
            ALTER TABLE editors ADD COLUMN scroll_top_row INTEGER NOT NULL DEFAULT 0;
            ALTER TABLE editors ADD COLUMN scroll_horizontal_offset REAL NOT NULL DEFAULT 0;
            ALTER TABLE editors ADD COLUMN scroll_vertical_offset REAL NOT NULL DEFAULT 0;
        ),
        sql! (
            // Since sqlite3 doesn't support ALTER COLUMN, we create a new
            // table, move the data over, drop the old table, rename new table.
            CREATE TABLE new_editors_tmp (
                item_id INTEGER NOT NULL,
                workspace_id INTEGER NOT NULL,
                path BLOB, // <-- No longer "NOT NULL"
                scroll_top_row INTEGER NOT NULL DEFAULT 0,
                scroll_horizontal_offset REAL NOT NULL DEFAULT 0,
                scroll_vertical_offset REAL NOT NULL DEFAULT 0,
                contents TEXT, // New
                language TEXT, // New
                PRIMARY KEY(item_id, workspace_id),
                FOREIGN KEY(workspace_id) REFERENCES workspaces(workspace_id)
                ON DELETE CASCADE
                ON UPDATE CASCADE
            ) STRICT;

            INSERT INTO new_editors_tmp(item_id, workspace_id, path, scroll_top_row, scroll_horizontal_offset, scroll_vertical_offset)
            SELECT item_id, workspace_id, path, scroll_top_row, scroll_horizontal_offset, scroll_vertical_offset
            FROM editors;

            DROP TABLE editors;

            ALTER TABLE new_editors_tmp RENAME TO editors;
        ),
        sql! (
            ALTER TABLE editors ADD COLUMN mtime_seconds INTEGER DEFAULT NULL;
            ALTER TABLE editors ADD COLUMN mtime_nanos INTEGER DEFAULT NULL;
        ),
        sql! (
            CREATE TABLE editor_selections (
                item_id INTEGER NOT NULL,
                editor_id INTEGER NOT NULL,
                workspace_id INTEGER NOT NULL,
                start INTEGER NOT NULL,
                end INTEGER NOT NULL,
                PRIMARY KEY(item_id),
                FOREIGN KEY(editor_id, workspace_id) REFERENCES editors(item_id, workspace_id)
                ON DELETE CASCADE
            ) STRICT;
        ),
        sql! (
            ALTER TABLE editors ADD COLUMN buffer_path TEXT;
            UPDATE editors SET buffer_path = CAST(path AS TEXT);
        ),
        sql! (
            CREATE TABLE editor_folds (
                item_id INTEGER NOT NULL,
                editor_id INTEGER NOT NULL,
                workspace_id INTEGER NOT NULL,
                start INTEGER NOT NULL,
                end INTEGER NOT NULL,
                PRIMARY KEY(item_id),
                FOREIGN KEY(editor_id, workspace_id) REFERENCES editors(item_id, workspace_id)
                ON DELETE CASCADE
            ) STRICT;
        ),
        sql! (
            ALTER TABLE editor_folds ADD COLUMN start_fingerprint TEXT;
            ALTER TABLE editor_folds ADD COLUMN end_fingerprint TEXT;
        ),
        // File-level fold persistence: store folds by file path instead of editor_id.
        // This allows folds to survive tab close and workspace cleanup.
        // Follows the breakpoints pattern in workspace/src/persistence.rs.
        sql! (
            CREATE TABLE file_folds (
                workspace_id INTEGER NOT NULL,
                path TEXT NOT NULL,
                start INTEGER NOT NULL,
                end INTEGER NOT NULL,
                start_fingerprint TEXT,
                end_fingerprint TEXT,
                FOREIGN KEY(workspace_id) REFERENCES workspaces(workspace_id)
                    ON DELETE CASCADE
                    ON UPDATE CASCADE,
                PRIMARY KEY(workspace_id, path, start)
            );
        ),
    ];
}

db::static_connection!(EditorDb, [WorkspaceDb]);

// https://www.sqlite.org/limits.html
// > <..> the maximum value of a host parameter number is SQLITE_MAX_VARIABLE_NUMBER,
// > which defaults to <..> 32766 for SQLite versions after 3.32.0.
const MAX_QUERY_PLACEHOLDERS: usize = 32000;

impl EditorDb {
    query! {
        pub fn get_serialized_editor(item_id: ItemId, workspace_id: WorkspaceId) -> Result<Option<SerializedEditor>> {
            SELECT path, buffer_path, contents, language, mtime_seconds, mtime_nanos FROM editors
            WHERE item_id = ? AND workspace_id = ?
        }
    }

    query! {
        pub async fn save_serialized_editor(item_id: ItemId, workspace_id: WorkspaceId, serialized_editor: SerializedEditor) -> Result<()> {
            INSERT INTO editors
                (item_id, workspace_id, path, buffer_path, contents, language, mtime_seconds, mtime_nanos)
            VALUES
                (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT DO UPDATE SET
                item_id = ?1,
                workspace_id = ?2,
                path = ?3,
                buffer_path = ?4,
                contents = ?5,
                language = ?6,
                mtime_seconds = ?7,
                mtime_nanos = ?8
        }
    }

    // Returns the scroll top row, and offset
    query! {
        pub fn get_scroll_position(item_id: ItemId, workspace_id: WorkspaceId) -> Result<Option<(u32, f64, f64)>> {
            SELECT scroll_top_row, scroll_horizontal_offset, scroll_vertical_offset
            FROM editors
            WHERE item_id = ? AND workspace_id = ?
        }
    }

    query! {
        pub async fn save_scroll_position(
            item_id: ItemId,
            workspace_id: WorkspaceId,
            top_row: u32,
            vertical_offset: f64,
            horizontal_offset: f64
        ) -> Result<()> {
            UPDATE OR IGNORE editors
            SET
                scroll_top_row = ?3,
                scroll_horizontal_offset = ?4,
                scroll_vertical_offset = ?5
            WHERE item_id = ?1 AND workspace_id = ?2
        }
    }

    query! {
        pub fn get_editor_selections(
            editor_id: ItemId,
            workspace_id: WorkspaceId
        ) -> Result<Vec<(usize, usize)>> {
            SELECT start, end
            FROM editor_selections
            WHERE editor_id = ?1 AND workspace_id = ?2
        }
    }

    query! {
        pub fn get_editor_folds(
            editor_id: ItemId,
            workspace_id: WorkspaceId
        ) -> Result<Vec<(usize, usize, Option<String>, Option<String>)>> {
            SELECT start, end, start_fingerprint, end_fingerprint
            FROM editor_folds
            WHERE editor_id = ?1 AND workspace_id = ?2
        }
    }

    query! {
        pub fn get_file_folds(
            workspace_id: WorkspaceId,
            path: &Path
        ) -> Result<Vec<(usize, usize, Option<String>, Option<String>)>> {
            SELECT start, end, start_fingerprint, end_fingerprint
            FROM file_folds
            WHERE workspace_id = ?1 AND path = ?2
            ORDER BY start
        }
    }

    pub async fn save_editor_selections(
        &self,
        editor_id: ItemId,
        workspace_id: WorkspaceId,
        selections: Vec<(usize, usize)>,
    ) -> Result<()> {
        log::debug!("Saving selections for editor {editor_id} in workspace {workspace_id:?}");
        self.write(move |conn| {
            // The write is debounced, so the editor's row may already be
            // gone (its item cleaned up, its workspace closed). Its
            // selections would have cascaded away with it; inserting them
            // now only trips the foreign key.
            let editor_row_exists = conn.select_row_bound::<_, bool>(sql!(
                SELECT EXISTS(SELECT item_id FROM editors WHERE item_id = ?1 AND workspace_id = ?2)
            ))?((editor_id, workspace_id))?
            .unwrap_or(false);
            if !editor_row_exists {
                log::debug!(
                    "Not saving selections for editor {editor_id} in workspace \
                     {workspace_id:?}: the editor is no longer persisted"
                );
                return Ok(());
            }

            conn.with_savepoint("save_editor_selections", || {
                conn.exec_bound(sql!(
                    DELETE FROM editor_selections WHERE editor_id = ?1 AND workspace_id = ?2;
                ))?((editor_id, workspace_id))?;

                for chunk in selections.chunks(MAX_QUERY_PLACEHOLDERS / 4) {
                    let placeholders =
                        std::iter::repeat_n("(?1, ?2, ?, ?)", chunk.len()).join(", ");
                    let query = format!(
                        "INSERT OR IGNORE INTO editor_selections \
                         (editor_id, workspace_id, start, end) VALUES {placeholders};"
                    );
                    let mut statement = Statement::prepare(conn, query)?;
                    statement.bind(&editor_id, 1)?;
                    let mut next_index = statement.bind(&workspace_id, 2)?;
                    for (start, end) in chunk {
                        next_index = statement.bind(start, next_index)?;
                        next_index = statement.bind(end, next_index)?;
                    }
                    statement.exec()?;
                }
                Ok(())
            })
        })
        .await
    }

    pub async fn save_file_folds(
        &self,
        workspace_id: WorkspaceId,
        path: Arc<Path>,
        folds: Vec<(usize, usize, String, String)>,
    ) -> Result<()> {
        log::debug!("Saving folds for file {path:?} in workspace {workspace_id:?}");
        self.write(move |conn| {
            // Clear existing folds for this file
            conn.exec_bound(sql!(
                DELETE FROM file_folds WHERE workspace_id = ?1 AND path = ?2;
            ))?((workspace_id, path.as_ref()))?;

            // Insert each fold (matches breakpoints pattern)
            for (start, end, start_fp, end_fp) in folds {
                conn.exec_bound(sql!(
                    INSERT INTO file_folds (workspace_id, path, start, end, start_fingerprint, end_fingerprint)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6);
                ))?((workspace_id, path.as_ref(), start, end, start_fp, end_fp))?;
            }
            Ok(())
        })
        .await
    }

    pub async fn delete_file_folds(
        &self,
        workspace_id: WorkspaceId,
        path: Arc<Path>,
    ) -> Result<()> {
        self.write(move |conn| {
            conn.exec_bound(sql!(
                DELETE FROM file_folds WHERE workspace_id = ?1 AND path = ?2;
            ))?((workspace_id, path.as_ref()))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    async fn test_save_and_get_serialized_editor(cx: &mut gpui::TestAppContext) {
        let db = cx.update(|cx| workspace::WorkspaceDb::global(cx));
        let workspace_id = db.next_id().await.unwrap();
        let editor_db = cx.update(|cx| EditorDb::global(cx));

        let serialized_editor = SerializedEditor {
            abs_path: Some(PathBuf::from("testing.txt")),
            contents: None,
            language: None,
            mtime: None,
        };

        editor_db
            .save_serialized_editor(1234, workspace_id, serialized_editor.clone())
            .await
            .unwrap();

        let have = editor_db
            .get_serialized_editor(1234, workspace_id)
            .unwrap()
            .unwrap();
        assert_eq!(have, serialized_editor);

        // Now update contents and language
        let serialized_editor = SerializedEditor {
            abs_path: Some(PathBuf::from("testing.txt")),
            contents: Some("Test".to_owned()),
            language: Some("Go".to_owned()),
            mtime: None,
        };

        editor_db
            .save_serialized_editor(1234, workspace_id, serialized_editor.clone())
            .await
            .unwrap();

        let have = editor_db
            .get_serialized_editor(1234, workspace_id)
            .unwrap()
            .unwrap();
        assert_eq!(have, serialized_editor);

        // Now set all the fields to NULL
        let serialized_editor = SerializedEditor {
            abs_path: None,
            contents: None,
            language: None,
            mtime: None,
        };

        editor_db
            .save_serialized_editor(1234, workspace_id, serialized_editor.clone())
            .await
            .unwrap();

        let have = editor_db
            .get_serialized_editor(1234, workspace_id)
            .unwrap()
            .unwrap();
        assert_eq!(have, serialized_editor);

        // Storing and retrieving mtime
        let serialized_editor = SerializedEditor {
            abs_path: None,
            contents: None,
            language: None,
            mtime: Some(MTime::from_seconds_and_nanos(100, 42)),
        };

        editor_db
            .save_serialized_editor(1234, workspace_id, serialized_editor.clone())
            .await
            .unwrap();

        let have = editor_db
            .get_serialized_editor(1234, workspace_id)
            .unwrap()
            .unwrap();
        assert_eq!(have, serialized_editor);
    }

    // NOTE: The fingerprint search logic (finding content at new offsets when file
    // is modified externally) is in editor.rs:restore_from_db and requires a full
    // Editor context to test. Manual testing procedure:
    // 1. Open a file, fold some sections, close Zode
    // 2. Add text at the START of the file externally (shifts all offsets)
    // 3. Reopen Zode - folds should be restored at their NEW correct positions
    // The search uses contains_str_at() to find fingerprints in the buffer.

    /// The selection write is debounced, so by the time it runs the editor's
    /// row may be gone: its item was cleaned up or its window closed. The
    /// write must not trip the foreign key on a row that no longer exists.
    #[gpui::test]
    async fn test_selections_for_an_editor_without_a_row_are_not_written(
        cx: &mut gpui::TestAppContext,
    ) {
        // The shared fallback database answers a table another test is writing
        // with SQLITE_LOCKED straight away rather than waiting, so this test
        // keeps to its own.
        cx.update(|cx| cx.set_global(db::AppDatabase::test_new()));
        let db = cx.update(|cx| workspace::WorkspaceDb::global(cx));
        let workspace_id = db.next_id().await.unwrap();
        let editor_db = cx.update(|cx| EditorDb::global(cx));

        editor_db
            .save_editor_selections(4321, workspace_id, vec![(0, 3), (5, 8)])
            .await
            .expect("an editor with no row has nothing to attach selections to");
        assert_eq!(
            editor_db.get_editor_selections(4321, workspace_id).unwrap(),
            Vec::<(usize, usize)>::new()
        );

        let serialized_editor = SerializedEditor {
            abs_path: Some(PathBuf::from("selections.txt")),
            contents: None,
            language: None,
            mtime: None,
        };
        editor_db
            .save_serialized_editor(4321, workspace_id, serialized_editor)
            .await
            .unwrap();
        editor_db
            .save_editor_selections(4321, workspace_id, vec![(0, 3), (5, 8)])
            .await
            .unwrap();
        assert_eq!(
            editor_db.get_editor_selections(4321, workspace_id).unwrap(),
            vec![(0, 3), (5, 8)]
        );

        let cleanup = cx.update(|cx| {
            workspace::delete_unloaded_items(Vec::new(), workspace_id, "editors", &editor_db, cx)
        });
        cleanup.await.unwrap();
        assert_eq!(
            editor_db.get_editor_selections(4321, workspace_id).unwrap(),
            Vec::<(usize, usize)>::new(),
            "the cascade removed them with the editor"
        );
        editor_db
            .save_editor_selections(4321, workspace_id, vec![(1, 2)])
            .await
            .expect("a save queued before the cleanup lands after it");
        assert_eq!(
            editor_db.get_editor_selections(4321, workspace_id).unwrap(),
            Vec::<(usize, usize)>::new()
        );
    }

    /// More selections than one statement can bind are written in several
    /// chunks; every chunk must survive, and a later save still replaces them.
    #[gpui::test]
    async fn test_selections_beyond_one_chunk_are_all_saved(cx: &mut gpui::TestAppContext) {
        // A write this large holds its lock long enough to trip parallel tests
        // that share the fallback database, so this test keeps to its own.
        cx.update(|cx| cx.set_global(db::AppDatabase::test_new()));
        let db = cx.update(|cx| workspace::WorkspaceDb::global(cx));
        let workspace_id = db.next_id().await.unwrap();
        let editor_db = cx.update(|cx| EditorDb::global(cx));

        let serialized_editor = SerializedEditor {
            abs_path: Some(PathBuf::from("many_selections.txt")),
            contents: None,
            language: None,
            mtime: None,
        };
        editor_db
            .save_serialized_editor(5678, workspace_id, serialized_editor)
            .await
            .unwrap();

        let selection_count = MAX_QUERY_PLACEHOLDERS / 4 * 2 + 3;
        let selections = (0..selection_count)
            .map(|index| (index * 2, index * 2 + 1))
            .collect::<Vec<_>>();
        editor_db
            .save_editor_selections(5678, workspace_id, selections.clone())
            .await
            .unwrap();
        let mut saved = editor_db.get_editor_selections(5678, workspace_id).unwrap();
        saved.sort_unstable();
        assert_eq!(saved.len(), selection_count);
        assert_eq!(saved, selections);

        editor_db
            .save_editor_selections(5678, workspace_id, vec![(1, 4)])
            .await
            .unwrap();
        assert_eq!(
            editor_db.get_editor_selections(5678, workspace_id).unwrap(),
            vec![(1, 4)],
            "a new save replaces every chunk of the old one"
        );
    }

    #[gpui::test]
    async fn test_save_and_get_file_folds(cx: &mut gpui::TestAppContext) {
        let db = cx.update(|cx| workspace::WorkspaceDb::global(cx));
        let workspace_id = db.next_id().await.unwrap();
        let editor_db = cx.update(|cx| EditorDb::global(cx));

        // file_folds table uses path as key (no FK to editors table)
        let file_path: Arc<Path> = Arc::from(Path::new("/tmp/test_file_folds.rs"));

        // Save folds with fingerprints
        let folds = vec![
            (
                100,
                200,
                "fn main() {".to_string(),
                "} // end main".to_string(),
            ),
            (
                300,
                400,
                "struct Foo {".to_string(),
                "} // end Foo".to_string(),
            ),
        ];
        editor_db
            .save_file_folds(workspace_id, file_path.clone(), folds.clone())
            .await
            .unwrap();

        // Retrieve and verify fingerprints are preserved
        let retrieved = editor_db.get_file_folds(workspace_id, &file_path).unwrap();
        assert_eq!(retrieved.len(), 2);
        assert_eq!(
            retrieved[0],
            (
                100,
                200,
                Some("fn main() {".to_string()),
                Some("} // end main".to_string())
            )
        );
        assert_eq!(
            retrieved[1],
            (
                300,
                400,
                Some("struct Foo {".to_string()),
                Some("} // end Foo".to_string())
            )
        );

        // Test overwrite: saving new folds replaces old ones
        let new_folds = vec![(
            500,
            600,
            "impl Bar {".to_string(),
            "} // end impl".to_string(),
        )];
        editor_db
            .save_file_folds(workspace_id, file_path.clone(), new_folds)
            .await
            .unwrap();

        let retrieved = editor_db.get_file_folds(workspace_id, &file_path).unwrap();
        assert_eq!(retrieved.len(), 1);
        assert_eq!(
            retrieved[0],
            (
                500,
                600,
                Some("impl Bar {".to_string()),
                Some("} // end impl".to_string())
            )
        );

        // Test delete
        editor_db
            .delete_file_folds(workspace_id, file_path.clone())
            .await
            .unwrap();
        let retrieved = editor_db.get_file_folds(workspace_id, &file_path).unwrap();
        assert!(retrieved.is_empty());

        // Test multiple files don't interfere
        let file_path_a: Arc<Path> = Arc::from(Path::new("/tmp/file_a.rs"));
        let file_path_b: Arc<Path> = Arc::from(Path::new("/tmp/file_b.rs"));
        let folds_a = vec![(10, 20, "a_start".to_string(), "a_end".to_string())];
        let folds_b = vec![(30, 40, "b_start".to_string(), "b_end".to_string())];

        editor_db
            .save_file_folds(workspace_id, file_path_a.clone(), folds_a)
            .await
            .unwrap();
        editor_db
            .save_file_folds(workspace_id, file_path_b.clone(), folds_b)
            .await
            .unwrap();

        let retrieved_a = editor_db
            .get_file_folds(workspace_id, &file_path_a)
            .unwrap();
        let retrieved_b = editor_db
            .get_file_folds(workspace_id, &file_path_b)
            .unwrap();

        assert_eq!(retrieved_a.len(), 1);
        assert_eq!(retrieved_b.len(), 1);
        assert_eq!(retrieved_a[0].0, 10); // file_a's fold
        assert_eq!(retrieved_b[0].0, 30); // file_b's fold
    }
}
