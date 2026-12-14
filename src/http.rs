use axum::{Router, routing::get};

pub(crate) fn router() -> Router {
    Router::new().route("/healthz", get(healthz))
}

async fn healthz() -> &'static str {
    "Ok"
}
