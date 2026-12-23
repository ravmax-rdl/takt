# takt tasks: design

Date: 2026-12-23
Status: implemented on `feat/tasks`
Scope: sub-project 5 of 6. It builds on `2026-10-17-takt-foundation-design.md` and `2026-11-12-takt-editing-design.md`, whose write path it copies: UI → `Command` → sync → Google → store → `Changed`. The UI never writes the cache.

## Purpose

Until now takt read tasks and drew them in the agenda only. This sub-project makes Google Tasks usable: a side panel to add, complete, edit, delete and reorder tasks (with subtasks), and dated tasks on the day, week and month grids with a checkbox that completes them.

Linear: ENG-53 (panel, completing), ENG-54 (subtasks, reordering), ENG-55 (grids). ENG-52 needs the owner's account and is not part of this work.

## Decisions

| Decision | Choice |
|---|---|
| Where writes run | On the sync thread, as for events: `Command::WriteTask`, answered with `SyncEvent::WriteDone`. The answer's `WriteOutcome` carries the list in `calendar_id` and the task in `event_id`. Task writes use ids from `1 << 40` up, so they never meet an event write's id. |
| Offline | A write without a connection fails with a message and changes nothing. What was typed stays in the add row or the edit form. |
| Which endpoint | `tasks.insert`, `tasks.patch` (only the changed fields, a cleared one as `null`), `tasks.delete`, `tasks.move`. |
| Conflicts | None. The Tasks API has no ETags, so a patch sets the fields it names over whatever Google has, as the Google apps do. |
| Dates | The Tasks API keeps only the date of `due`. It is written as `YYYY-MM-DDT00:00:00.000Z` and typed with the event editor's parser (`20 Oct`, `fri`, `+3`, `tomorrow`). An empty date field is no date. |
| Completing | `{"status": "completed"}`. Un-completing sends `{"status": "needsAction", "completed": null}`: without the `null` Google keeps the old completion time. |
| Subtasks | One level, as in Google's apps. A subtask whose parent is completed, missing or itself a subtask is shown as a task. A task with subtasks cannot become one. |
| Reordering | Four moves per task, each a `tasks.move`: up, down, indent (become the last subtask of the task above) and outdent (go right after the parent). The panel works out `parent` and `previous` from the order it shows. Buttons and keys; no dragging. |
| Overdue | An open task dated before today is overdue. It stays on its own day, drawn in the danger colour (outlined chip on the grids, the date in the panel). It is not moved to today. A completed task is never overdue. |
| Delete | Asks first with a second click or key press ("Delete? Click again"). Google deletes subtasks with their parent, and so does the cache. |
| Completed tasks | In a collapsed "Completed (n)" section of each list, newest first. Tasks Google marks `hidden` (cleared) are not read. |
| Several accounts | The panel lists every list of every account, ordered by account then title. With more than one account the list shows the account's email. A new task goes to the list chosen on the add row (the first one at first). |
| Recurring tasks, times | Not exposed by the API and not shown. |

## 1. Google client (`takt-google`, `task_writes.rs`)

```rust
insert_task(list_id, &body, parent, previous) -> Item<TaskFields>
patch_task(list_id, task_id, &patch)          -> Item<TaskFields>
delete_task(list_id, task_id)                 -> ()
move_task(list_id, task_id, parent, previous) -> Item<TaskFields>
```

`TaskFields` gains `notes`. They use `send_json`, so 429, 5xx and rate-limit 403s are tried again. A repeat after a 5xx that Google applied:

| Endpoint | Repeat |
|---|---|
| `tasks.insert` | Cannot be told from a new task: Google takes no client-chosen ID. A second task appears. Rare, and visible. |
| `tasks.patch`, `tasks.move` | Harmless: the same values are set again. |
| `tasks.delete` | Fails with 404 or 410, which count as deleted. |

## 2. Store (`takt-store`, `task_panel.rs`)

No migration.

- `task_lists()` and `tasks_all()` read what the panel shows. `TaskRow` has the title, notes (from the raw JSON), state, date, parent, position and completion time.
- `apply_task(account, list, task)` stores a task as Google returned it from a write: a page of one that leaves the checkpoint alone.
- `mark_task_deleted(account, list, task)` removes the row and its subtasks.
- `task_raw(account, list, task)` reads the stored JSON.
- `apply_tasks_page` now always names the task's list in the `ChangeSet`, not only when the task has a date, so the panel sees undated tasks change.

## 3. Sync (`takt-sync`)

```rust
Command::WriteTask(Box<TaskWriteRequest>)
TaskWriteRequest { id, account_id, list_id, op }
TaskOp::Create { body, parent, previous }
TaskOp::Update { task_id, patch }
TaskOp::Delete { task_id }
TaskOp::Move { task_id, parent, previous }
```

`AccountEngine::write_task` calls Google, stores the answer, announces it with `Changed`, and returns the outcome; the runtime sends `WriteDone` after. An account that is not running answers `NotSignedIn`. A 404 or 410 on an update or move removes the task from the cache and answers `Gone`; a delete of a task already gone is done. Errors map as for events: no connection is `Offline`, Google's own words are `Rejected`.

## 4. The model (`takt/src/tasks.rs`, no GPUI types)

- `build_panel(lists, tasks, accounts, today)` gives one `PanelList` per list with `open` (each subtask after its parent, by Google's position, which compares by length then text) and `done`. Each open task carries `Moves { up, down, indent, outdent }`, each `Option<Place { parent, previous }>`, `None` where the move is not possible.
- `create_body`, `edit_patch` (only differing fields) and `completion_patch` build what is sent. `read_due` reads a typed date.
- `chips_by_day` turns `tasks_due` into the grids' `TaskChip`s, open ones first. `Snapshot.tasks` holds them for the day, week and month views.

## 5. UI

### The panel (`ui/tasks_panel.rs`)

A right-hand panel, 340 px wide, shown with `g` or `MainView::toggle_tasks`. Top to bottom: title and Close; the add row (title, date, Add, and "In <list>" to change the list); a line for the last problem; and for each list its heading, its open tasks and its collapsed completed section.

A task row has a checkbox, the title (struck through when done), the first line of the notes, and the date ("Today", "Tomorrow", a short date; red when overdue). Subtasks are indented. The selected row shows its buttons: ↑ ↓ ⇥ ⇤ where the move is possible, Subtask, Edit, Delete. Edit replaces the row with a form: title, notes, date, Save, Cancel.

The panel is drawn beside the main view's key context, like the editor, so typing in its inputs does not fire the single-letter keys. Its list of tasks has its own context, `TasksList`, which does not include the inputs.

| Key (list focused) | Action |
|---|---|
| `g` | Hide the panel (`g` in the main view shows it) |
| `j`, `↓` / `k`, `↑` | Select the next / previous task |
| `Space`, `x` | Complete or un-complete |
| `Enter`, `e` | Edit |
| `Delete`, `Backspace` | Delete (second press confirms) |
| `Alt+↑`, `Alt+↓` | Move up, down |
| `Tab`, `Shift+Tab` | Indent, outdent |
| `a` | Focus the add row. `Enter` in its title or date adds |
| `Esc` | Hide the panel |

A completion shows in its checkbox at once and goes back with a message if Google refuses. Other failures of a move or delete are shown as a notification; failures of an add or an edit show in the panel, with the typed text kept.

### The grids (`ui/task_chips.rs`)

- **Day and week:** a row of task chips under the all-day events, one column per day, three chips high, then "+N more tasks" which opens the day.
- **Month:** each week row keeps its last lane for tasks: the day's first task and "+N" for the rest. Events lose that lane to "+N more" when the row is full.
- A chip is an outlined row with a checkbox and the title, unlike an event's filled bar. The checkbox completes or un-completes (`MainView::complete_task`); the title opens the task's details. Chips are not dragged.
- The panel need not be open for any of this. Completed tasks stay on their day, checked and struck through.

## 6. Tests

| Where | Tests |
|---|---|
| `takt-google` (6) | Each endpoint's path, query, body; no query when no place is given; a 204 delete and a 404; a repeat after 503 |
| `takt-store` (5) | Lists by title; notes, parent, position and hidden tasks; a written task and the checkpoint; delete with subtasks; raw JSON |
| `takt-sync` (8) | Against a fake Google: create, patch, move, delete (also of a missing task), a task Google no longer has, Google's refusal, offline; one command through the runtime |
| `takt` model (17) | Ordering, subtask nesting, orphans, the four moves, overdue, labels, bodies and patches, grid chips |
| `takt` window (25) | `g`; lists across accounts; collapsed completed section; adding by click and by key, in another list, offline, bad date; completing and un-completing; selection keys; editing, clearing a date, a failed edit; delete asking first; subtasks; every move by button and key, and impossible ones; chips in the week, day and month, their checkbox, their details, and a change arriving from sync |

`cargo run -p takt --example demo -- week tasks` opens the panel over made-up tasks: three lists on two accounts, subtasks, dates around today, an overdue task and completed ones. The demo answers task writes from its temporary cache.

## Known limits

- Nothing here has been sent to the real Tasks API. Request shapes follow the API reference and are tested against a fake. In particular, that Google refuses a second level of subtasks was not checked; takt does not offer one.
- A repeated `tasks.insert` after a 5xx can make two tasks.
- Reordering uses buttons and keys; dragging a task is not implemented.
- Moving a subtask whose parent is completed (shown as a task) detaches it from that parent in Google.
- The agenda still shows tasks read-only: no checkbox there.
- Tasks of read-only or shared lists are not told apart; Google refuses the write and takt shows its message.
- No toolbar button yet: `MainView::toggle_tasks` is there for one.
- Two edits to the same task from two places are not detected; the later one wins per field.

## Out of scope

ENG-52 (needs the owner's account); recurring tasks and times (not in the API); creating, renaming and deleting task lists; moving a task between lists; the offline outbox; notifications (6).
