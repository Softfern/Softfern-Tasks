//! The API error type and its JSON representation.

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use softfern_tasks_shared::ValidationErrors;
use softfern_tasks_shared::api::{ErrorDetail, ErrorResponse};

/// Every error a handler can return.
///
/// Internal details are logged and never sent to the client.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// One or more fields are invalid (422).
    #[error("validation failed: {0}")]
    Validation(ValidationErrors),
    /// The request is malformed (400).
    #[error("bad request: {0}")]
    BadRequest(String),
    /// Missing or invalid credentials (401).
    #[error("unauthorized: {0}")]
    Unauthorized(&'static str),
    /// The resource does not exist or belongs to someone else (404).
    #[error("{0} not found")]
    NotFound(&'static str),
    /// The request body exceeds the size limit (413).
    #[error("payload too large")]
    PayloadTooLarge,
    /// The request conflicts with existing data (409).
    #[error("conflict: {0}")]
    Conflict(String),
    /// Too many requests (429).
    #[error("rate limited")]
    RateLimited {
        /// Seconds until the client may retry.
        retry_after: u64,
    },
    /// An unexpected failure (500).
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Result alias for handlers.
pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    /// The HTTP status for this error.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn body(&self) -> ErrorDetail {
        let (code, message, details) = match self {
            Self::Validation(errors) => (
                "validation_failed",
                "The request contains invalid fields.".to_owned(),
                errors.errors.clone(),
            ),
            Self::BadRequest(message) => ("bad_request", message.clone(), Vec::new()),
            Self::Unauthorized(message) => ("unauthorized", (*message).to_owned(), Vec::new()),
            Self::NotFound(what) => (
                "not_found",
                format!("The requested {what} does not exist."),
                Vec::new(),
            ),
            Self::Conflict(message) => ("conflict", message.clone(), Vec::new()),
            Self::PayloadTooLarge => (
                "payload_too_large",
                format!(
                    "The request body must not exceed {} bytes.",
                    crate::MAX_BODY_BYTES
                ),
                Vec::new(),
            ),
            Self::RateLimited { .. } => (
                "rate_limited",
                "Too many requests. Please wait before trying again.".to_owned(),
                Vec::new(),
            ),
            Self::Internal(_) => (
                "internal_error",
                "An unexpected error occurred.".to_owned(),
                Vec::new(),
            ),
        };
        ErrorDetail {
            code: code.to_owned(),
            message,
            details,
        }
    }

    /// A single-field validation error.
    #[must_use]
    pub fn field(field: &str, message: &str) -> Self {
        let mut errors = ValidationErrors::default();
        errors.add(field, message);
        Self::Validation(errors)
    }
}

impl From<ValidationErrors> for ApiError {
    fn from(errors: ValidationErrors) -> Self {
        Self::Validation(errors)
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        if let sqlx::Error::Database(database) = &error {
            match database.code().as_deref() {
                // unique_violation
                Some("23505") => {
                    return Self::Conflict(
                        "A record with the same identifier or name already exists.".into(),
                    );
                }
                // foreign_key_violation: a referenced row is missing or owned by someone else.
                Some("23503") => return Self::NotFound("related resource"),
                // check_violation: input slipped past validation.
                Some("23514") => {
                    return Self::BadRequest("A value is outside the allowed range.".into());
                }
                _ => {}
            }
        }
        if matches!(error, sqlx::Error::RowNotFound) {
            return Self::NotFound("resource");
        }
        Self::Internal(anyhow::Error::new(error).context("database error"))
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return Self::PayloadTooLarge;
        }
        Self::BadRequest(format!("Invalid JSON body: {}", rejection.body_text()))
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::BadRequest(format!("Invalid query string: {}", rejection.body_text()))
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::BadRequest(format!("Invalid path parameter: {}", rejection.body_text()))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        match &self {
            Self::Internal(error) => tracing::error!(error = ?error, "request failed"),
            other => tracing::debug!(error = %other, status = status.as_u16(), "request rejected"),
        }
        let mut response = (status, Json(ErrorResponse { error: self.body() })).into_response();
        match self {
            Self::Unauthorized(_) => {
                response
                    .headers_mut()
                    .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            }
            Self::RateLimited { retry_after } => {
                if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
                    response.headers_mut().insert(header::RETRY_AFTER, value);
                }
            }
            _ => {}
        }
        response
    }
}
