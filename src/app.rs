use tokio::net::TcpListener;

use crate::config::Config;

pub(crate) async fn run(config: Config) -> std::io::Result<()> {
    let router = crate::http::router();
    let listener = TcpListener::bind(config.http_addr).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        "Http server initiated"
    );
    axum::serve(listener, router).await
}
