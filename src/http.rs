use std::time::Duration;

use axum::{Router, extract::State, http::StatusCode, routing::get};
use mongodb::Client;
use tokio::time::timeout;

pub(crate) fn router(mongo: Client) -> Router {
    Router::new().route("/healthz", get(healthz).with_state(mongo))
}

async fn healthz(State(mongo): State<Client>) -> (StatusCode, &'static str) {
    let result = timeout(Duration::from_secs(2), crate::mongo::ping(&mongo)).await;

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
