//! Softfern Tasks API server entry point.

use std::net::SocketAddr;

use anyhow::Context;
use softfern_tasks_api::config::Config;
use softfern_tasks_api::state::AppState;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let json_logs =
        std::env::var("LOG_FORMAT").is_ok_and(|format| format.eq_ignore_ascii_case("json"));
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new("info,softfern_tasks_api=info,sqlx=warn,tower_http=info")
    });
    if json_logs {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    let config = Config::from_env().context("invalid configuration")?;
    tracing::info!(
        ?config,
        "starting Softfern Tasks API {}",
        env!("CARGO_PKG_VERSION")
    );

    let pool = softfern_tasks_api::connect(&config)
        .await
        .context("could not connect to PostgreSQL")?;
    if config.run_migrations {
        softfern_tasks_api::MIGRATOR
            .run(&pool)
            .await
            .context("database migration failed")?;
        tracing::info!("database migrations are up to date");
    }

    let bind_addr = config.bind_addr;
    let app = softfern_tasks_api::app(AppState::new(pool, config)?);
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("could not bind to {bind_addr}"))?;
    tracing::info!("listening on http://{bind_addr} (API docs at /docs)");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("server error")?;
    tracing::info!("server stopped");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "could not listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "could not listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
