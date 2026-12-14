use tokio::net::TcpListener;

use crate::config::Config;

pub(crate) async fn run(config: Config) -> std::io::Result<()> {
    let router = crate::http::router();
    let listener = TcpListener::bind(config.http_addr).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        "Http server initiated"
    );
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    tracing::info!("Http server Stopped");
    Ok(())
}

async fn shutdown_signal() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => {
            tracing::info!("Shutdown requested");
        }
        Err(error) => {
            tracing::error!(
                %error,
                "Failed to listen for shutdown signal"
            );
        }
    }
}
