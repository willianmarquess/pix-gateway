use std::sync::Arc;
use tokio::net::TcpListener;

use crate::{
    charge::{ChargeService, MongoChargeRepository},
    config::Config,
    http::AppState,
    merchant::{MerchantService, MongoMerchantRepository},
};

pub(crate) async fn run(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    let mongo = crate::mongo::connect(&config.mongodb_uri).await?;
    tracing::info!("MongoDB connection verified");

    let database = mongo.database("pix_gateway");
    let merchant_repository = MongoMerchantRepository::new(database.clone());
    let merchant_service = MerchantService::new(merchant_repository);
    let charge_repository = MongoChargeRepository::new(database);
    let charge_service = ChargeService::new(merchant_service, charge_repository);

    let state = AppState {
        mongo: mongo.clone(),
        charges: Arc::new(charge_service),
    };

    let router = crate::http::router(state);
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
