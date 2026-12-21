mod app;
mod charge;
mod config;
mod http;
mod merchant;
mod mongo;
mod psp;
mod telemetry;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv()?;
    telemetry::init();
    let config = config::Config::from_env()?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(app::run(config))?;
    Ok(())
}
