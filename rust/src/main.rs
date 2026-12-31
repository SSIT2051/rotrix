//! The app entry point `rust-anything gate` builds and replays `rust/app-cases` against.
//!
//! It is deliberately the same server `rotrixd` runs, so the recorded HTTP contract is
//! checked against the real product and not a harness.

use rotrix_core::Rotrix;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

fn env_or<T: std::str::FromStr>(key: &str, fallback: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("rotrix=info")),
        )
        .with_target(false)
        .init();

    let host: IpAddr = env_or("ROTRIX_HOST", IpAddr::from([127, 0, 0, 1]));
    let port: u16 = env_or("ROTRIX_PORT", 29100);
    let data_dir: Option<PathBuf> = std::env::var_os("ROTRIX_HOME").map(PathBuf::from);
    let token = std::env::var("ROTRIX_TOKEN").ok();

    let rotrix = Arc::new(Rotrix::boot(data_dir)?);
    let _scheduler = rotrix.manager.start_background();
    let router = rotrix_server::app::router(rotrix, token);
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(host, port)).await?;
    let bound = listener.local_addr()?;
    println!("rotrix-app listening on http://{bound}");
    axum::serve(listener, router).await
}
