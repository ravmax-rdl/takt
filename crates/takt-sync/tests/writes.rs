//! `AccountEngine::write` against a fake Google.

mod common;

use chrono::{TimeZone, Utc};
use common::*;
use serde_json::{Value, json};
use takt_google::model::{CalendarListEntry, Item};
use takt_store::When;
use takt_sync::{InstanceOf, Recreate, SyncEvent, WriteError, WriteOp, WriteOutcome, WriteRequest};
use wiremock::matchers::{body_json, body_partial_json, header, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

const EVENTS: &str = "/calendar/v3/calendars/cal/events";

/// A fake with calendars "cal" and "work" in the store.
async fn fake_with_calendars() -> Fake {
    let f = fake().await;
    let calendars: Vec<Item<CalendarListEntry>> = ["cal", "work"]
        .iter()
        .map(|id| Item::from_value(json!({"id": id, "selected": true, "timeZone": "UTC"})).unwrap())
        .collect();
    f.store
        .lock()
        .unwrap()
        .apply_calendar_list_page("acc", &calendars, None)
        .unwrap();
    f
}

fn request(op: WriteOp) -> WriteRequest {
    WriteRequest {
        id: 7,
        account_id: "acc".into(),
        calendar_id: "cal".into(),
        op,
        notify_guests: false,
    }
}

fn versioned(id: &str, etag: &str, summary: &str) -> Value {
    let mut value = event(id, 20);
    value["etag"] = etag.into();
    value["summary"] = summary.into();
    value
}

fn seed(f: &Fake, calendar: &str, value: Value) {
    f.store
        .lock()
        .unwrap()
        .apply_event("acc", calendar, &Item::from_value(value).unwrap())
        .unwrap();
    while f.events.try_recv().is_ok() {}
}

fn raw(f: &Fake, calendar: &str, id: &str) -> Option<Value> {
    f.store
        .lock()
        .unwrap()
        .event_raw("acc", calendar, id)
        .unwrap()
}

fn changed(f: &Fake) -> usize {
    let mut count = 0;
    while let Ok(event) = f.events.try_recv() {
        if matches!(event, SyncEvent::Changed { .. }) {
            count += 1;
        }
    }
    count
}

fn update(patch: Value, base: Value, etag: &str) -> WriteOp {
    WriteOp::Update {
        event_id: "e1".into(),
        etag: Some(etag.into()),
        patch,
        base,
        move_to: None,
    }
}

async fn patches(f: &Fake) -> usize {
    f.server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "PATCH")
        .count()
}

#[tokio::test]
async fn create_chooses_an_id_and_stores_what_google_returns() {
    let f = fake_with_calendars().await;
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .and(query_param("sendUpdates", "none"))
        .and(body_partial_json(json!({"summary": "Lunch"})))
        .respond_with(|request: &wiremock::Request| {
            let body: Value = request.body_json().unwrap();
            let id = body["id"].as_str().expect("the engine adds an id");
            assert_eq!(id.len(), 26);
            ok(versioned(id, "\"1\"", "Lunch"))
        })
        .expect(1)
        .mount(&f.server)
        .await;

    let body = json!({"summary": "Lunch", "start": {"dateTime": "2026-10-20T09:00:00Z"}});
    let outcome = f
        .engine
        .write(&request(WriteOp::Create { body }))
        .await
        .unwrap();
    assert_eq!(outcome.calendar_id, "cal");
    assert_eq!(ids(&f.store), [outcome.event_id]);
    assert_eq!(changed(&f), 1);
}

#[tokio::test]
async fn a_repeated_insert_reads_the_event_it_already_made() {
    let f = fake_with_calendars().await;
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(409))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/myid1")))
        .respond_with(ok(versioned("myid1", "\"1\"", "Lunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    let body = json!({"id": "myid1", "summary": "Lunch"});
    let outcome = f
        .engine
        .write(&request(WriteOp::Create { body }))
        .await
        .unwrap();
    assert_eq!(outcome.event_id, "myid1");
    assert_eq!(ids(&f.store), ["myid1"]);
}

#[tokio::test]
async fn update_patches_with_the_etag_and_stores_the_answer() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    let patch = json!({"summary": "Late lunch"});
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/e1")))
        .and(header("if-match", "\"1\""))
        .and(body_json(&patch))
        .respond_with(ok(versioned("e1", "\"2\"", "Late lunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    let outcome = f
        .engine
        .write(&request(update(
            patch,
            json!({"summary": "Lunch"}),
            "\"1\"",
        )))
        .await
        .unwrap();
    assert_eq!(
        outcome,
        WriteOutcome {
            calendar_id: "cal".into(),
            event_id: "e1".into()
        }
    );
    let stored = raw(&f, "cal", "e1").unwrap();
    assert_eq!(stored["summary"], "Late lunch");
    assert_eq!(stored["etag"], "\"2\"");
    assert_eq!(changed(&f), 1);
}

#[tokio::test]
async fn notifying_guests_asks_google_to_send_updates() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .and(query_param("sendUpdates", "all"))
        .respond_with(ok(versioned("e1", "\"2\"", "Late lunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    let mut write = request(update(json!({"summary": "Late lunch"}), json!({}), "\"1\""));
    write.notify_guests = true;
    f.engine.write(&write).await.unwrap();
}

/// Someone else changed the description; this edit changes the title.
#[tokio::test]
async fn a_stale_etag_is_retried_when_other_fields_changed() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    let mut remote = versioned("e1", "\"2\"", "Lunch");
    remote["description"] = "bring cake".into();
    Mock::given(method("PATCH"))
        .and(header("if-match", "\"1\""))
        .respond_with(ResponseTemplate::new(412))
        .expect(1)
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/e1")))
        .respond_with(ok(remote.clone()))
        .expect(1)
        .mount(&f.server)
        .await;
    let mut merged = remote;
    merged["etag"] = "\"3\"".into();
    merged["summary"] = "Late lunch".into();
    Mock::given(method("PATCH"))
        .and(header("if-match", "\"2\""))
        .respond_with(ok(merged))
        .expect(1)
        .mount(&f.server)
        .await;

    f.engine
        .write(&request(update(
            json!({"summary": "Late lunch"}),
            json!({"summary": "Lunch"}),
            "\"1\"",
        )))
        .await
        .unwrap();
    let stored = raw(&f, "cal", "e1").unwrap();
    assert_eq!(stored["summary"], "Late lunch");
    assert_eq!(stored["description"], "bring cake");
    assert_eq!(stored["etag"], "\"3\"");
}

/// Someone else changed the title this edit also changes.
#[tokio::test]
async fn a_stale_etag_is_a_conflict_when_the_same_field_changed() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/e1")))
        .respond_with(ok(versioned("e1", "\"2\"", "Brunch")))
        .mount(&f.server)
        .await;

    let result = f
        .engine
        .write(&request(update(
            json!({"summary": "Late lunch"}),
            json!({"summary": "Lunch"}),
            "\"1\"",
        )))
        .await;
    assert_eq!(result, Err(WriteError::Conflict));
    assert_eq!(patches(&f).await, 1, "the patch is not sent again");
    let stored = raw(&f, "cal", "e1").unwrap();
    assert_eq!(
        stored["summary"], "Brunch",
        "the cache holds Google's version"
    );
    assert_eq!(changed(&f), 1);
}

/// The first attempt reached Google but its answer was lost.
#[tokio::test]
async fn a_stale_etag_is_fine_when_google_already_has_the_change() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ok(versioned("e1", "\"2\"", "Late lunch")))
        .mount(&f.server)
        .await;
    f.engine
        .write(&request(update(
            json!({"summary": "Late lunch"}),
            json!({"summary": "Lunch"}),
            "\"1\"",
        )))
        .await
        .unwrap();
    assert_eq!(patches(&f).await, 1);
    assert_eq!(raw(&f, "cal", "e1").unwrap()["etag"], "\"2\"");
}

#[tokio::test]
async fn updating_an_event_deleted_elsewhere_drops_it() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&f.server)
        .await;
    let result = f
        .engine
        .write(&request(update(
            json!({"summary": "x"}),
            json!({}),
            "\"1\"",
        )))
        .await;
    assert_eq!(result, Err(WriteError::Gone));
    assert!(ids(&f.store).is_empty());
}

#[tokio::test]
async fn a_calendar_change_patches_then_moves() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/e1")))
        .respond_with(ok(versioned("e1", "\"2\"", "Late lunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{EVENTS}/e1/move")))
        .and(query_param("destination", "work"))
        .respond_with(ok(versioned("e1", "\"3\"", "Late lunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    let outcome = f
        .engine
        .write(&request(WriteOp::Update {
            event_id: "e1".into(),
            etag: Some("\"1\"".into()),
            patch: json!({"summary": "Late lunch"}),
            base: json!({"summary": "Lunch"}),
            move_to: Some("work".into()),
        }))
        .await
        .unwrap();
    assert_eq!(outcome.calendar_id, "work");
    assert!(raw(&f, "cal", "e1").is_none());
    assert_eq!(raw(&f, "work", "e1").unwrap()["etag"], "\"3\"");
}

#[tokio::test]
async fn a_calendar_change_alone_sends_no_patch() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("POST"))
        .and(path(format!("{EVENTS}/e1/move")))
        .respond_with(ok(versioned("e1", "\"2\"", "Lunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    f.engine
        .write(&request(WriteOp::Update {
            event_id: "e1".into(),
            etag: Some("\"1\"".into()),
            patch: json!({}),
            base: json!({}),
            move_to: Some("work".into()),
        }))
        .await
        .unwrap();
    assert_eq!(patches(&f).await, 0);
    assert!(raw(&f, "work", "e1").is_some());
}

#[tokio::test]
async fn delete_removes_the_event_even_if_google_already_did() {
    for status in [204, 410, 404] {
        let f = fake_with_calendars().await;
        seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
        Mock::given(method("DELETE"))
            .and(path(format!("{EVENTS}/e1")))
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&f.server)
            .await;
        f.engine
            .write(&request(WriteOp::Delete {
                event_id: "e1".into(),
                instance: None,
            }))
            .await
            .unwrap();
        assert!(ids(&f.store).is_empty(), "after a {status}");
        assert_eq!(changed(&f), 1);
    }
}

#[tokio::test]
async fn deleting_an_occurrence_hides_it_and_keeps_the_series() {
    let f = fake_with_calendars().await;
    let mut series = event("m", 5);
    series["recurrence"] = json!(["RRULE:FREQ=WEEKLY"]);
    seed(&f, "cal", series);
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/m_20261012T090000Z")))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&f.server)
        .await;
    f.engine
        .write(&request(WriteOp::Delete {
            event_id: "m_20261012T090000Z".into(),
            instance: Some(InstanceOf {
                series_id: "m".into(),
                original_start: When::At(Utc.with_ymd_and_hms(2026, 10, 12, 9, 0, 0).unwrap()),
            }),
        }))
        .await
        .unwrap();
    assert_eq!(ids(&f.store), ["m", "m_20261012T090000Z"]);
    let cancelled = raw(&f, "cal", "m_20261012T090000Z").unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(cancelled["recurringEventId"], "m");
}

#[tokio::test]
async fn a_refused_write_reports_googles_message_and_changes_nothing() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(400).set_body_json(
            json!({"error": {"code": 400, "message": "The specified time range is empty."}}),
        ))
        .mount(&f.server)
        .await;
    let result = f
        .engine
        .write(&request(update(json!({"end": {}}), json!({}), "\"1\"")))
        .await;
    assert_eq!(
        result,
        Err(WriteError::Rejected(
            "HTTP 400: The specified time range is empty.".into()
        ))
    );
    assert_eq!(raw(&f, "cal", "e1").unwrap()["etag"], "\"1\"");
    assert_eq!(changed(&f), 0);
}

#[tokio::test]
async fn a_write_without_a_connection_is_offline() {
    // Nothing listens on port 1.
    let (store, _events, engine) = engine_for("http://127.0.0.1:1", None);
    let cal: Item<CalendarListEntry> = Item::from_value(json!({"id": "cal"})).unwrap();
    store
        .lock()
        .unwrap()
        .apply_calendar_list_page("acc", &[cal], None)
        .unwrap();
    let result = engine
        .write(&request(WriteOp::Create {
            body: json!({"summary": "Lunch"}),
        }))
        .await;
    assert_eq!(result, Err(WriteError::Offline));
    assert!(ids(&store).is_empty());
}

// ---- Series ----

const SHORT: &str = "RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU";

/// A weekly series "s1" at this etag, with this rule.
fn series(etag: &str, rule: &str) -> Value {
    let mut value = versioned("s1", etag, "Lunch");
    value["recurrence"] = json!([rule]);
    value
}

fn split_request() -> WriteRequest {
    let mut body = versioned("new1", "", "Brunch");
    body.as_object_mut().unwrap().remove("etag");
    body["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]);
    request(WriteOp::Split {
        series_id: "s1".into(),
        etag: Some("\"1\"".into()),
        shorten: json!({"recurrence": [SHORT]}),
        body,
        recreate: vec![],
    })
}

async fn mount_insert(f: &Fake) {
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .and(body_partial_json(
            json!({"id": "new1", "summary": "Brunch"}),
        ))
        .respond_with(ok(series_named("new1", "\"1\"", "Brunch")))
        .mount(&f.server)
        .await;
}

fn series_named(id: &str, etag: &str, summary: &str) -> Value {
    let mut value = versioned(id, etag, summary);
    value["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]);
    value
}

/// The calendar's event list, as the sync after a series write asks for it.
async fn mount_list(f: &Fake, items: Value, times: u64) {
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ok(json!({"items": items, "nextSyncToken": "t2"})))
        .expect(times)
        .mount(&f.server)
        .await;
}

async fn methods(f: &Fake) -> Vec<String> {
    f.server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.method.to_string())
        .collect()
}

#[tokio::test]
async fn a_split_inserts_then_shortens_then_syncs() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .and(header("if-match", "\"1\""))
        .and(body_json(json!({"recurrence": [SHORT]})))
        .respond_with(ok(series("\"2\"", SHORT)))
        .expect(1)
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    let outcome = f.engine.write(&split_request()).await.unwrap();
    assert_eq!(
        outcome,
        WriteOutcome {
            calendar_id: "cal".into(),
            event_id: "new1".into()
        }
    );
    assert_eq!(methods(&f).await, ["POST", "PATCH", "GET"]);
    assert_eq!(raw(&f, "cal", "s1").unwrap()["recurrence"], json!([SHORT]));
    assert_eq!(raw(&f, "cal", "new1").unwrap()["summary"], "Brunch");
}

/// The first attempt inserted the series and then lost the connection.
#[tokio::test]
async fn a_repeated_split_goes_on_from_the_series_it_already_made() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(409))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/new1")))
        .respond_with(ok(series_named("new1", "\"1\"", "Brunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .expect(1)
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    let outcome = f.engine.write(&split_request()).await.unwrap();
    assert_eq!(outcome.event_id, "new1");
    assert!(raw(&f, "cal", "new1").is_some());
}

/// The series changed in Google after the edit started: the new series was
/// built from an old version, so it is taken back.
#[tokio::test]
async fn a_split_of_a_series_changed_elsewhere_is_undone() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", "RRULE:FREQ=WEEKLY;BYDAY=WE")))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/new1")))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&f.server)
        .await;

    let result = f.engine.write(&split_request()).await;
    assert_eq!(result, Err(WriteError::Conflict));
    assert!(
        raw(&f, "cal", "new1").is_none(),
        "the new series is not kept"
    );
    assert_eq!(
        raw(&f, "cal", "s1").unwrap()["etag"],
        "\"2\"",
        "the cache holds Google's version"
    );
}

/// The shortening landed on an earlier attempt whose answer was lost.
#[tokio::test]
async fn a_split_whose_shortening_already_landed_is_done() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    f.engine.write(&split_request()).await.unwrap();
    assert!(!methods(&f).await.contains(&"DELETE".to_owned()));
    assert!(raw(&f, "cal", "new1").is_some());
}

#[tokio::test]
async fn a_split_that_cannot_be_undone_is_unfinished() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;

    let result = f.engine.write(&split_request()).await;
    assert!(
        matches!(result, Err(WriteError::Unfinished(_))),
        "{result:?}"
    );
}

/// A failed shortening whose undo works reports the failure itself.
#[tokio::test]
async fn a_split_that_fails_and_is_undone_reports_why() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&f.server)
        .await;

    let result = f.engine.write(&split_request()).await;
    assert!(matches!(result, Err(WriteError::Rejected(_))), "{result:?}");
    assert!(raw(&f, "cal", "new1").is_none());
}

/// Google resets occurrences changed on their own when a series changes;
/// the sync that follows the write brings that into the cache.
#[tokio::test]
async fn a_series_update_is_followed_by_a_sync_of_the_calendar() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", "RRULE:FREQ=WEEKLY;BYDAY=WE")))
        .mount(&f.server)
        .await;
    mount_list(&f, json!([versioned("other", "\"1\"", "From the sync")]), 1).await;

    let op = WriteOp::Update {
        event_id: "s1".into(),
        etag: Some("\"1\"".into()),
        patch: json!({"recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=WE"]}),
        base: json!({"recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]}),
        move_to: None,
    };
    f.engine.write(&request(op)).await.unwrap();
    assert_eq!(methods(&f).await, ["PATCH", "GET"]);
    assert!(
        raw(&f, "cal", "other").is_some(),
        "the sync's page is stored"
    );
}

#[tokio::test]
async fn a_single_event_update_is_not_followed_by_a_sync() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .respond_with(ok(versioned("e1", "\"2\"", "Late lunch")))
        .mount(&f.server)
        .await;
    f.engine
        .write(&request(update(
            json!({"summary": "Late lunch"}),
            json!({"summary": "Lunch"}),
            "\"1\"",
        )))
        .await
        .unwrap();
    assert_eq!(methods(&f).await, ["PATCH"]);
}

#[tokio::test]
async fn a_failed_sync_after_a_series_write_does_not_fail_the_write() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ResponseTemplate::new(204))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;
    let op = WriteOp::Delete {
        event_id: "s1".into(),
        instance: None,
    };
    f.engine.write(&request(op)).await.unwrap();
    assert!(raw(&f, "cal", "s1").is_none());
}

// ---- A split that makes changed occurrences again (A8) ----

const MOVED: &str = "new1_20261109T120000Z";
const DELETED: &str = "new1_20261116T120000Z";

fn split_with_recreations() -> WriteRequest {
    let mut request = split_request();
    if let WriteOp::Split { recreate, .. } = &mut request.op {
        *recreate = vec![
            Recreate::Patch {
                id: MOVED.into(),
                patch: json!({"summary": "Brunch", "start": {"dateTime": "2026-11-09T13:00:00Z"}}),
            },
            Recreate::Delete { id: DELETED.into() },
        ];
    }
    request
}

async fn mount_shortening(f: &Fake) {
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .mount(&f.server)
        .await;
}

async fn mount_moved(f: &Fake) {
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/{MOVED}")))
        .and(body_partial_json(json!({"summary": "Brunch"})))
        .respond_with(ok(versioned(MOVED, "\"1\"", "Brunch")))
        .mount(&f.server)
        .await;
}

#[tokio::test]
async fn a_split_makes_the_changed_occurrences_again_in_order() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    mount_shortening(&f).await;
    mount_moved(&f).await;
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/{DELETED}")))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    f.engine.write(&split_with_recreations()).await.unwrap();
    assert_eq!(
        methods(&f).await,
        ["POST", "PATCH", "PATCH", "DELETE", "GET"],
        "insert, shorten, then each occurrence, then the sync"
    );
    let requests = f.server.received_requests().await.unwrap();
    let patch = &requests[2];
    assert!(
        patch.headers.get("if-match").is_none(),
        "a re-created occurrence is not guarded by an etag"
    );
}

#[tokio::test]
async fn an_occurrence_already_deleted_counts_as_made_again() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    mount_shortening(&f).await;
    mount_moved(&f).await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(410))
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;
    f.engine.write(&split_with_recreations()).await.unwrap();
}

/// Both series are right, and one occurrence is not made again yet. Sending
/// the request again finds the new series (409), finds the old one already
/// shortened (412) and makes the occurrences again.
#[tokio::test]
async fn a_re_creation_that_fails_is_unfinished_and_sending_again_finishes_it() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    // The first attempt inserts; the second finds it.
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .respond_with(ok(series_named("new1", "\"1\"", "Brunch")))
        .up_to_n_times(1)
        .mount(&f.server)
        .await;
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(409))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/new1")))
        .respond_with(ok(series_named("new1", "\"1\"", "Brunch")))
        .mount(&f.server)
        .await;
    // The shortening lands once; after that Google's etag no longer matches.
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .up_to_n_times(1)
        .mount(&f.server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .mount(&f.server)
        .await;
    // The first re-creation fails, then works.
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/{MOVED}")))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&f.server)
        .await;
    mount_moved(&f).await;
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/{DELETED}")))
        .respond_with(ResponseTemplate::new(204))
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    let first = f.engine.write(&split_with_recreations()).await;
    assert!(matches!(first, Err(WriteError::Unfinished(_))), "{first:?}");
    assert!(
        !methods(&f).await.contains(&"DELETE".to_owned()),
        "the failure stops the rest"
    );

    let again = f.engine.write(&split_with_recreations()).await.unwrap();
    assert_eq!(again.event_id, "new1");
    assert!(methods(&f).await.contains(&"DELETE".to_owned()));
}
