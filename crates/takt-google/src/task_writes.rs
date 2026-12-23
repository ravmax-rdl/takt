//! The Tasks write endpoints: insert, patch, delete and move.
//!
//! The Tasks API has no ETag guard and no client-chosen IDs, so the retry
//! rules differ from events:
//!
//! | Endpoint | A repeat after a 5xx that Google applied |
//! |---|---|
//! | `tasks.insert` | Makes a second task. Rare, and visible to the user. |
//! | `tasks.patch` | Harmless: the same fields are set again. |
//! | `tasks.delete` | Fails with 404 or 410, which callers count as deleted. |
//! | `tasks.move` | Harmless: the same position is set again. |

use reqwest::Method;
use serde_json::Value;

use crate::api::join;
use crate::model::{Item, TaskFields};
use crate::{GoogleClient, GoogleError};

impl GoogleClient {
    /// `tasks.insert`. `parent` makes it a subtask; `previous` places it after
    /// that sibling (neither: first in the list).
    pub async fn insert_task(
        &self,
        list_id: &str,
        body: &Value,
        parent: Option<&str>,
        previous: Option<&str>,
    ) -> Result<Item<TaskFields>, GoogleError> {
        let mut url = join(&self.endpoints.tasks, &["lists", list_id, "tasks"])?;
        push_place(&mut url, parent, previous);
        task_from(self.send_json(Method::POST, url, Some(body), None).await?)
    }

    /// `tasks.patch`: only the fields in `patch` change. Google clears a field
    /// set to `null`. Setting `status` to `needsAction` also needs `completed`
    /// to be `null`, or Google keeps the old completion time.
    pub async fn patch_task(
        &self,
        list_id: &str,
        task_id: &str,
        patch: &Value,
    ) -> Result<Item<TaskFields>, GoogleError> {
        let url = join(&self.endpoints.tasks, &["lists", list_id, "tasks", task_id])?;
        task_from(
            self.send_json(Method::PATCH, url, Some(patch), None)
                .await?,
        )
    }

    /// `tasks.delete`. Deleting a task that is already gone fails with
    /// [`GoogleError::Gone`] or [`GoogleError::NotFound`]. Google deletes the
    /// task's subtasks with it.
    pub async fn delete_task(&self, list_id: &str, task_id: &str) -> Result<(), GoogleError> {
        let url = join(&self.endpoints.tasks, &["lists", list_id, "tasks", task_id])?;
        self.send_json(Method::DELETE, url, None, None).await?;
        Ok(())
    }

    /// `tasks.move`: puts the task under `parent` (a top-level task if
    /// `None`) after the sibling `previous` (first if `None`).
    pub async fn move_task(
        &self,
        list_id: &str,
        task_id: &str,
        parent: Option<&str>,
        previous: Option<&str>,
    ) -> Result<Item<TaskFields>, GoogleError> {
        let mut url = join(
            &self.endpoints.tasks,
            &["lists", list_id, "tasks", task_id, "move"],
        )?;
        push_place(&mut url, parent, previous);
        task_from(self.send_json(Method::POST, url, None, None).await?)
    }
}

fn push_place(url: &mut reqwest::Url, parent: Option<&str>, previous: Option<&str>) {
    // Touching the query at all would leave a bare `?` on the URL.
    if parent.is_none() && previous.is_none() {
        return;
    }
    let mut query = url.query_pairs_mut();
    if let Some(parent) = parent {
        query.append_pair("parent", parent);
    }
    if let Some(previous) = previous {
        query.append_pair("previous", previous);
    }
}

fn task_from(body: Option<Value>) -> Result<Item<TaskFields>, GoogleError> {
    Item::from_value(body.ok_or_else(|| GoogleError::Decode("empty response body".into()))?)
}
