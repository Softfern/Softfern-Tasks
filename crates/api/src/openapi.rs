//! The OpenAPI document served at `/api-docs/openapi.json`.

use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::routes;

/// The complete API description.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Softfern Tasks API",
        description = "REST API for Softfern Tasks: projects, tasks, tags, and subtasks with \
            secure, token-based authentication.\n\n\
            **Authentication.** Register or log in to receive a short-lived JWT access token and a \
            single-use refresh token. Send the access token as `Authorization: Bearer <token>`. \
            Exchange the refresh token at `/api/v1/auth/refresh` before the access token expires; \
            every refresh returns a new refresh token and invalidates the old one.\n\n\
            **Errors.** Every error response has the shape \
            `{\"error\": {\"code\": \"...\", \"message\": \"...\", \"details\": [...]}}`. \
            Validation errors (422) list the offending fields in `details`.\n\n\
            **Example.**\n\n\
            ```\ncurl -X POST http://localhost:8080/api/v1/auth/login \\\n  -H 'Content-Type: application/json' \\\n  -d '{\"email\":\"ada@example.org\",\"password\":\"analytical-engine-1843\"}'\n```",
        license(name = "MIT", url = "https://github.com/Softfern/Softfern-Tasks/blob/main/LICENSE"),
        contact(name = "Softfern", url = "https://softfern.sumox.net"),
    ),
    servers((url = "/", description = "This server")),
    paths(
        routes::health::live,
        routes::health::ready,
        routes::auth::register,
        routes::auth::login,
        routes::auth::refresh,
        routes::auth::logout,
        routes::auth::me,
        routes::auth::update_me,
        routes::auth::change_password,
        routes::projects::list,
        routes::projects::create,
        routes::projects::get,
        routes::projects::update,
        routes::projects::delete,
        routes::tasks::list,
        routes::tasks::create,
        routes::tasks::get,
        routes::tasks::update,
        routes::tasks::delete,
        routes::tasks::complete,
        routes::tasks::restore,
        routes::tags::list,
        routes::tags::create,
        routes::tags::update,
        routes::tags::delete,
        routes::tags::assign,
        routes::tags::unassign,
        routes::subtasks::list,
        routes::subtasks::create,
        routes::subtasks::update,
        routes::subtasks::delete,
        routes::subtasks::complete,
    ),
    modifiers(&BearerAuth),
    tags(
        (name = "Authentication", description = "Accounts, sessions, and tokens"),
        (name = "Projects", description = "Groups of tasks"),
        (name = "Tasks", description = "Tasks with search, filters, sorting, and pagination"),
        (name = "Tags", description = "Labels and their assignment to tasks"),
        (name = "Subtasks", description = "Checklist items within a task"),
        (name = "Health", description = "Service probes"),
    )
)]
pub struct ApiDoc;

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        let mut scheme = Http::new(HttpAuthScheme::Bearer);
        scheme.bearer_format = Some("JWT".into());
        scheme.description = Some("Access token from login, registration, or refresh.".into());
        components.add_security_scheme("bearer_auth", SecurityScheme::Http(scheme));
    }
}
