//! Purpose: Process entry: load .env, build the relay from the environment, serve HTTP.
//! Caller: Operators and the Docker image.
//! Dependencies: relay_server (lib.rs), tokio, tracing.
//! Main functions: main.
//! Side effects: Binds RELAY_BIND, opens channel databases, starts delivery workers.

use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().init();
    let (relay, router) = relay_server::from_env().await?;
    let bind = std::env::var("RELAY_BIND").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    relay.spawn_workers();
    let channels: Vec<_> = relay.channels().map(|channel| channel.name()).collect();
    tracing::info!(address = %listener.local_addr()?, ?channels, "Relay listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            shutdown_signal().await;
        })
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
