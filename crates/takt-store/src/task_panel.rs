//! What the tasks panel reads, and what a task write stores.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use takt_google::model::{Item, TaskFields};

use crate::{ChangeSet, Store, StoreError};

/// One task list of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskListRow {
    pub account_id: String,
    pub list_id: String,
    pub title: String,
}

/// One task with everything the panel shows. Hidden tasks (completed and
/// cleared in Google) are not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRow {
    pub account_id: String,
    pub list_id: String,
    pub task_id: String,
    pub title: String,
    pub notes: String,
    pub completed: bool,
    pub due_date: Option<NaiveDate>,
    /// See [`crate::TaskItem::time`].
    pub time: Option<NaiveTime>,
    /// The parent task's ID for a subtask.
    pub parent: Option<String>,
    /// Google's sort key: digits, compared as text, shorter first.
    pub position: String,
    pub completed_at: Option<DateTime<Utc>>,
}

impl Store {
    pub fn task_lists(&self) -> Result<Vec<TaskListRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT account_id, list_id, title FROM task_lists
             ORDER BY account_id, title COLLATE NOCASE, list_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(TaskListRow {
                account_id: row.get(0)?,
                list_id: row.get(1)?,
                title: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every visible task of every list, in no particular order.
    pub fn tasks_all(&self) -> Result<Vec<TaskRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT t.account_id, t.list_id, t.task_id, t.title, t.status, t.due_date, t.parent, t.position,
                    t.completed, t.raw_json, h.time
             FROM tasks t
             LEFT JOIN task_times h ON h.account_id = t.account_id AND h.list_id = t.list_id
                 AND h.task_id = t.task_id AND h.date = t.due_date
             WHERE t.hidden = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, Option<String>>(10)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (
                account_id,
                list_id,
                task_id,
                title,
                status,
                due,
                parent,
                position,
                done,
                raw,
                time,
            ) = row?;
            let raw: Value = serde_json::from_str(&raw)
                .map_err(|e| StoreError::Corrupt(format!("task {task_id}: {e}")))?;
            out.push(TaskRow {
                account_id,
                list_id,
                task_id,
                title,
                notes: raw
                    .get("notes")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                completed: status.as_deref() == Some("completed"),
                due_date: due.and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()),
                time: time.as_deref().and_then(crate::tasks::time_of),
                parent,
                position: position.unwrap_or_default(),
                completed_at: done
                    .and_then(|c| DateTime::parse_from_rfc3339(&c).ok())
                    .map(|c| c.with_timezone(&Utc)),
            });
        }
        Ok(out)
    }

    /// Stores one task as Google returned it from a write. It is a page of
    /// one item that leaves the checkpoint alone, so the next sync round
    /// returns the same task and stores the same row.
    pub fn apply_task(
        &mut self,
        account_id: &str,
        list_id: &str,
        task: &Item<TaskFields>,
    ) -> Result<ChangeSet, StoreError> {
        self.apply_tasks_page(account_id, list_id, std::slice::from_ref(task), None)
    }

    /// Records a delete the way the next sync would: the task's row goes, and
    /// with it its subtasks, which Google deletes along with their parent.
    pub fn mark_task_deleted(
        &mut self,
        account_id: &str,
        list_id: &str,
        task_id: &str,
    ) -> Result<ChangeSet, StoreError> {
        let tx = self.conn.transaction()?;
        let mut changes = ChangeSet::default();
        changes.task_lists.insert(list_id.to_owned());
        let dues: Vec<Option<String>> = {
            let mut stmt = tx.prepare(
                "SELECT due_date FROM tasks
                 WHERE account_id = ?1 AND list_id = ?2 AND (task_id = ?3 OR parent = ?3)",
            )?;
            let rows = stmt.query_map(params![account_id, list_id, task_id], |row| row.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        for date in dues
            .into_iter()
            .flatten()
            .filter_map(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
        {
            changes.touch_task_list(list_id, Some(crate::tasks::day_span(date)));
        }
        tx.execute(
            "DELETE FROM tasks WHERE account_id = ?1 AND list_id = ?2 AND (task_id = ?3 OR parent = ?3)",
            params![account_id, list_id, task_id],
        )?;
        tx.commit()?;
        Ok(changes)
    }

    /// The raw JSON of one task, if cached.
    pub fn task_raw(
        &self,
        account_id: &str,
        list_id: &str,
        task_id: &str,
    ) -> Result<Option<Value>, StoreError> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT raw_json FROM tasks WHERE account_id = ?1 AND list_id = ?2 AND task_id = ?3",
                params![account_id, list_id, task_id],
                |row| row.get(0),
            )
            .optional()?;
        text.map(|t| {
            serde_json::from_str(&t)
                .map_err(|e| StoreError::Corrupt(format!("task {task_id}: {e}")))
        })
        .transpose()
    }
}
