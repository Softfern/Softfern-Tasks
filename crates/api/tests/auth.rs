//! Authentication, session, and token behaviour.

mod common;

use axum::http::{Method, StatusCode, header};
use common::{app, app_with, error_code, has_field_error};
use serde_json::json;

#[tokio::test]
async fn register_login_and_profile() {
    let Some(app) = app().await else { return };
    let email = format!("Ada-{}@Example.org", uuid::Uuid::new_v4());
    let password = "analytical-engine-1843";

    let registered = app
        .post(
            "/api/v1/auth/register",
            None,
            json!({"email": email, "password": password, "display_name": " Ada "}),
        )
        .await;
    assert_eq!(registered.status, StatusCode::CREATED);
    assert_eq!(registered.body["user"]["email"], email.to_lowercase());
    assert_eq!(registered.body["user"]["display_name"], "Ada");
    assert_eq!(registered.body["token_type"], "Bearer");
    assert!(registered.body["user"].get("password_hash").is_none());

    let duplicate = app
        .post(
            "/api/v1/auth/register",
            None,
            json!({"email": email.to_uppercase(), "password": password, "display_name": "Ada"}),
        )
        .await;
    assert_eq!(duplicate.status, StatusCode::CONFLICT);

    let weak = app
        .post(
            "/api/v1/auth/register",
            None,
            json!({"email": "not-an-email", "password": "short", "display_name": ""}),
        )
        .await;
    assert_eq!(weak.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(&weak), "validation_failed");
    for field in ["email", "password", "display_name"] {
        assert!(has_field_error(&weak, field), "{field} should be reported");
    }

    let wrong = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": email, "password": "wrong-password-1"}),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.headers[header::WWW_AUTHENTICATE], "Bearer");
    let unknown = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": "nobody@example.org", "password": password}),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        unknown.body, wrong.body,
        "unknown accounts are indistinguishable"
    );

    let login = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": email, "password": password}),
        )
        .await;
    assert_eq!(login.status, StatusCode::OK);
    let token = login.body["access_token"].as_str().unwrap();

    let me = app.get("/api/v1/auth/me", token).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.body["id"], registered.body["user"]["id"]);

    let anonymous = app.send(Method::GET, "/api/v1/auth/me", None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let garbage = app.get("/api/v1/auth/me", "garbage").await;
    assert_eq!(garbage.status, StatusCode::UNAUTHORIZED);

    let renamed = app
        .patch(
            "/api/v1/auth/me",
            token,
            json!({"display_name": "Augusta Ada"}),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK);
    assert_eq!(renamed.body["display_name"], "Augusta Ada");

    let other = app.register().await;
    let taken = app
        .patch(
            "/api/v1/auth/me",
            token,
            json!({"email": other["user"]["email"]}),
        )
        .await;
    assert_eq!(taken.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn refresh_tokens_rotate_and_reuse_revokes_the_session() {
    let Some(app) = app().await else { return };
    let auth = app.register().await;
    let first = auth["refresh_token"].as_str().unwrap();

    let rotated = app
        .post(
            "/api/v1/auth/refresh",
            None,
            json!({"refresh_token": first}),
        )
        .await;
    assert_eq!(rotated.status, StatusCode::OK);
    let second = rotated.body["refresh_token"].as_str().unwrap();
    let access = rotated.body["access_token"].as_str().unwrap();
    assert_ne!(first, second);
    assert_eq!(
        app.get("/api/v1/auth/me", access).await.status,
        StatusCode::OK
    );

    // Replaying the first token looks like theft: the whole session ends.
    let replay = app
        .post(
            "/api/v1/auth/refresh",
            None,
            json!({"refresh_token": first}),
        )
        .await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED);
    let after = app
        .post(
            "/api/v1/auth/refresh",
            None,
            json!({"refresh_token": second}),
        )
        .await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        app.get("/api/v1/auth/me", access).await.status,
        StatusCode::UNAUTHORIZED
    );

    let bogus = app
        .post(
            "/api/v1/auth/refresh",
            None,
            json!({"refresh_token": "0".repeat(64)}),
        )
        .await;
    assert_eq!(bogus.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_ends_the_session_immediately() {
    let Some(app) = app().await else { return };
    let auth = app.register().await;
    let access = auth["access_token"].as_str().unwrap();
    let refresh = auth["refresh_token"].as_str().unwrap();

    let logout = app
        .post(
            "/api/v1/auth/logout",
            None,
            json!({"refresh_token": refresh}),
        )
        .await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get("/api/v1/auth/me", access).await.status,
        StatusCode::UNAUTHORIZED
    );
    let reuse = app
        .post(
            "/api/v1/auth/refresh",
            None,
            json!({"refresh_token": refresh}),
        )
        .await;
    assert_eq!(reuse.status, StatusCode::UNAUTHORIZED);
    // Logging out twice is harmless.
    let again = app
        .post(
            "/api/v1/auth/logout",
            None,
            json!({"refresh_token": refresh}),
        )
        .await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn logout_everywhere_revokes_all_sessions() {
    let Some(app) = app().await else { return };
    let auth = app.register().await;
    let email = auth["user"]["email"].as_str().unwrap();
    let second = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": email, "password": "correct horse 7"}),
        )
        .await;
    let second_access = second.body["access_token"].as_str().unwrap();

    let logout = app
        .post(
            "/api/v1/auth/logout",
            None,
            json!({"refresh_token": auth["refresh_token"], "all_sessions": true}),
        )
        .await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get("/api/v1/auth/me", second_access).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn changing_the_password_signs_out_other_sessions() {
    let Some(app) = app().await else { return };
    let auth = app.register().await;
    let email = auth["user"]["email"].as_str().unwrap();
    let current = auth["access_token"].as_str().unwrap();
    let other = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": email, "password": "correct horse 7"}),
        )
        .await;
    let other_access = other.body["access_token"].as_str().unwrap();

    let wrong = app
        .post(
            "/api/v1/auth/change-password",
            Some(current),
            json!({"current_password": "nope-nope-1", "new_password": "new secret 42"}),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(has_field_error(&wrong, "current_password"));

    let changed = app
        .post(
            "/api/v1/auth/change-password",
            Some(current),
            json!({"current_password": "correct horse 7", "new_password": "new secret 42"}),
        )
        .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get("/api/v1/auth/me", current).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/auth/me", other_access).await.status,
        StatusCode::UNAUTHORIZED
    );

    let old = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": email, "password": "correct horse 7"}),
        )
        .await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = app
        .post(
            "/api/v1/auth/login",
            None,
            json!({"email": email, "password": "new secret 42"}),
        )
        .await;
    assert_eq!(new.status, StatusCode::OK);
}

#[tokio::test]
async fn authentication_endpoints_are_rate_limited() {
    let Some(app) = app_with(|config| config.auth_rate_limit_per_minute = 3).await else {
        return;
    };
    let body = json!({"email": "nobody@example.org", "password": "whatever-1"});
    for _ in 0..3 {
        assert_eq!(
            app.post("/api/v1/auth/login", None, body.clone())
                .await
                .status,
            StatusCode::UNAUTHORIZED
        );
    }
    let limited = app.post("/api/v1/auth/login", None, body).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error_code(&limited), "rate_limited");
    let retry: u64 = limited.headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&retry));
}
