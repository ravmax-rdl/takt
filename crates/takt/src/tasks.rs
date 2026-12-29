//! Tasks as the panel and the grids show them. Pure: no GPUI types.
//!
//! Two rules hold throughout:
//!
//! - **Overdue.** An open task whose date is before today is overdue. It
//!   stays on its own day, drawn in the warning colour; it is not moved to
//!   today. The panel marks its date the same way.
//! - **Subtasks.** Google Tasks nests one level. A subtask whose parent is
//!   completed, missing from the cache, or itself a subtask is shown as a
//!   top-level task.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{NaiveDate, NaiveTime};
use serde_json::{Value, json};
use takt_store::{AccountRow, TaskItem, TaskListRow, TaskRow};

use crate::agenda::{RowKey, short_date};
use crate::entry::parse_date;

/// The task a row, chip or write is about.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TaskRef {
    pub account_id: String,
    pub list_id: String,
    pub task_id: String,
}

impl TaskRef {
    pub fn of(row: &TaskRow) -> TaskRef {
        TaskRef {
            account_id: row.account_id.clone(),
            list_id: row.list_id.clone(),
            task_id: row.task_id.clone(),
        }
    }

    pub fn from_key(key: &RowKey) -> Option<TaskRef> {
        match key {
            RowKey::Task {
                account_id,
                list_id,
                task_id,
            } => Some(TaskRef {
                account_id: account_id.clone(),
                list_id: list_id.clone(),
                task_id: task_id.clone(),
            }),
            RowKey::Event { .. } => None,
        }
    }

    pub fn key(&self) -> RowKey {
        RowKey::Task {
            account_id: self.account_id.clone(),
            list_id: self.list_id.clone(),
            task_id: self.task_id.clone(),
        }
    }
}

/// Where `tasks.move` puts a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// `None` is the top level.
    pub parent: Option<String>,
    /// The sibling it goes after; `None` is first.
    pub previous: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Up,
    Down,
    Indent,
    Outdent,
}

/// What each reorder would do, where it is possible.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moves {
    pub up: Option<Place>,
    pub down: Option<Place>,
    pub indent: Option<Place>,
    pub outdent: Option<Place>,
}

impl Moves {
    pub fn get(&self, shift: Shift) -> Option<&Place> {
        match shift {
            Shift::Up => self.up.as_ref(),
            Shift::Down => self.down.as_ref(),
            Shift::Indent => self.indent.as_ref(),
            Shift::Outdent => self.outdent.as_ref(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelTask {
    pub task: TaskRef,
    pub title: String,
    pub notes: String,
    pub due: Option<NaiveDate>,
    /// The time of that day it was put on, if it was.
    pub time: Option<NaiveTime>,
    /// "Today", "Tomorrow" or a short date.
    pub due_label: Option<String>,
    pub done: bool,
    pub overdue: bool,
    /// 0 for a task, 1 for a subtask.
    pub depth: usize,
    pub moves: Moves,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelList {
    pub account_id: String,
    pub list_id: String,
    pub title: String,
    /// The account's email when several accounts are signed in.
    pub badge: Option<String>,
    /// Open tasks in list order, each subtask after its parent.
    pub open: Vec<PanelTask>,
    /// Completed tasks, the most recently completed first.
    pub done: Vec<PanelTask>,
}

/// Google's sort key is a digit string of fixed width in practice; comparing
/// by length first keeps a shorter one from sorting after a longer.
fn position_key(row: &TaskRow) -> (usize, &str) {
    (row.position.len(), row.position.as_str())
}

pub fn due_label(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        _ => short_date(date, today),
    }
}

fn panel_task(row: &TaskRow, depth: usize, moves: Moves, today: NaiveDate) -> PanelTask {
    PanelTask {
        task: TaskRef::of(row),
        title: row.title.clone(),
        notes: row.notes.clone(),
        due: row.due_date,
        time: row.time,
        due_label: row.due_date.map(|d| due_label(d, today)),
        done: row.completed,
        overdue: !row.completed && row.due_date.is_some_and(|d| d < today),
        depth,
        moves,
    }
}

/// One panel list per task list, in the order of `lists`.
pub fn build_panel(
    lists: &[TaskListRow],
    tasks: &[TaskRow],
    accounts: &[AccountRow],
    today: NaiveDate,
) -> Vec<PanelList> {
    lists
        .iter()
        .map(|list| {
            let rows: Vec<&TaskRow> = tasks
                .iter()
                .filter(|t| t.account_id == list.account_id && t.list_id == list.list_id)
                .collect();
            let (open, done) = layout(&rows, today);
            PanelList {
                account_id: list.account_id.clone(),
                list_id: list.list_id.clone(),
                title: list.title.clone(),
                badge: (accounts.len() > 1)
                    .then(|| {
                        accounts
                            .iter()
                            .find(|a| a.account_id == list.account_id)
                            .map(|a| a.email.clone())
                    })
                    .flatten(),
                open,
                done,
            }
        })
        .collect()
}

fn layout(rows: &[&TaskRow], today: NaiveDate) -> (Vec<PanelTask>, Vec<PanelTask>) {
    let open_rows: Vec<&TaskRow> = rows.iter().copied().filter(|t| !t.completed).collect();
    // Only a top-level open task can have subtasks.
    let top_ids: HashSet<&str> = open_rows
        .iter()
        .filter(|t| t.parent.is_none())
        .map(|t| t.task_id.as_str())
        .collect();
    let is_child = |t: &TaskRow| t.parent.as_deref().is_some_and(|p| top_ids.contains(p));
    let mut tops: Vec<&TaskRow> = open_rows.iter().copied().filter(|t| !is_child(t)).collect();
    tops.sort_by_key(|t| position_key(t));
    let mut children: HashMap<&str, Vec<&TaskRow>> = HashMap::new();
    for child in open_rows.iter().copied().filter(|t| is_child(t)) {
        if let Some(parent) = child.parent.as_deref() {
            children.entry(parent).or_default().push(child);
        }
    }
    for siblings in children.values_mut() {
        siblings.sort_by_key(|t| position_key(t));
    }

    let mut open = Vec::new();
    for (ix, row) in tops.iter().enumerate() {
        let kids = children.get(row.task_id.as_str());
        let moves = Moves {
            up: (ix > 0).then(|| Place {
                parent: None,
                previous: ix.checked_sub(2).map(|p| tops[p].task_id.clone()),
            }),
            down: tops.get(ix + 1).map(|next| Place {
                parent: None,
                previous: Some(next.task_id.clone()),
            }),
            // A task with subtasks of its own cannot become one: one level only.
            indent: tops
                .get(ix.wrapping_sub(1))
                .filter(|_| ix > 0 && kids.is_none())
                .map(|above| Place {
                    parent: Some(above.task_id.clone()),
                    previous: children
                        .get(above.task_id.as_str())
                        .and_then(|k| k.last())
                        .map(|k| k.task_id.clone()),
                }),
            outdent: None,
        };
        open.push(panel_task(row, 0, moves, today));
        let siblings = kids.map(Vec::as_slice).unwrap_or_default();
        for (cx, child) in siblings.iter().enumerate() {
            let moves = Moves {
                up: (cx > 0).then(|| Place {
                    parent: Some(row.task_id.clone()),
                    previous: cx.checked_sub(2).map(|p| siblings[p].task_id.clone()),
                }),
                down: siblings.get(cx + 1).map(|next| Place {
                    parent: Some(row.task_id.clone()),
                    previous: Some(next.task_id.clone()),
                }),
                indent: None,
                // Right after its parent at the top level.
                outdent: Some(Place {
                    parent: None,
                    previous: Some(row.task_id.clone()),
                }),
            };
            open.push(panel_task(child, 1, moves, today));
        }
    }

    let mut finished: Vec<&TaskRow> = rows.iter().copied().filter(|t| t.completed).collect();
    finished.sort_by(|a, b| {
        (Reverse(a.completed_at), a.title.to_lowercase(), &a.task_id).cmp(&(
            Reverse(b.completed_at),
            b.title.to_lowercase(),
            &b.task_id,
        ))
    });
    let done = finished
        .into_iter()
        .map(|row| panel_task(row, 0, Moves::default(), today))
        .collect();
    (open, done)
}

/// Google wants `due` as an RFC 3339 time; only the date is kept.
pub fn due_json(date: NaiveDate) -> Value {
    json!(format!("{}T00:00:00.000Z", date.format("%Y-%m-%d")))
}

/// What the user typed as a date: empty is no date.
pub fn read_due(text: &str, today: NaiveDate) -> Result<Option<NaiveDate>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    parse_date(text, today)
        .map(Some)
        .ok_or_else(|| format!("\"{text}\" is not a date. Try 24 Dec, fri, +3 or tomorrow."))
}

/// The body of a new task. Empty notes and no date are left out.
pub fn create_body(title: &str, notes: &str, due: Option<NaiveDate>) -> Value {
    let mut body = json!({"title": title.trim()});
    if !notes.trim().is_empty() {
        body["notes"] = notes.into();
    }
    if let Some(date) = due {
        body["due"] = due_json(date);
    }
    body
}

/// What an edit changed, as `tasks.patch` takes it: only the fields that
/// differ from `old`, a cleared one as `null`. `{}` when nothing changed.
pub fn edit_patch(old: &PanelTask, title: &str, notes: &str, due: Option<NaiveDate>) -> Value {
    let mut patch = serde_json::Map::new();
    if title.trim() != old.title {
        patch.insert("title".into(), title.trim().into());
    }
    if notes != old.notes {
        patch.insert(
            "notes".into(),
            if notes.trim().is_empty() {
                Value::Null
            } else {
                notes.into()
            },
        );
    }
    if due != old.due {
        patch.insert("due".into(), due.map_or(Value::Null, due_json));
    }
    Value::Object(patch)
}

/// Completing sets `status`; un-completing must also clear `completed`, or
/// Google keeps the old completion time.
pub fn completion_patch(done: bool) -> Value {
    if done {
        json!({"status": "completed"})
    } else {
        json!({"status": "needsAction", "completed": null})
    }
}

/// A dated task as a grid draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskChip {
    pub task: TaskRef,
    pub title: String,
    pub list_title: String,
    /// When it has a time of day it is drawn on the hours, not above them.
    pub time: Option<NaiveTime>,
    pub done: bool,
    pub overdue: bool,
}

/// Dated tasks of `from..to` by day, each day's open tasks first, then those
/// without a time, by time and by title.
pub fn chips_by_day(
    tasks: &[TaskItem],
    today: NaiveDate,
    from: NaiveDate,
    to: NaiveDate,
) -> BTreeMap<NaiveDate, Vec<TaskChip>> {
    let mut days: BTreeMap<NaiveDate, Vec<TaskChip>> = BTreeMap::new();
    for t in tasks
        .iter()
        .filter(|t| t.due_date >= from && t.due_date < to)
    {
        days.entry(t.due_date).or_default().push(TaskChip {
            task: TaskRef {
                account_id: t.account_id.clone(),
                list_id: t.list_id.clone(),
                task_id: t.task_id.clone(),
            },
            title: if t.title.trim().is_empty() {
                "(No title)".into()
            } else {
                // The estimate has a label of its own in the panel.
                crate::plan::strip_estimate(&t.title)
            },
            list_title: t.list_title.clone(),
            time: t.time,
            done: t.completed,
            overdue: !t.completed && t.due_date < today,
        });
    }
    for chips in days.values_mut() {
        chips.sort_by_cached_key(|c| {
            (
                c.done,
                c.time,
                c.title.to_lowercase(),
                c.task.task_id.clone(),
            )
        });
    }
    days
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone as _, Utc};

    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn row(id: &str, parent: Option<&str>, position: &str) -> TaskRow {
        TaskRow {
            account_id: "acc".into(),
            list_id: "L1".into(),
            task_id: id.into(),
            title: id.to_uppercase(),
            notes: String::new(),
            completed: false,
            due_date: None,
            time: None,
            parent: parent.map(str::to_owned),
            position: position.into(),
            completed_at: None,
        }
    }

    fn list() -> TaskListRow {
        TaskListRow {
            account_id: "acc".into(),
            list_id: "L1".into(),
            title: "Home".into(),
        }
    }

    fn ids(tasks: &[PanelTask]) -> Vec<(&str, usize)> {
        tasks
            .iter()
            .map(|t| (t.task.task_id.as_str(), t.depth))
            .collect()
    }

    fn place(parent: Option<&str>, previous: Option<&str>) -> Option<Place> {
        Some(Place {
            parent: parent.map(str::to_owned),
            previous: previous.map(str::to_owned),
        })
    }

    #[test]
    fn subtasks_sit_under_their_parent_in_position_order() {
        let tasks = [
            row("b", None, "00000000000000000002"),
            row("a", None, "00000000000000000001"),
            row("a2", Some("a"), "00000000000000000002"),
            row("a1", Some("a"), "00000000000000000001"),
        ];
        let panel = build_panel(&[list()], &tasks, &[], d(23));
        assert_eq!(
            ids(&panel[0].open),
            [("a", 0), ("a1", 1), ("a2", 1), ("b", 0)]
        );
    }

    #[test]
    fn a_longer_position_sorts_after_a_shorter_one() {
        let tasks = [row("long", None, "100"), row("short", None, "99")];
        let panel = build_panel(&[list()], &tasks, &[], d(23));
        assert_eq!(ids(&panel[0].open), [("short", 0), ("long", 0)]);
    }

    #[test]
    fn a_subtask_of_a_completed_or_missing_parent_is_shown_on_its_own() {
        let mut parent = row("p", None, "1");
        parent.completed = true;
        let tasks = [
            parent,
            row("c", Some("p"), "1"),
            row("o", Some("gone"), "2"),
        ];
        let panel = build_panel(&[list()], &tasks, &[], d(23));
        assert_eq!(ids(&panel[0].open), [("c", 0), ("o", 0)]);
        assert_eq!(ids(&panel[0].done), [("p", 0)]);
    }

    #[test]
    fn completed_tasks_come_newest_first() {
        let done = |id: &str, hour: u32| {
            let mut t = row(id, None, "1");
            t.completed = true;
            t.completed_at = Some(Utc.with_ymd_and_hms(2026, 12, 20, hour, 0, 0).unwrap());
            t
        };
        let tasks = [done("early", 8), done("late", 17)];
        let panel = build_panel(&[list()], &tasks, &[], d(23));
        assert_eq!(ids(&panel[0].done), [("late", 0), ("early", 0)]);
    }

    #[test]
    fn up_and_down_place_a_task_after_the_right_sibling() {
        let tasks = [
            row("a", None, "1"),
            row("b", None, "2"),
            row("c", None, "3"),
        ];
        let open = &build_panel(&[list()], &tasks, &[], d(23))[0].open;
        assert_eq!(open[0].moves.up, None, "the first cannot go up");
        assert_eq!(open[0].moves.down, place(None, Some("b")));
        // b goes up to be first: after nothing.
        assert_eq!(open[1].moves.up, place(None, None));
        assert_eq!(open[1].moves.down, place(None, Some("c")));
        // c goes up to sit after a.
        assert_eq!(open[2].moves.up, place(None, Some("a")));
        assert_eq!(open[2].moves.down, None);
    }

    #[test]
    fn indent_goes_under_the_task_above_after_its_last_subtask() {
        let tasks = [
            row("a", None, "1"),
            row("a1", Some("a"), "1"),
            row("b", None, "2"),
        ];
        let open = &build_panel(&[list()], &tasks, &[], d(23))[0].open;
        let b = open.iter().find(|t| t.task.task_id == "b").unwrap();
        assert_eq!(b.moves.indent, place(Some("a"), Some("a1")));
        let a = &open[0];
        assert_eq!(a.moves.indent, None, "nothing above the first");
        assert_eq!(a.moves.outdent, None);
    }

    #[test]
    fn a_task_with_subtasks_cannot_be_indented() {
        let tasks = [
            row("a", None, "1"),
            row("b", None, "2"),
            row("b1", Some("b"), "1"),
        ];
        let open = &build_panel(&[list()], &tasks, &[], d(23))[0].open;
        assert_eq!(open[1].task.task_id, "b");
        assert_eq!(open[1].moves.indent, None);
    }

    #[test]
    fn outdent_puts_a_subtask_right_after_its_parent() {
        let tasks = [
            row("a", None, "1"),
            row("a1", Some("a"), "1"),
            row("a2", Some("a"), "2"),
        ];
        let open = &build_panel(&[list()], &tasks, &[], d(23))[0].open;
        assert_eq!(open[1].moves.outdent, place(None, Some("a")));
        assert_eq!(open[1].moves.up, None);
        assert_eq!(open[1].moves.down, place(Some("a"), Some("a2")));
        assert_eq!(open[2].moves.up, place(Some("a"), None));
    }

    #[test]
    fn overdue_means_open_and_before_today() {
        let mut late = row("late", None, "1");
        late.due_date = Some(d(20));
        let mut done = row("done", None, "2");
        done.due_date = Some(d(20));
        done.completed = true;
        let mut today = row("today", None, "3");
        today.due_date = Some(d(23));
        let panel = build_panel(&[list()], &[late, done, today], &[], d(23));
        assert!(panel[0].open[0].overdue);
        assert!(!panel[0].open[1].overdue);
        assert!(!panel[0].done[0].overdue);
        assert_eq!(panel[0].open[1].due_label.as_deref(), Some("Today"));
        assert_eq!(panel[0].open[0].due_label.as_deref(), Some("Sun 20 Dec"));
    }

    #[test]
    fn due_labels_name_the_near_days() {
        assert_eq!(due_label(d(24), d(23)), "Tomorrow");
        assert_eq!(due_label(d(22), d(23)), "Yesterday");
        assert_eq!(
            due_label(NaiveDate::from_ymd_opt(2027, 1, 4).unwrap(), d(23)),
            "Mon 4 Jan 2027"
        );
    }

    #[test]
    fn the_badge_names_the_account_only_when_there_are_several() {
        let account = |id: &str| AccountRow {
            account_id: id.into(),
            email: format!("{id}@example.com"),
            status: takt_store::AccountStatus::Ok,
        };
        let one = build_panel(&[list()], &[], &[account("acc")], d(23));
        assert_eq!(one[0].badge, None);
        let two = build_panel(&[list()], &[], &[account("acc"), account("b")], d(23));
        assert_eq!(two[0].badge.as_deref(), Some("acc@example.com"));
    }

    #[test]
    fn typed_dates_are_read_and_empty_means_none() {
        assert_eq!(read_due("", d(23)), Ok(None));
        assert_eq!(read_due(" tomorrow ", d(23)), Ok(Some(d(24))));
        assert_eq!(read_due("+3", d(23)), Ok(Some(d(26))));
        assert!(read_due("someday", d(23)).is_err());
    }

    #[test]
    fn a_new_task_body_leaves_out_what_is_empty() {
        assert_eq!(
            create_body(" Pay rent ", "", None),
            json!({"title": "Pay rent"})
        );
        assert_eq!(
            create_body("Pay rent", "Flat 4", Some(d(24))),
            json!({"title": "Pay rent", "notes": "Flat 4", "due": "2026-12-24T00:00:00.000Z"})
        );
    }

    #[test]
    fn an_edit_patch_holds_only_what_changed_and_clears_with_null() {
        let mut r = row("a", None, "1");
        r.title = "Pay rent".into();
        r.notes = "Flat 4".into();
        r.due_date = Some(d(24));
        let old = panel_task(&r, 0, Moves::default(), d(23));
        assert_eq!(
            edit_patch(&old, "Pay rent", "Flat 4", Some(d(24))),
            json!({})
        );
        assert_eq!(
            edit_patch(&old, "Pay the rent", "Flat 4", Some(d(24))),
            json!({"title": "Pay the rent"})
        );
        assert_eq!(
            edit_patch(&old, "Pay rent", "", None),
            json!({"notes": null, "due": null})
        );
        assert_eq!(
            edit_patch(&old, "Pay rent", "Flat 4", Some(d(26))),
            json!({"due": "2026-12-26T00:00:00.000Z"})
        );
    }

    #[test]
    fn completing_and_uncompleting_patch_the_status() {
        assert_eq!(completion_patch(true), json!({"status": "completed"}));
        assert_eq!(
            completion_patch(false),
            json!({"status": "needsAction", "completed": null})
        );
    }

    fn item(id: &str, title: &str, day: u32, completed: bool) -> TaskItem {
        TaskItem {
            account_id: "acc".into(),
            list_id: "L1".into(),
            list_title: "Home".into(),
            task_id: id.into(),
            title: title.into(),
            due_date: d(day),
            time: None,
            completed,
        }
    }

    #[test]
    fn grid_chips_group_by_day_with_open_tasks_first_and_overdue_flagged() {
        let tasks = [
            item("1", "b done", 24, true),
            item("2", "a open", 24, false),
            item("3", "late", 20, false),
            item("4", "outside", 30, false),
            item("5", "", 20, true),
        ];
        let days = chips_by_day(&tasks, d(23), d(19), d(26));
        assert_eq!(days.keys().copied().collect::<Vec<_>>(), [d(20), d(24)]);
        let on_24: Vec<_> = days[&d(24)].iter().map(|c| c.title.as_str()).collect();
        assert_eq!(on_24, ["a open", "b done"]);
        let on_20 = &days[&d(20)];
        assert!(on_20[0].overdue && on_20[0].title == "late");
        assert!(!on_20[1].overdue, "a completed task is never overdue");
        assert_eq!(on_20[1].title, "(No title)");
    }

    #[test]
    fn grid_chips_without_a_time_come_before_those_with_one() {
        let at = |id: &str, hour| TaskItem {
            time: NaiveTime::from_hms_opt(hour, 0, 0),
            ..item(id, id, 24, false)
        };
        let tasks = [at("a", 15), at("b", 9), item("c", "c", 24, false)];
        let days = chips_by_day(&tasks, d(23), d(19), d(26));
        let order: Vec<_> = days[&d(24)].iter().map(|c| c.title.as_str()).collect();
        assert_eq!(order, ["c", "b", "a"]);
    }

    #[test]
    fn an_estimate_in_a_title_is_not_drawn_on_the_grid() {
        let tasks = [item("1", "Tax return ~45m", 24, false)];
        let days = chips_by_day(&tasks, d(23), d(19), d(26));
        assert_eq!(days[&d(24)][0].title, "Tax return");
    }

    #[test]
    fn task_refs_round_trip_through_row_keys() {
        let task = TaskRef {
            account_id: "a".into(),
            list_id: "l".into(),
            task_id: "t".into(),
        };
        assert_eq!(TaskRef::from_key(&task.key()), Some(task));
    }
}
