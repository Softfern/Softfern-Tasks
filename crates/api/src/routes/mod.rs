//! HTTP routes.

pub mod auth;
pub mod health;
pub mod projects;
pub mod subtasks;
pub mod tags;
pub mod tasks;

use axum::Router;
use axum::middleware;
use axum::routing::{get, post, put};

use crate::rate_limit::limit_auth;
use crate::state::AppState;

/// Builds the `/api/v1` routes.
pub fn api_v1(state: &AppState) -> Router<AppState> {
    let limited_auth = Router::new()
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/refresh", post(auth::refresh))
        .route("/auth/change-password", post(auth::change_password))
        .route_layer(middleware::from_fn_with_state(state.clone(), limit_auth));

    Router::new()
        .merge(limited_auth)
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me).patch(auth::update_me))
        .route("/projects", get(projects::list).post(projects::create))
        .route(
            "/projects/{id}",
            get(projects::get)
                .patch(projects::update)
                .delete(projects::delete),
        )
        .route("/tasks", get(tasks::list).post(tasks::create))
        .route(
            "/tasks/{id}",
            get(tasks::get).patch(tasks::update).delete(tasks::delete),
        )
        .route("/tasks/{id}/complete", post(tasks::complete))
        .route("/tasks/{id}/restore", post(tasks::restore))
        .route(
            "/tasks/{id}/tags/{tag_id}",
            put(tags::assign).delete(tags::unassign),
        )
        .route(
            "/tasks/{id}/subtasks",
            get(subtasks::list).post(subtasks::create),
        )
        .route(
            "/subtasks/{id}",
            axum::routing::patch(subtasks::update).delete(subtasks::delete),
        )
        .route("/subtasks/{id}/complete", post(subtasks::complete))
        .route("/tags", get(tags::list).post(tags::create))
        .route(
            "/tags/{id}",
            axum::routing::patch(tags::update).delete(tags::delete),
        )
}
