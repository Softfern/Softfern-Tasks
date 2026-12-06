//! CRUD, search, authorization, and error handling for projects, tasks,
//! tags, and subtasks.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{TestApp, app, error_code, has_field_error};
use serde_json::{Value, json};

async fn create(app: &TestApp, token: &str, path: &str, body: Value) -> Value {
    let response = app.post(path, Some(token), body).await;
    assert_eq!(
        response.status,
        StatusCode::CREATED,
        "{path}: {}",
        response.body
    );
    response.body
}

fn ids(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["title"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn project_lifecycle_and_progress() {
    let Some(app) = app().await else { return };
    let token = app.token().await;

    let project = create(
        &app,
        &token,
        "/api/v1/projects",
        json!({"name": "Launch", "description": "Q3"}),
    )
    .await;
    assert_eq!(project["color"], "#2F7044");
    assert_eq!(project["task_count"], 0);
    let id = project["id"].as_str().unwrap();

    let invalid = app
        .post(
            "/api/v1/projects",
            Some(&token),
            json!({"name": "", "color": "green"}),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(has_field_error(&invalid, "name") && has_field_error(&invalid, "color"));

    let task = create(
        &app,
        &token,
        "/api/v1/tasks",
        json!({"title": "Write copy", "project_id": id}),
    )
    .await;
    create(
        &app,
        &token,
        "/api/v1/tasks",
        json!({"title": "Ship", "project_id": id, "status": "completed"}),
    )
    .await;

    let updated = app
        .patch(
            &format!("/api/v1/projects/{id}"),
            &token,
            json!({"color": "#2563EB"}),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK);
    assert_eq!(updated.body["name"], "Launch");
    assert_eq!(updated.body["color"], "#2563EB");
    assert_eq!(
        (
            updated.body["task_count"].as_i64(),
            updated.body["completed_task_count"].as_i64()
        ),
        (Some(2), Some(1))
    );

    let list = app.get("/api/v1/projects", &token).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);

    assert_eq!(
        app.delete(&format!("/api/v1/projects/{id}"), &token)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get(&format!("/api/v1/projects/{id}"), &token)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let orphan = app
        .get(
            &format!("/api/v1/tasks/{}", task["id"].as_str().unwrap()),
            &token,
        )
        .await;
    assert_eq!(
        orphan.body["project_id"],
        Value::Null,
        "tasks move to the Inbox"
    );
}

#[tokio::test]
async fn task_lifecycle_with_tags_and_subtasks() {
    let Some(app) = app().await else { return };
    let token = app.token().await;
    let tag = create(
        &app,
        &token,
        "/api/v1/tags",
        json!({"name": "Work", "color": "#7C3AED"}),
    )
    .await;
    let tag_id = tag["id"].as_str().unwrap();

    let client_id = uuid::Uuid::new_v4();
    let task = create(
        &app,
        &token,
        "/api/v1/tasks",
        json!({
            "id": client_id, "title": "  Prepare slides ", "description": "For Monday",
            "due_date": "2026-06-01", "due_time": "09:30:00", "priority": "high", "tag_ids": [tag_id]
        }),
    )
    .await;
    assert_eq!(
        task["id"],
        client_id.to_string(),
        "client-generated ids are honoured"
    );
    assert_eq!(task["title"], "Prepare slides");
    assert_eq!(task["tags"][0]["name"], "Work");
    assert_eq!(task["status"], "todo");
    let path = format!("/api/v1/tasks/{client_id}");

    let again = app
        .post(
            "/api/v1/tasks",
            Some(&token),
            json!({"id": client_id, "title": "Dup"}),
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);

    // Clearing the due date also clears the time; tags are replaced.
    let edited = app
        .patch(
            &path,
            &token,
            json!({"due_date": null, "status": "in_progress", "tag_ids": []}),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["due_date"], Value::Null);
    assert_eq!(edited.body["due_time"], Value::Null);
    assert_eq!(edited.body["status"], "in_progress");
    assert_eq!(edited.body["tags"], json!([]));
    assert_eq!(
        edited.body["description"], "For Monday",
        "omitted fields are kept"
    );

    let bad_time = app
        .patch(&path, &token, json!({"due_time": "10:00:00"}))
        .await;
    assert_eq!(bad_time.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(has_field_error(&bad_time, "due_time"));

    let assign = app
        .send(
            Method::PUT,
            &format!("{path}/tags/{tag_id}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(assign.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get(&path, &token).await.body["tags"][0]["id"], tag_id);
    assert_eq!(
        app.delete(&format!("{path}/tags/{tag_id}"), &token)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.delete(&format!("{path}/tags/{tag_id}"), &token)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let first = create(
        &app,
        &token,
        &format!("{path}/subtasks"),
        json!({"title": "Outline"}),
    )
    .await;
    let second = create(
        &app,
        &token,
        &format!("{path}/subtasks"),
        json!({"title": "Charts"}),
    )
    .await;
    assert_eq!(
        (first["position"].as_i64(), second["position"].as_i64()),
        (Some(0), Some(1))
    );
    let done = app
        .post(
            &format!(
                "/api/v1/subtasks/{}/complete",
                first["id"].as_str().unwrap()
            ),
            Some(&token),
            json!({}),
        )
        .await;
    assert_eq!(done.body["completed"], true);
    let renamed = app
        .patch(
            &format!("/api/v1/subtasks/{}", second["id"].as_str().unwrap()),
            &token,
            json!({"title": "Graphs"}),
        )
        .await;
    assert_eq!(renamed.body["title"], "Graphs");
    let list = app.get(&format!("{path}/subtasks"), &token).await;
    assert_eq!(list.body.as_array().unwrap().len(), 2);
    assert_eq!(
        app.delete(
            &format!("/api/v1/subtasks/{}", second["id"].as_str().unwrap()),
            &token
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );

    let completed = app
        .post(&format!("{path}/complete"), Some(&token), json!({}))
        .await;
    assert_eq!(completed.body["status"], "completed");
    let completed_at = completed.body["completed_at"].clone();
    assert!(completed_at.is_string());
    let twice = app
        .post(&format!("{path}/complete"), Some(&token), json!({}))
        .await;
    assert_eq!(
        twice.body["completed_at"], completed_at,
        "completion time is stable"
    );
    let restored = app
        .post(&format!("{path}/restore"), Some(&token), json!({}))
        .await;
    assert_eq!(restored.body["status"], "todo");
    assert_eq!(restored.body["completed_at"], Value::Null);
    assert_eq!(restored.body["subtasks"].as_array().unwrap().len(), 1);

    assert_eq!(
        app.delete(&path, &token).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(app.get(&path, &token).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn search_filters_sorting_and_pagination() {
    let Some(app) = app().await else { return };
    let token = app.token().await;
    let project = create(&app, &token, "/api/v1/projects", json!({"name": "Home"})).await;
    let errand = create(&app, &token, "/api/v1/tags", json!({"name": "errand"})).await;
    let urgent = create(&app, &token, "/api/v1/tags", json!({"name": "urgent"})).await;
    let (errand, urgent) = (
        errand["id"].as_str().unwrap(),
        urgent["id"].as_str().unwrap(),
    );

    for body in [
        json!({"title": "Pay rent", "due_date": "2026-03-08", "priority": "urgent"}),
        json!({"title": "Buy groceries", "description": "milk, 100% juice", "due_date": "2026-03-10",
               "project_id": project["id"], "tag_ids": [errand, urgent]}),
        json!({"title": "Dentist", "due_date": "2026-03-14", "priority": "low", "tag_ids": [errand]}),
        json!({"title": "Learn piano", "priority": "high"}),
        json!({"title": "Old chore", "due_date": "2026-03-01", "status": "completed"}),
    ] {
        create(&app, &token, "/api/v1/tasks", body).await;
    }
    let query = |q: &str| {
        let app = &app;
        let token = token.clone();
        let q = q.to_owned();
        async move {
            let response = app
                .get(&format!("/api/v1/tasks?today=2026-03-10&{q}"), &token)
                .await;
            assert_eq!(response.status, StatusCode::OK, "{q}: {}", response.body);
            response.body
        }
    };

    assert_eq!(ids(&query("due=overdue").await), ["Pay rent"]);
    assert_eq!(ids(&query("due=today").await), ["Buy groceries"]);
    assert_eq!(ids(&query("due=upcoming").await), ["Dentist"]);
    assert_eq!(ids(&query("due=none").await), ["Learn piano"]);
    assert_eq!(
        ids(&query("due_after=2026-03-09&due_before=2026-03-14&sort=due_date").await),
        ["Buy groceries", "Dentist"]
    );
    assert_eq!(ids(&query("search=100%25").await), ["Buy groceries"]);
    assert_eq!(ids(&query("search=RENT").await), ["Pay rent"]);
    assert_eq!(
        ids(&query(&format!("tags={errand},{urgent}")).await),
        ["Buy groceries"]
    );
    assert_eq!(
        ids(&query(&format!("tags={errand}&sort=title")).await),
        ["Buy groceries", "Dentist"]
    );
    assert_eq!(
        ids(&query(&format!("project_id={}", project["id"].as_str().unwrap())).await),
        ["Buy groceries"]
    );
    assert_eq!(query("project_id=none").await["total"], 4);
    assert_eq!(ids(&query("status=completed").await), ["Old chore"]);
    assert_eq!(ids(&query("priority=high").await), ["Learn piano"]);
    assert_eq!(
        ids(&query("status=open&sort=priority").await),
        ["Pay rent", "Learn piano", "Buy groceries", "Dentist"]
    );
    assert_eq!(
        ids(&query("status=open&sort=due_date&order=asc").await),
        ["Pay rent", "Buy groceries", "Dentist", "Learn piano"]
    );

    let page = query("sort=title&order=asc&per_page=2&page=2").await;
    assert_eq!(ids(&page), ["Learn piano", "Old chore"]);
    assert_eq!(
        (
            page["total"].as_i64(),
            page["total_pages"].as_i64(),
            page["page"].as_i64()
        ),
        (Some(5), Some(3), Some(2))
    );

    let invalid = app
        .get("/api/v1/tasks?status=done&per_page=1000", &token)
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(has_field_error(&invalid, "status") && has_field_error(&invalid, "per_page"));
}

#[tokio::test]
async fn users_cannot_access_each_others_data() {
    let Some(app) = app().await else { return };
    let alice = app.token().await;
    let bob = app.token().await;

    let project = create(&app, &alice, "/api/v1/projects", json!({"name": "Secret"})).await;
    let tag = create(&app, &alice, "/api/v1/tags", json!({"name": "private"})).await;
    let task = create(
        &app,
        &alice,
        "/api/v1/tasks",
        json!({"title": "Alice's task"}),
    )
    .await;
    let subtask = create(
        &app,
        &alice,
        &format!("/api/v1/tasks/{}/subtasks", task["id"].as_str().unwrap()),
        json!({"title": "Step"}),
    )
    .await;
    let (project_id, tag_id, task_id, subtask_id) = (
        project["id"].as_str().unwrap(),
        tag["id"].as_str().unwrap(),
        task["id"].as_str().unwrap(),
        subtask["id"].as_str().unwrap(),
    );

    assert!(
        app.get("/api/v1/projects", &bob)
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        app.get("/api/v1/tags", &bob)
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(app.get("/api/v1/tasks", &bob).await.body["total"], 0);

    for (method, path) in [
        (Method::GET, format!("/api/v1/projects/{project_id}")),
        (Method::DELETE, format!("/api/v1/projects/{project_id}")),
        (Method::GET, format!("/api/v1/tasks/{task_id}")),
        (Method::DELETE, format!("/api/v1/tasks/{task_id}")),
        (Method::POST, format!("/api/v1/tasks/{task_id}/complete")),
        (Method::GET, format!("/api/v1/tasks/{task_id}/subtasks")),
        (Method::DELETE, format!("/api/v1/subtasks/{subtask_id}")),
        (Method::DELETE, format!("/api/v1/tags/{tag_id}")),
    ] {
        let response = app.send(method.clone(), &path, Some(&bob), None).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let patch = app
        .patch(
            &format!("/api/v1/tasks/{task_id}"),
            &bob,
            json!({"title": "Hijacked"}),
        )
        .await;
    assert_eq!(patch.status, StatusCode::NOT_FOUND);
    let patch_tag = app
        .patch(
            &format!("/api/v1/tags/{tag_id}"),
            &bob,
            json!({"name": "mine"}),
        )
        .await;
    assert_eq!(patch_tag.status, StatusCode::NOT_FOUND);

    // Bob cannot reference Alice's project or tag from his own task.
    let foreign = app
        .post(
            "/api/v1/tasks",
            Some(&bob),
            json!({"title": "Sneaky", "project_id": project_id, "tag_ids": [tag_id]}),
        )
        .await;
    assert_eq!(foreign.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bob_task = create(&app, &bob, "/api/v1/tasks", json!({"title": "Bob's task"})).await;
    let assign = app
        .send(
            Method::PUT,
            &format!(
                "/api/v1/tasks/{}/tags/{tag_id}",
                bob_task["id"].as_str().unwrap()
            ),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(assign.status, StatusCode::NOT_FOUND);

    // Alice's data is untouched.
    assert_eq!(
        app.get(&format!("/api/v1/tasks/{task_id}"), &alice)
            .await
            .body["title"],
        "Alice's task"
    );
}

#[tokio::test]
async fn tag_names_are_unique_per_user() {
    let Some(app) = app().await else { return };
    let alice = app.token().await;
    let bob = app.token().await;
    create(&app, &alice, "/api/v1/tags", json!({"name": "Home"})).await;
    let duplicate = app
        .post("/api/v1/tags", Some(&alice), json!({"name": "home"}))
        .await;
    assert_eq!(duplicate.status, StatusCode::CONFLICT);
    assert_eq!(error_code(&duplicate), "conflict");
    // Another user may use the same name.
    create(&app, &bob, "/api/v1/tags", json!({"name": "home"})).await;
}

#[tokio::test]
async fn malformed_requests_get_structured_errors() {
    let Some(app) = app().await else { return };
    let token = app.token().await;

    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/tasks")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let malformed = app.raw(request).await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
    assert_eq!(error_code(&malformed), "bad_request");

    let wrong_type = app
        .post(
            "/api/v1/tasks",
            Some(&token),
            json!({"title": "x", "priority": "critical"}),
        )
        .await;
    assert!(wrong_type.status.is_client_error());
    assert!(wrong_type.body["error"]["message"].is_string());

    let bad_id = app.get("/api/v1/tasks/not-a-uuid", &token).await;
    assert_eq!(bad_id.status, StatusCode::BAD_REQUEST);

    let missing = app.get("/api/v1/nothing-here", &token).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(error_code(&missing), "not_found");

    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/tasks")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(vec![
            b' ';
            softfern_tasks_api::MAX_BODY_BYTES + 1
        ]))
        .unwrap();
    assert_eq!(app.raw(request).await.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn health_and_documentation_are_served() {
    let Some(app) = app().await else { return };
    let live = app.send(Method::GET, "/health", None, None).await;
    assert_eq!(live.body["status"], "ok");
    let ready = app.send(Method::GET, "/health/ready", None, None).await;
    assert_eq!(ready.status, StatusCode::OK);

    let spec = app
        .send(Method::GET, "/api-docs/openapi.json", None, None)
        .await;
    assert_eq!(spec.status, StatusCode::OK);
    let paths = spec.body["paths"].as_object().unwrap();
    for path in [
        "/api/v1/auth/login",
        "/api/v1/tasks",
        "/api/v1/tasks/{id}/subtasks",
        "/api/v1/tags/{id}",
    ] {
        assert!(paths.contains_key(path), "{path} is documented");
    }
    assert!(spec.body["components"]["securitySchemes"]["bearer_auth"].is_object());

    let docs = app.send(Method::GET, "/docs/", None, None).await;
    assert_eq!(docs.status, StatusCode::OK);

    let id = app.send(Method::GET, "/health", None, None).await;
    assert!(id.headers.contains_key("x-request-id"));
}
