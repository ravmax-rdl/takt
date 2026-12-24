-- Tracked time. Unlike the Google cache this cannot be read again from
-- anywhere, so it lives in a file of its own.
CREATE TABLE entries (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    -- Unix seconds.
    start_at INTEGER NOT NULL,
    -- NULL while the entry runs.
    end_at INTEGER,
    -- The calendar the time counts for, and so its colour.
    account_id TEXT,
    calendar_id TEXT,
    -- A colour of its own, 0xRRGGBB, for when there is no calendar to ask.
    color INTEGER,
    -- 'free', 'event' or 'task', and what it points at.
    origin TEXT NOT NULL DEFAULT 'free' CHECK (origin IN ('free', 'event', 'task')),
    origin_account_id TEXT,
    -- The calendar of an event, or the list of a task.
    origin_container_id TEXT,
    -- The event's, or the task's, ID.
    origin_id TEXT,
    -- The instance of a repeating event.
    origin_instance_id TEXT,
    -- Where it was added to a calendar, once it was.
    added_account_id TEXT,
    added_calendar_id TEXT,
    added_event_id TEXT,
    note TEXT NOT NULL DEFAULT ''
);

CREATE INDEX entries_by_start ON entries (start_at);

-- One running entry at a time.
CREATE UNIQUE INDEX entries_one_running ON entries ((1)) WHERE end_at IS NULL;

CREATE TABLE meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
