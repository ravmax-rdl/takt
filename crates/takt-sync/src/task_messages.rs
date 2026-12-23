use serde_json::Value;

/// One change to one task. Answered with `SyncEvent::WriteDone`, whose
/// `WriteOutcome` carries the list in `calendar_id` and the task in `event_id`.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskWriteRequest {
    /// Chosen by the sender and echoed in `SyncEvent::WriteDone`. Keep it
    /// apart from the ids of event writes, which share the answer channel.
    pub id: u64,
    pub account_id: String,
    pub list_id: String,
    pub op: TaskOp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TaskOp {
    /// `tasks.insert`. `parent` makes a subtask; `previous` places it after
    /// that sibling, and neither puts it first.
    Create {
        body: Value,
        parent: Option<String>,
        previous: Option<String>,
    },
    /// `tasks.patch` with only the changed fields. `null` clears a field.
    Update { task_id: String, patch: Value },
    /// `tasks.delete`. Already gone counts as done.
    Delete { task_id: String },
    /// `tasks.move`: under `parent` (top level if `None`), after `previous`
    /// (first if `None`).
    Move {
        task_id: String,
        parent: Option<String>,
        previous: Option<String>,
    },
}
