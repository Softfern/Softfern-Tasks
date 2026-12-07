//! Test harness: builds the real router against a PostgreSQL database.

#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use softfern_tasks_api::config::Config;
use softfern_tasks_api::state::AppState;
use tokio::sync::OnceCell;
use tower::ServiceExt;
use uuid::Uuid;

static MIGRATED: OnceCell<()> = OnceCell::const_new();

pub struct TestApp {
    router: Router,
    pub pool: sqlx::PgPool,
}

pub struct Response {
    pub status: StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Value,
}

/// Returns `None` (and the test passes vacuously) when no database is
/// configured, unless `REQUIRE_DATABASE_TESTS` is set.
pub async fn app() -> Option<TestApp> {
    app_with(|_| {}).await
}

pub async fn app_with(customize: impl FnOnce(&mut Config)) -> Option<TestApp> {
    let Some(url) = std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
    else {
        assert!(
            std::env::var("REQUIRE_DATABASE_TESTS").is_err(),
            "REQUIRE_DATABASE_TESTS is set but DATABASE_URL is missing"
        );
        eprintln!("skipping: set DATABASE_URL to run API integration tests");
        return None;
    };
    let mut config = Config::from_lookup(|name| match name {
        "DATABASE_URL" => Some(url.clone()),
        "JWT_SECRET" => Some("integration-test-secret-0123456789abcdef".into()),
        "AUTH_RATE_LIMIT_PER_MINUTE" => Some("1000".into()),
        "DATABASE_MAX_CONNECTIONS" => Some("5".into()),
        _ => None,
    })
    .expect("test configuration is valid");
    customize(&mut config);
    let pool = softfern_tasks_api::connect(&config)
        .await
        .expect("database is reachable");
    MIGRATED
        .get_or_init(|| async {
            softfern_tasks_api::MIGRATOR
                .run(&pool)
                .await
                .expect("migrations apply");
        })
        .await;
    let router =
        softfern_tasks_api::app(AppState::new(pool.clone(), config).expect("state builds"));
    Some(TestApp { router, pool })
}

impl TestApp {
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Response {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
            None => request.body(Body::empty()).unwrap(),
        };
        self.raw(request).await
    }

    pub async fn raw(&self, request: Request<Body>) -> Response {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("router responds");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        Response {
            status,
            headers,
            body,
        }
    }

    pub async fn get(&self, path: &str, token: &str) -> Response {
        self.send(Method::GET, path, Some(token), None).await
    }

    pub async fn post(&self, path: &str, token: Option<&str>, body: Value) -> Response {
        self.send(Method::POST, path, token, Some(body)).await
    }

    pub async fn patch(&self, path: &str, token: &str, body: Value) -> Response {
        self.send(Method::PATCH, path, Some(token), Some(body))
            .await
    }

    pub async fn delete(&self, path: &str, token: &str) -> Response {
        self.send(Method::DELETE, path, Some(token), None).await
    }

    /// Registers a fresh user and returns the auth response body.
    pub async fn register(&self) -> Value {
        let email = format!("user-{}@example.org", Uuid::new_v4());
        let response = self
            .post(
                "/api/v1/auth/register",
                None,
                json!({"email": email, "password": "correct horse 7", "display_name": "Test User"}),
            )
            .await;
        assert_eq!(response.status, StatusCode::CREATED, "{}", response.body);
        response.body
    }

    /// Registers a fresh user and returns its access token.
    pub async fn token(&self) -> String {
        self.register().await["access_token"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

pub fn error_code(response: &Response) -> &str {
    response.body["error"]["code"].as_str().unwrap_or_default()
}

pub fn has_field_error(response: &Response, field: &str) -> bool {
    response.body["error"]["details"]
        .as_array()
        .is_some_and(|details| details.iter().any(|detail| detail["field"] == field))
}
