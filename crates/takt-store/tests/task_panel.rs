use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::json;
use takt_google::model::{Item, TaskFields, TaskListFields};
use takt_store::*;

fn task(value: serde_json::Value) -> Item<TaskFields> {
    Item::from_value(value).unwrap()
}

fn seeded() -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store.upsert_account("acc", "me@example.com").unwrap();
    let lists: Vec<Item<TaskListFields>> = [("L2", "Work"), ("L1", "Home")]
        .map(|(id, title)| Item::from_value(json!({"id": id, "title": title})).unwrap())
        .into();
    store.apply_task_lists("acc", &lists).unwrap();
    store
}

#[test]
fn lists_are_read_by_title() {
    let store = seeded();
    let titles: Vec<_> = store
        .task_lists()
        .unwrap()
        .into_iter()
        .map(|l| l.title)
        .collect();
    assert_eq!(titles, ["Home", "Work"]);
}

#[test]
fn tasks_are_read_with_notes_parent_and_position_but_not_hidden_ones() {
    let mut store = seeded();
    store
        .apply_tasks_page("acc", "L1", &[
            task(json!({"id": "a", "title": "Plan", "notes": "Bring the list", "status": "needsAction",
                        "due": "2026-12-24T00:00:00.000Z", "position": "00000000000000000002"})),
            task(json!({"id": "b", "title": "Book", "status": "needsAction", "parent": "a",
                        "position": "00000000000000000001"})),
            task(json!({"id": "c", "title": "Old", "status": "completed", "hidden": true})),
            task(json!({"id": "d", "title": "Done", "status": "completed",
                        "completed": "2026-12-20T10:00:00.000Z"})),
        ], None)
        .unwrap();
    let mut rows = store.tasks_all().unwrap();
    rows.sort_by(|a, b| a.task_id.cmp(&b.task_id));
    let ids: Vec<_> = rows.iter().map(|r| r.task_id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "d"]);
    assert_eq!(rows[0].notes, "Bring the list");
    assert_eq!(
        rows[0].due_date,
        Some(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap())
    );
    assert_eq!(rows[1].parent.as_deref(), Some("a"));
    assert_eq!(rows[1].position, "00000000000000000001");
    assert!(rows[2].completed && rows[2].completed_at.is_some());
    assert!(!rows[0].completed);
}

#[test]
fn a_written_task_is_stored_without_moving_the_checkpoint_and_says_what_changed() {
    let mut store = seeded();
    let changes = store
        .apply_task(
            "acc",
            "L1",
            &task(json!({"id": "a", "title": "Undated", "updated": "2026-12-23T10:00:00.000Z"})),
        )
        .unwrap();
    assert!(changes.task_lists.contains("L1"), "an undated task counts");
    assert_eq!(store.task_checkpoint("acc", "L1").unwrap(), None);

    let changes = store
        .apply_task(
            "acc",
            "L1",
            &task(json!({"id": "a", "title": "Dated", "due": "2026-12-24T00:00:00.000Z"})),
        )
        .unwrap();
    assert!(changes.span.is_some(), "a dated task names its day");
    assert_eq!(store.tasks_all().unwrap()[0].title, "Dated");
}

#[test]
fn deleting_a_task_takes_its_subtasks_and_names_their_days() {
    let mut store = seeded();
    store
        .apply_tasks_page("acc", "L1", &[
            task(json!({"id": "a", "title": "Parent", "due": "2026-12-24T00:00:00.000Z"})),
            task(json!({"id": "b", "title": "Child", "parent": "a", "due": "2026-12-26T00:00:00.000Z"})),
            task(json!({"id": "c", "title": "Other"})),
        ], None)
        .unwrap();
    let changes = store.mark_task_deleted("acc", "L1", "a").unwrap();
    let rows = store.tasks_all().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].task_id, "c");
    let span = changes.span.unwrap();
    let day = |d: u32| {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
    };
    assert!(span.overlaps(day(24), day(24)) && span.overlaps(day(26), day(26)));
    // Deleting what is not there is not an error.
    store.mark_task_deleted("acc", "L1", "zzz").unwrap();
}

#[test]
fn the_raw_json_of_a_task_is_kept() {
    let mut store = seeded();
    store
        .apply_task(
            "acc",
            "L1",
            &task(json!({"id": "a", "title": "x", "webViewLink": "https://example.com"})),
        )
        .unwrap();
    let raw = store.task_raw("acc", "L1", "a").unwrap().unwrap();
    assert_eq!(raw["webViewLink"], "https://example.com");
    assert!(store.task_raw("acc", "L1", "none").unwrap().is_none());
}

fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
    let date = NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    date.and_hms_opt(hour, minute, 0).unwrap()
}

fn due(id: &str, day: u32) -> Item<TaskFields> {
    task(json!({"id": id, "title": id, "status": "needsAction",
                "due": format!("2026-12-{day}T00:00:00.000Z")}))
}

/// The time of the task "a", as the panel and as the calendar read it.
fn time_of_a(store: &Store) -> Option<NaiveTime> {
    let rows = store.tasks_all().unwrap();
    let panel = rows.iter().find(|r| r.task_id == "a").unwrap().time;
    let (from, to) = (at(1, 0, 0).date(), at(31, 0, 0).date());
    let due = store.tasks_due(from, to).unwrap();
    assert_eq!(due.iter().find(|t| t.task_id == "a").unwrap().time, panel);
    panel
}

#[test]
fn a_time_outlives_a_sync_and_holds_for_its_date_only() {
    let mut store = seeded();
    store.apply_task("acc", "L1", &due("a", 24)).unwrap();
    assert_eq!(time_of_a(&store), None);

    let changes = store
        .set_task_time("acc", "L1", "a", Some(at(24, 14, 30)))
        .unwrap();
    assert!(changes.task_lists.contains("L1"));
    assert_eq!(time_of_a(&store), NaiveTime::from_hms_opt(14, 30, 0));

    // Google sends the task again, without a time as always.
    store.apply_task("acc", "L1", &due("a", 24)).unwrap();
    assert_eq!(time_of_a(&store), NaiveTime::from_hms_opt(14, 30, 0));

    // Its date was changed somewhere else: the time was for the old one.
    store.apply_task("acc", "L1", &due("a", 25)).unwrap();
    assert_eq!(time_of_a(&store), None);

    store
        .set_task_time("acc", "L1", "a", Some(at(25, 9, 0)))
        .unwrap();
    assert_eq!(time_of_a(&store), NaiveTime::from_hms_opt(9, 0, 0));
    store.set_task_time("acc", "L1", "a", None).unwrap();
    assert_eq!(time_of_a(&store), None);
}

#[test]
fn a_deleted_task_takes_its_time_with_it() {
    let mut store = seeded();
    store.apply_task("acc", "L1", &due("a", 24)).unwrap();
    store
        .set_task_time("acc", "L1", "a", Some(at(24, 14, 30)))
        .unwrap();
    store.mark_task_deleted("acc", "L1", "a").unwrap();
    store.apply_task("acc", "L1", &due("a", 24)).unwrap();
    assert_eq!(time_of_a(&store), None);
}
