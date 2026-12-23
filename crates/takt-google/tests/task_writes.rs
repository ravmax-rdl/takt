use std::time::Duration;

use serde_json::json;
use takt_google::*;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn client_at(server: &MockServer) -> GoogleClient {
    let endpoints = Endpoints::rooted_at(&server.uri());
    let http = reqwest::Client::new();
    let oauth = OAuthClient {
        client_id: "cid".into(),
        client_secret: "secret".into(),
    };
    let auth = Auth::new(http.clone(), endpoints.token.clone(), oauth, "rt")
        .with_access_token("t1", Duration::from_secs(3600));
    GoogleClient::new(http, endpoints, auth).with_retry(RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(4),
    })
}

fn task(id: &str) -> serde_json::Value {
    json!({
        "id": id, "title": "Pay rent", "notes": "Flat 4", "status": "needsAction",
        "due": "2026-12-24T00:00:00.000Z", "position": "00000000000000000001",
        "unknownField": {"kept": true}
    })
}

#[tokio::test]
async fn insert_posts_the_body_and_places_the_task() {
    let server = MockServer::start().await;
    let body = json!({"title": "Pay rent", "due": "2026-12-24T00:00:00.000Z"});
    Mock::given(method("POST"))
        .and(path("/tasks/v1/lists/L1/tasks"))
        .and(query_param("parent", "p1"))
        .and(query_param("previous", "s1"))
        .and(body_json(&body))
        .respond_with(ResponseTemplate::new(200).set_body_json(task("t1")))
        .expect(1)
        .mount(&server)
        .await;
    let created = client_at(&server)
        .insert_task("L1", &body, Some("p1"), Some("s1"))
        .await
        .unwrap();
    assert_eq!(created.fields.id, "t1");
    assert_eq!(created.fields.notes.as_deref(), Some("Flat 4"));
    assert_eq!(created.raw["unknownField"], json!({"kept": true}));
}

#[tokio::test]
async fn insert_without_a_place_sends_no_query() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/tasks/v1/lists/L1/tasks"))
        .respond_with(move |request: &Request| {
            assert_eq!(request.url.query(), None);
            ResponseTemplate::new(200).set_body_json(task("t1"))
        })
        .expect(1)
        .mount(&server)
        .await;
    client_at(&server)
        .insert_task("L1", &json!({"title": "x"}), None, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn patch_sends_only_the_changed_fields() {
    let server = MockServer::start().await;
    let patch = json!({"status": "completed"});
    Mock::given(method("PATCH"))
        .and(path("/tasks/v1/lists/L1/tasks/t1"))
        .and(body_json(&patch))
        .respond_with(ResponseTemplate::new(200).set_body_json(task("t1")))
        .expect(1)
        .mount(&server)
        .await;
    let updated = client_at(&server)
        .patch_task("L1", "t1", &patch)
        .await
        .unwrap();
    assert_eq!(updated.fields.id, "t1");
}

#[tokio::test]
async fn delete_succeeds_and_a_missing_task_is_gone() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/tasks/v1/lists/L1/tasks/t1"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/tasks/v1/lists/L1/tasks/t2"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    let client = client_at(&server);
    client.delete_task("L1", "t1").await.unwrap();
    assert!(matches!(
        client.delete_task("L1", "t2").await,
        Err(GoogleError::NotFound)
    ));
}

#[tokio::test]
async fn move_posts_to_the_move_endpoint_with_the_new_place() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/tasks/v1/lists/L1/tasks/t1/move"))
        .and(query_param("parent", "p1"))
        .and(query_param("previous", "s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(task("t1")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/tasks/v1/lists/L1/tasks/t2/move"))
        .respond_with(move |request: &Request| {
            // Moving to the top of the list names neither.
            assert_eq!(request.url.query(), None);
            ResponseTemplate::new(200).set_body_json(task("t2"))
        })
        .expect(1)
        .mount(&server)
        .await;
    let client = client_at(&server);
    client
        .move_task("L1", "t1", Some("p1"), Some("s1"))
        .await
        .unwrap();
    client.move_task("L1", "t2", None, None).await.unwrap();
}

#[tokio::test]
async fn a_5xx_on_a_patch_is_tried_again() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200).set_body_json(task("t1")))
        .mount(&server)
        .await;
    client_at(&server)
        .patch_task("L1", "t1", &json!({"title": "x"}))
        .await
        .unwrap();
}
