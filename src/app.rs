use tokio::net::TcpListener;

use crate::config::Config;

pub(crate) async fn run(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    let mongo = crate::mongo::connect(&config.mongodb_uri).await?;
    tracing::info!("MongoDB connection verified");

    let router = crate::http::router(mongo.clone());
    let listener = TcpListener::bind(config.http_addr).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        "Http server initiated"
    );
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await;
    mongo.shutdown().await;
    result?;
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
