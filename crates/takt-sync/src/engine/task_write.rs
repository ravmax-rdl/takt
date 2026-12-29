//! Task writes: Google first, then the cache, then the answer.

use takt_google::GoogleError;
use takt_google::model::{Item, TaskFields};

use super::{AccountEngine, cache_error, write_error};
use crate::{TaskOp, TaskWriteRequest, WriteError, WriteOutcome, due_patch};

impl AccountEngine {
    /// Sends one change to a task and stores what Google answers, so the UI
    /// shows the result without waiting for the next round.
    ///
    /// The Tasks API has no ETags, so nothing here is guarded: a patch sets
    /// the fields it names over whatever Google has, which is the same
    /// last-writer-wins the Google apps use.
    pub async fn write_task(&self, request: &TaskWriteRequest) -> Result<WriteOutcome, WriteError> {
        let list = request.list_id.as_str();
        match &request.op {
            TaskOp::Create {
                body,
                parent,
                previous,
            } => {
                if !body.is_object() {
                    return Err(WriteError::Rejected("the new task is not an object".into()));
                }
                let created = self
                    .client
                    .insert_task(list, body, parent.as_deref(), previous.as_deref())
                    .await
                    .map_err(write_error)?;
                self.store_task(list, &created)
            }
            TaskOp::Update { task_id, patch } => {
                let updated = self
                    .client
                    .patch_task(list, task_id, patch)
                    .await
                    .map_err(|error| self.task_failed(error, list, task_id))?;
                self.store_task(list, &updated)
            }
            TaskOp::Schedule { task_id, due, time } => {
                let updated = self
                    .client
                    .patch_task(list, task_id, &due_patch(*due))
                    .await
                    .map_err(|error| self.task_failed(error, list, task_id))?;
                let at = due.zip(*time).map(|(date, time)| date.and_time(time));
                // Both at once, so the task is not shown without its time in
                // between.
                let changes = self
                    .with_store(|s| {
                        let mut changes = s.apply_task(&self.account_id, list, &updated)?;
                        changes.merge(s.set_task_time(&self.account_id, list, task_id, at)?);
                        Ok(changes)
                    })
                    .map_err(cache_error)?;
                self.emit(changes);
                Ok(WriteOutcome {
                    calendar_id: list.to_owned(),
                    event_id: task_id.clone(),
                })
            }
            TaskOp::Move {
                task_id,
                parent,
                previous,
            } => {
                let moved = self
                    .client
                    .move_task(list, task_id, parent.as_deref(), previous.as_deref())
                    .await
                    .map_err(|error| self.task_failed(error, list, task_id))?;
                self.store_task(list, &moved)
            }
            TaskOp::Delete { task_id } => {
                match self.client.delete_task(list, task_id).await {
                    // Already deleted elsewhere: the same end state.
                    Ok(()) | Err(GoogleError::Gone | GoogleError::NotFound) => {}
                    Err(error) => return Err(write_error(error)),
                }
                self.forget_task(list, task_id)?;
                Ok(WriteOutcome {
                    calendar_id: list.to_owned(),
                    event_id: task_id.clone(),
                })
            }
        }
    }

    fn store_task(
        &self,
        list_id: &str,
        task: &Item<TaskFields>,
    ) -> Result<WriteOutcome, WriteError> {
        let changes = self
            .with_store(|s| s.apply_task(&self.account_id, list_id, task))
            .map_err(cache_error)?;
        self.emit(changes);
        Ok(WriteOutcome {
            calendar_id: list_id.to_owned(),
            event_id: task.fields.id.clone(),
        })
    }

    fn forget_task(&self, list_id: &str, task_id: &str) -> Result<(), WriteError> {
        let changes = self
            .with_store(|s| s.mark_task_deleted(&self.account_id, list_id, task_id))
            .map_err(cache_error)?;
        self.emit(changes);
        Ok(())
    }

    /// The error to report for a failed write to an existing task. A task
    /// Google no longer has is removed from the cache on the way.
    fn task_failed(&self, error: GoogleError, list_id: &str, task_id: &str) -> WriteError {
        let error = write_error(error);
        if error == WriteError::Gone
            && let Err(error) = self.forget_task(list_id, task_id)
        {
            tracing::warn!(account = %self.account_id, %error, "cannot drop a deleted task");
        }
        error
    }
}
