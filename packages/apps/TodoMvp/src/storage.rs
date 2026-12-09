// SPDX-FileCopyrightText: 2026 wffy@hotmail.com
// SPDX-License-Identifier: Apache-2.0

//! Room v1 task schema and equivalent operations on the Android SQLite owner.

use native_application_client::ApplicationContext;
use native_context_sdk::Context;
use native_database_cursor_client::CursorError;
use native_sqlite_runtime_client::{
    BindValue, Database, DatabaseError, OpenHelper, OpenHelperCallbacks, WalMode,
};
use std::sync::Arc;

const TABLE: &[u16] = &[116, 97, 115, 107, 115]; // tasks

#[derive(Clone, Debug)]
pub(crate) struct TaskRecord<T> {
    pub id: Arc<[u16]>,
    pub text: T,
    pub completed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct TaskText {
    pub title: Vec<u16>,
    pub description: Vec<u16>,
}

pub(crate) type Task = TaskRecord<TaskText>;
pub(crate) type TaskSummary = TaskRecord<Vec<u16>>;

impl Task {
    pub(crate) fn new(title: Vec<u16>, description: Vec<u16>) -> Self {
        Self {
            id: text(&uuid::Uuid::new_v4().to_string()).into(),
            text: TaskText { title, description },
            completed: false,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.title.is_empty() && self.text.description.is_empty()
    }

    pub(crate) fn summary(&self) -> TaskSummary {
        let list_title = if self.text.title.is_empty() {
            &self.text.description
        } else {
            &self.text.title
        };
        TaskSummary {
            id: self.id.clone(),
            text: list_title.clone(),
            completed: self.completed,
        }
    }
}

fn cursor_error(error: CursorError) -> DatabaseError {
    DatabaseError::from_context(error.into_callback_failure())
}

fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

struct Schema(ApplicationContext);

impl OpenHelperCallbacks for Schema {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        Context::from(&self.0)
            .database_path(name)
            .map(|path| path.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }

    fn on_create(&self, db: &Database) -> Result<(), DatabaseError> {
        db.execute_schema(&text(concat!(
            "CREATE TABLE IF NOT EXISTS tasks (entryid TEXT NOT NULL, title TEXT, ",
            "description TEXT, completed INTEGER NOT NULL, PRIMARY KEY(entryid))",
        )))?;
        #[cfg(native_todo_mvp_stress)]
        {
            let package = Context::from(&self.0).package_name();
            if let Some(instance) = package
                .strip_prefix("com.example.android.architecture.blueprints.todomvp.stress")
                .and_then(|suffix| suffix.parse::<i64>().ok())
                .filter(|instance| (1..=16).contains(instance))
            {
                db.exec_sql(
                    &text(include_str!("../bench/seed.sql")),
                    &[BindValue::Integer(instance)],
                )?;
                return Ok(());
            }
        }
        // A newly created database receives the example tasks once. An existing
        // database can be empty because the user deleted all of their tasks.
        Store::write(db, &Task::new(
            text("Build tower in Pisa"),
            text("Ground looks good, no foundation work required."),
        ))?;
        Store::write(db, &Task::new(
            text("Finish bridge in Tacoma"),
            text("Found awesome girders at half the cost!"),
        ))
    }

    fn on_upgrade(&self, _db: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        Err(DatabaseError::other(&format!(
            "Tasks.db has no migration from {old} to {new}"
        )))
    }
}

pub(crate) struct Store(OpenHelper);

impl Store {
    pub(crate) fn new(context: ApplicationContext) -> Result<Self, DatabaseError> {
        OpenHelper::new(&text("Tasks.db"), 1, WalMode::Default, -1, Schema(context)).map(Self)
    }

    pub(crate) fn summaries(&self) -> Result<Vec<Arc<TaskSummary>>, DatabaseError> {
        let db = self.0.readable()?;
        let cursor = db
            .raw_query(
                &text(concat!(
                    "SELECT entryid, CASE WHEN title IS NULL OR title = '' ",
                    "THEN description ELSE title END, completed FROM tasks",
                )),
                None,
            )
            .map_err(cursor_error)?;
        let mut tasks = Vec::new();
        while cursor.move_to_next().map_err(cursor_error)? {
            tasks.push(Arc::new(TaskSummary {
                id: cursor
                    .string(0)
                    .map_err(cursor_error)?
                    .ok_or_else(|| DatabaseError::other("tasks.entryid is null"))?
                    .into(),
                text: cursor.string(1).map_err(cursor_error)?.unwrap_or_default(),
                completed: cursor.int(2).map_err(cursor_error)? != 0,
            }));
        }
        Ok(tasks)
    }

    pub(crate) fn task(&self, id: &Arc<[u16]>) -> Result<Option<Task>, DatabaseError> {
        let db = self.0.readable()?;
        let cursor = db
            .raw_query(
                &text("SELECT title, description, completed FROM tasks WHERE entryid = ?"),
                Some(&[Some(id.as_ref())]),
            )
            .map_err(cursor_error)?;
        if !cursor.move_to_next().map_err(cursor_error)? {
            return Ok(None);
        }
        Ok(Some(Task {
            id: id.clone(),
            text: TaskText {
                title: cursor.string(0).map_err(cursor_error)?.unwrap_or_default(),
                description: cursor.string(1).map_err(cursor_error)?.unwrap_or_default(),
            },
            completed: cursor.int(2).map_err(cursor_error)? != 0,
        }))
    }

    fn write(db: &Database, task: &Task) -> Result<(), DatabaseError> {
        let statement = db.compile_statement(&text(
            "INSERT OR REPLACE INTO tasks (entryid, title, description, completed) VALUES (?, ?, ?, ?)",
        ))?;
        statement.bind_string(1, Some(&task.id))?;
        statement.bind_string(2, Some(&task.text.title))?;
        statement.bind_string(3, Some(&task.text.description))?;
        statement.bind_long(4, i64::from(task.completed))?;
        statement.execute_insert()?;
        Ok(())
    }

    pub(crate) fn save(&self, task: &Task) -> Result<(), DatabaseError> {
        Self::write(&self.0.writable()?, task)
    }

    pub(crate) fn complete(&self, id: &[u16], completed: bool) -> Result<(), DatabaseError> {
        self.0.writable()?.exec_sql(
            &text("UPDATE tasks SET completed = ? WHERE entryid = ?"),
            &[
                BindValue::Integer(i64::from(completed)),
                BindValue::Text(id),
            ],
        )
    }

    pub(crate) fn delete(&self, id: &[u16]) -> Result<(), DatabaseError> {
        self.0
            .writable()?
            .delete(TABLE, Some(&text("entryid = ?")), &[Some(id)])?;
        Ok(())
    }

    pub(crate) fn clear_completed(&self) -> Result<(), DatabaseError> {
        self.0
            .writable()?
            .delete(TABLE, Some(&text("completed = 1")), &[])?;
        Ok(())
    }

}
