use tokio::net::TcpListener;

use crate::config::Config;

pub(crate) async fn run(config: Config) -> std::io::Result<()> {
    let router = crate::http::router();
    let listener = TcpListener::bind(config.http_addr).await?;
    axum::serve(listener, router).await
}
