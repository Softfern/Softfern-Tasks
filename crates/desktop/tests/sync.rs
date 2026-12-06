//! End-to-end synchronization between two local databases through a real
//! API server backed by PostgreSQL.
//!
//! Runs when `DATABASE_URL` points at a disposable PostgreSQL database and is
//! skipped otherwise (unless `REQUIRE_DATABASE_TESTS` is set).

use std::net::SocketAddr;
use std::path::PathBuf;

use softfern_tasks::sync::{self, ApiClient, SyncError};
use softfern_tasks_api::config::Config;
use softfern_tasks_api::state::AppState;
use softfern_tasks_database::{Database, ProjectDraft, TagDraft, TaskDraft};
use softfern_tasks_shared::{Priority, TaskStatus};

/// Starts the API on a random local port and returns its base URL.
async fn start_server() -> Option<String> {
    let Some(url) = std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
    else {
        assert!(
            std::env::var("REQUIRE_DATABASE_TESTS").is_err(),
            "REQUIRE_DATABASE_TESTS is set but DATABASE_URL is missing"
        );
        eprintln!("skipping: set DATABASE_URL to run sync integration tests");
        return None;
    };
    let config = Config::from_lookup(|name| match name {
        "DATABASE_URL" => Some(url.clone()),
        "JWT_SECRET" => Some("desktop-sync-test-secret-0123456789abcdef".into()),
        "AUTH_RATE_LIMIT_PER_MINUTE" => Some("1000".into()),
        "DATABASE_MAX_CONNECTIONS" => Some("5".into()),
        _ => None,
    })
    .expect("valid test configuration");
    let pool = softfern_tasks_api::connect(&config)
        .await
        .expect("database is reachable");
    softfern_tasks_api::MIGRATOR
        .run(&pool)
        .await
        .expect("migrations apply");
    let app = softfern_tasks_api::app(AppState::new(pool, config).expect("state builds"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Some(format!("http://{address}"))
}

struct Device {
    _directory: tempfile::TempDir,
    path: PathBuf,
    client: ApiClient,
}

impl Device {
    fn new(server: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tasks.db");
        Database::open(&path).unwrap();
        Self {
            _directory: directory,
            path,
            client: ApiClient::new(server).unwrap(),
        }
    }

    fn db(&self) -> Database {
        Database::open(&self.path).unwrap()
    }

    async fn sync(&mut self) -> sync::SyncReport {
        sync::synchronize_file(&self.path, &mut self.client)
            .await
            .expect("sync succeeds")
    }
}

fn email() -> String {
    format!("sync-{}@example.com", uuid::Uuid::new_v4().simple())
}

const PASSWORD: &str = "correct horse battery";

#[tokio::test]
async fn two_devices_converge() {
    let Some(server) = start_server().await else {
        return;
    };
    let email = email();

    // Device A works offline first, then signs up and syncs.
    let mut a = Device::new(&server);
    let (task_id, tag_id) = {
        let mut db = a.db();
        let project = db.create_project(&ProjectDraft::named("Garden")).unwrap();
        let tag = db.create_tag(&TagDraft::named("outside")).unwrap();
        let mut draft = TaskDraft::titled("Plant tomatoes");
        draft.priority = Priority::High;
        draft.project_id = Some(project.id);
        draft.tag_ids = vec![tag.id];
        draft.due_date = chrono::NaiveDate::from_ymd_opt(2026, 5, 1);
        let task = db.create_task(&draft).unwrap();
        db.add_subtask(task.id, "Buy seedlings").unwrap();
        db.add_subtask(task.id, "Dig beds").unwrap();
        (task.id, tag.id)
    };
    a.client.register(&email, PASSWORD, "Ada").await.unwrap();
    let report = a.sync().await;
    assert_eq!(report.pushed, 3, "{report:?}");
    assert!(report.failed.is_empty());
    assert!(a.db().pending_changes().unwrap().is_empty());

    // Device B signs in and receives everything.
    let mut b = Device::new(&server);
    b.client.login(&email, PASSWORD).await.unwrap();
    let report = b.sync().await;
    assert_eq!(report.pulled, 3, "{report:?}");
    let task = b.db().get_task(task_id).unwrap();
    assert_eq!(task.title, "Plant tomatoes");
    assert_eq!(task.priority, Priority::High);
    assert_eq!(task.tags.len(), 1);
    assert_eq!(task.tags[0].id, tag_id);
    assert_eq!(task.subtasks.len(), 2);
    assert_eq!(b.db().list_projects().unwrap()[0].name, "Garden");

    // B edits the task and completes a subtask; A receives the change.
    {
        let mut db = b.db();
        let mut draft = TaskDraft::from_task(&task);
        draft.title = "Plant tomatoes and basil".into();
        draft.status = TaskStatus::InProgress;
        db.update_task(task_id, &draft).unwrap();
        db.set_subtask_completed(task.subtasks[0].id, true).unwrap();
    }
    b.sync().await;
    a.sync().await;
    let task = a.db().get_task(task_id).unwrap();
    assert_eq!(task.title, "Plant tomatoes and basil");
    assert_eq!(task.status, TaskStatus::InProgress);
    assert_eq!(task.subtask_progress(), (1, 2));

    // A deletes a subtask and the tag; B follows.
    {
        let mut db = a.db();
        db.delete_subtask(task.subtasks[1].id).unwrap();
        db.delete_tag(tag_id).unwrap();
    }
    let report = a.sync().await;
    assert!(report.failed.is_empty(), "{report:?}");
    b.sync().await;
    let task = b.db().get_task(task_id).unwrap();
    assert_eq!(task.subtasks.len(), 1);
    assert!(task.tags.is_empty());
    assert!(b.db().list_tags().unwrap().is_empty());

    // B deletes the task; A removes it on the next sync.
    b.db().delete_task(task_id).unwrap();
    b.sync().await;
    let report = a.sync().await;
    assert!(report.removed >= 1, "{report:?}");
    assert!(a.db().get_task(task_id).is_err());
}

#[tokio::test]
async fn expired_access_tokens_are_renewed_and_revoked_sessions_sign_out() {
    let Some(server) = start_server().await else {
        return;
    };
    let mut device = Device::new(&server);
    let session = device
        .client
        .register(&email(), PASSWORD, "")
        .await
        .unwrap();

    // Pretend the access token expired: the client refreshes it first.
    let mut expired = session.clone();
    expired.access_expires_at = chrono::Utc::now() - chrono::Duration::minutes(1);
    device.client = ApiClient::with_session(expired).unwrap();
    device
        .db()
        .create_task(&TaskDraft::titled("Renewed"))
        .unwrap();
    let report = device.sync().await;
    assert_eq!(report.pushed, 1);
    let renewed = device.client.session().unwrap().clone();
    assert_ne!(renewed.refresh_token, session.refresh_token);

    // The old refresh token was used once; using it again revokes the session.
    let mut stale = ApiClient::with_session(session).unwrap();
    let mut stale_session = stale.session().unwrap().clone();
    stale_session.access_expires_at = chrono::Utc::now() - chrono::Duration::minutes(1);
    stale = ApiClient::with_session(stale_session).unwrap();
    let error = sync::synchronize_file(&device.path, &mut stale)
        .await
        .unwrap_err();
    assert!(matches!(error, SyncError::SignedOut), "{error:?}");

    // Reuse detection revoked the renewed session as well.
    let error = sync::synchronize_file(&device.path, &mut device.client)
        .await
        .unwrap_err();
    assert!(matches!(error, SyncError::SignedOut), "{error:?}");
    assert!(device.client.session().is_none());
}

#[tokio::test]
async fn wrong_passwords_are_rejected() {
    let Some(server) = start_server().await else {
        return;
    };
    let email = email();
    let mut client = ApiClient::new(&server).unwrap();
    client.register(&email, PASSWORD, "").await.unwrap();
    let mut other = ApiClient::new(&format!("{server}/api/v1/")).unwrap();
    let error = other.login(&email, "not the password").await.unwrap_err();
    assert!(
        matches!(error, SyncError::Api { status: 401, .. }),
        "{error:?}"
    );
}
