use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::fmt::Display;

#[derive(Serialize)]
struct ErrorResponse {
    error: &'static str,
    message: String,
}

pub struct AppError {
    status: StatusCode,
    code: &'static str,
    message: String,
    internal_error: String,
}

impl AppError {
    /// The detailed (internal) error text, for logs only.
    pub fn detail(&self) -> &str {
        &self.internal_error
    }

    pub fn internal(error: impl Display) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "INTERNAL_SERVER_ERROR",
            message: "An unexpected server error occurred".to_string(),
            internal_error: error.to_string(),
        }
    }

    pub fn unavailable(error: impl Display) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "SERVICE_UNAVAILABLE",
            message: "The requested service is temporarily unavailable".to_string(),
            internal_error: error.to_string(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        let message = message.into();

        Self {
            status: StatusCode::BAD_REQUEST,
            code: "BAD_REQUEST",
            message: message.clone(),
            internal_error: message,
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        let message = message.into();

        Self {
            status: StatusCode::NOT_FOUND,
            code: "NOT_FOUND",
            message: message.clone(),
            internal_error: message,
        }
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        let message = message.into();

        Self {
            status: StatusCode::CONFLICT,
            code: "CONFLICT",
            message: message.clone(),
            internal_error: message,
        }
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        let message = message.into();
        Self { status: StatusCode::UNAUTHORIZED, code: "UNAUTHORIZED", message: message.clone(), internal_error: message }
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        let message = message.into();
        Self { status: StatusCode::FORBIDDEN, code: "FORBIDDEN", message: message.clone(), internal_error: message }
    }

    pub fn rate_limited(message: impl Into<String>) -> Self {
        let message = message.into();
        Self { status: StatusCode::TOO_MANY_REQUESTS, code: "RATE_LIMITED", message: message.clone(), internal_error: message }
    }

    /// An external service (e.g. a job board API) failed. The message is
    /// shown to the user because it explains what to fix or retry.
    pub fn upstream(message: impl Into<String>) -> Self {
        let message = message.into();

        Self {
            status: StatusCode::BAD_GATEWAY,
            code: "UPSTREAM_ERROR",
            message: message.clone(),
            internal_error: message,
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        tracing::error!(
            error = %self.internal_error,
            status = self.status.as_u16(),
            "Application request failed"
        );

        (
            self.status,
            Json(ErrorResponse {
                error: self.code,
                message: self.message,
            }),
        )
            .into_response()
    }
}
