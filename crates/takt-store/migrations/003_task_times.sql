-- The time of day a task was put on. The Google Tasks API keeps only its date,
-- so the time is takt's own and is kept apart from what a sync overwrites.
-- It holds while the task still has the date it was given for.
CREATE TABLE task_times (
    account_id TEXT NOT NULL,
    list_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    date TEXT NOT NULL,
    time TEXT NOT NULL,
    PRIMARY KEY (account_id, list_id, task_id),
    FOREIGN KEY (account_id, list_id, task_id)
        REFERENCES tasks (account_id, list_id, task_id) ON DELETE CASCADE
);
