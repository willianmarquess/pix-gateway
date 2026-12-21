use std::time::Duration;

use axum::{Router, extract::State, http::StatusCode, routing::get};
use tokio::time::timeout;

mod state;

pub(crate) use state::AppState;

pub(crate) fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .with_state(state)
}

async fn healthz(State(state): State<AppState>) -> (StatusCode, &'static str) {
    let result = timeout(Duration::from_secs(2), crate::mongo::ping(&state.mongo)).await;

    match result {
        Ok(Ok(())) => (StatusCode::OK, "Ok"),
        Ok(Err(error)) => {
            tracing::warn!(%error, "MongoDB healthcheck failed");

            (StatusCode::SERVICE_UNAVAILABLE, "Unavailable")
        }
        Err(_) => {
            tracing::warn!("MongoDB healthcheck timed out");

            (StatusCode::SERVICE_UNAVAILABLE, "Unavailable")
        }
    }
}
