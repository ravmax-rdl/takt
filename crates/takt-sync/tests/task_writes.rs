//! `AccountEngine::write_task` against a fake Google.

mod common;

use chrono::{NaiveDate, NaiveTime};
use common::*;
use serde_json::{Value, json};
use takt_google::model::{Item, TaskListFields};
use takt_sync::{SyncEvent, TaskOp, TaskWriteRequest, WriteError, WriteOutcome};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

const TASKS: &str = "/tasks/v1/lists/L1/tasks";

fn request(op: TaskOp) -> TaskWriteRequest {
    TaskWriteRequest {
        id: 9,
        account_id: "acc".into(),
        list_id: "L1".into(),
        op,
    }
}

fn seed_list(f: &Fake) {
    let list: Item<TaskListFields> =
        Item::from_value(json!({"id": "L1", "title": "My Tasks"})).unwrap();
    f.store
        .lock()
        .unwrap()
        .apply_task_lists("acc", &[list])
        .unwrap();
}

fn google_task(id: &str, title: &str) -> Value {
    json!({"id": id, "title": title, "status": "needsAction", "position": "00000000000000000001"})
}

fn stored_titles(f: &Fake) -> Vec<String> {
    let mut rows = f.store.lock().unwrap().tasks_all().unwrap();
    rows.sort_by(|a, b| a.task_id.cmp(&b.task_id));
    rows.into_iter().map(|r| r.title).collect()
}

fn announced(f: &Fake) -> bool {
    let mut seen = false;
    while let Ok(event) = f.events.try_recv() {
        seen |= matches!(event, SyncEvent::Changed { changes, .. } if changes.task_lists.contains("L1"));
    }
    seen
}

#[tokio::test]
async fn a_created_task_is_stored_and_announced() {
    let f = fake().await;
    seed_list(&f);
    let body = json!({"title": "Pay rent", "due": "2026-12-24T00:00:00.000Z"});
    Mock::given(method("POST"))
        .and(path(TASKS))
        .and(query_param("parent", "p1"))
        .and(body_json(&body))
        .respond_with(ok(google_task("t1", "Pay rent")))
        .expect(1)
        .mount(&f.server)
        .await;
    let outcome = f
        .engine
        .write_task(&request(TaskOp::Create {
            body,
            parent: Some("p1".into()),
            previous: None,
        }))
        .await;
    assert_eq!(
        outcome,
        Ok(WriteOutcome {
            calendar_id: "L1".into(),
            event_id: "t1".into()
        })
    );
    assert_eq!(stored_titles(&f), ["Pay rent"]);
    assert!(announced(&f));
}

#[tokio::test]
async fn an_update_patches_only_what_changed_and_stores_the_answer() {
    let f = fake().await;
    seed_list(&f);
    f.store
        .lock()
        .unwrap()
        .apply_task(
            "acc",
            "L1",
            &Item::from_value(google_task("t1", "Old")).unwrap(),
        )
        .unwrap();
    let patch = json!({"status": "completed"});
    let mut done = google_task("t1", "Old");
    done["status"] = "completed".into();
    Mock::given(method("PATCH"))
        .and(path(format!("{TASKS}/t1")))
        .and(body_json(&patch))
        .respond_with(ok(done))
        .expect(1)
        .mount(&f.server)
        .await;
    f.engine
        .write_task(&request(TaskOp::Update {
            task_id: "t1".into(),
            patch,
        }))
        .await
        .unwrap();
    let rows = f.store.lock().unwrap().tasks_all().unwrap();
    assert!(rows[0].completed);
    assert!(announced(&f));
}

#[tokio::test]
async fn a_move_stores_the_new_place() {
    let f = fake().await;
    seed_list(&f);
    let mut moved = google_task("t1", "Child");
    moved["parent"] = "p1".into();
    Mock::given(method("POST"))
        .and(path(format!("{TASKS}/t1/move")))
        .and(query_param("parent", "p1"))
        .and(query_param("previous", "s1"))
        .respond_with(ok(moved))
        .expect(1)
        .mount(&f.server)
        .await;
    f.engine
        .write_task(&request(TaskOp::Move {
            task_id: "t1".into(),
            parent: Some("p1".into()),
            previous: Some("s1".into()),
        }))
        .await
        .unwrap();
    let rows = f.store.lock().unwrap().tasks_all().unwrap();
    assert_eq!(rows[0].parent.as_deref(), Some("p1"));
}

#[tokio::test]
async fn a_delete_removes_the_task_and_a_task_already_gone_counts_as_deleted() {
    let f = fake().await;
    seed_list(&f);
    for id in ["t1", "t2"] {
        f.store
            .lock()
            .unwrap()
            .apply_task("acc", "L1", &Item::from_value(google_task(id, id)).unwrap())
            .unwrap();
    }
    Mock::given(method("DELETE"))
        .and(path(format!("{TASKS}/t1")))
        .respond_with(ResponseTemplate::new(204))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{TASKS}/t2")))
        .respond_with(ResponseTemplate::new(404))
        .mount(&f.server)
        .await;
    for id in ["t1", "t2"] {
        f.engine
            .write_task(&request(TaskOp::Delete { task_id: id.into() }))
            .await
            .unwrap();
    }
    assert!(stored_titles(&f).is_empty());
}

#[tokio::test]
async fn updating_a_task_google_no_longer_has_reports_gone_and_drops_it() {
    let f = fake().await;
    seed_list(&f);
    f.store
        .lock()
        .unwrap()
        .apply_task(
            "acc",
            "L1",
            &Item::from_value(google_task("t1", "x")).unwrap(),
        )
        .unwrap();
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&f.server)
        .await;
    let result = f
        .engine
        .write_task(&request(TaskOp::Update {
            task_id: "t1".into(),
            patch: json!({"title": "y"}),
        }))
        .await;
    assert_eq!(result, Err(WriteError::Gone));
    assert!(stored_titles(&f).is_empty());
}

#[tokio::test]
async fn google_refusing_a_write_changes_nothing_and_says_why() {
    let f = fake().await;
    seed_list(&f);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(
            json!({"error": {"code": 400, "message": "Invalid value for: due", "errors": []}}),
        ))
        .mount(&f.server)
        .await;
    let result = f
        .engine
        .write_task(&request(TaskOp::Create {
            body: json!({"title": "x"}),
            parent: None,
            previous: None,
        }))
        .await;
    assert!(matches!(result, Err(WriteError::Rejected(_))), "{result:?}");
    assert!(stored_titles(&f).is_empty());
}

#[tokio::test]
async fn offline_fails_with_a_message_and_changes_nothing() {
    let (store, _events, engine) = engine_for("http://127.0.0.1:1", None);
    let result = engine
        .write_task(&request(TaskOp::Create {
            body: json!({"title": "Pay rent"}),
            parent: None,
            previous: None,
        }))
        .await;
    assert_eq!(result, Err(WriteError::Offline));
    assert!(store.lock().unwrap().tasks_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_scheduled_task_sends_its_date_and_keeps_its_time_here() {
    let f = fake().await;
    seed_list(&f);
    let day = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    let half_two = NaiveTime::from_hms_opt(14, 30, 0);
    let mut stored = google_task("t1", "Pay rent");
    stored["due"] = "2026-12-24T00:00:00.000Z".into();
    Mock::given(method("PATCH"))
        .and(path(format!("{TASKS}/t1")))
        .and(body_json(json!({"due": "2026-12-24T00:00:00.000Z"})))
        .respond_with(ok(stored))
        .expect(2)
        .mount(&f.server)
        .await;
    let when = |f: &Fake| {
        let rows = f.store.lock().unwrap().tasks_all().unwrap();
        (rows[0].due_date, rows[0].time)
    };
    let schedule = |time| {
        request(TaskOp::Schedule {
            task_id: "t1".into(),
            due: Some(day),
            time,
        })
    };
    let outcome = f.engine.write_task(&schedule(half_two)).await.unwrap();
    assert_eq!(
        (outcome.calendar_id.as_str(), outcome.event_id.as_str()),
        ("L1", "t1")
    );
    assert_eq!(when(&f), (Some(day), half_two));
    // Told once, when both are stored.
    assert!(matches!(f.events.try_recv(), Ok(SyncEvent::Changed { .. })));
    assert!(f.events.try_recv().is_err());

    f.engine.write_task(&schedule(None)).await.unwrap();
    assert_eq!(when(&f), (Some(day), None));
}

#[tokio::test]
async fn a_schedule_google_refuses_keeps_no_time() {
    let f = fake().await;
    seed_list(&f);
    let day = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    let mut old = google_task("t1", "Pay rent");
    old["due"] = "2026-12-24T00:00:00.000Z".into();
    f.store
        .lock()
        .unwrap()
        .apply_task("acc", "L1", &Item::from_value(old).unwrap())
        .unwrap();
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(400))
        .mount(&f.server)
        .await;
    f.engine
        .write_task(&request(TaskOp::Schedule {
            task_id: "t1".into(),
            due: Some(day),
            time: NaiveTime::from_hms_opt(14, 30, 0),
        }))
        .await
        .unwrap_err();
    assert_eq!(f.store.lock().unwrap().tasks_all().unwrap()[0].time, None);
}
