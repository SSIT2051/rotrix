//! `rotrixd` — the Rotrix control server.
//!
//! Replaces both halves of Motrix's runtime: the Electron main process (task
//! manager, engine supervision, settings) and the Fastify control server
//! (`/rpc/command`, `/rpc/query`, `/rpc/events`).

use clap::Parser;
use rotrix_core::Rotrix;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Parser)]
#[command(
    name = "rotrixd",
    version,
    about = "Rotrix download manager server (Motrix, in Rust)"
)]
struct Args {
    /// Address to bind. Loopback by default: Rotrix has no auth unless --token is set.
    #[arg(long, default_value = "127.0.0.1")]
    host: IpAddr,

    /// Port to bind.
    #[arg(long, short, default_value_t = 29100, env = "ROTRIX_PORT")]
    port: u16,

    /// Data directory (settings.json lives here).
    #[arg(long, env = "ROTRIX_HOME")]
    data_dir: Option<PathBuf>,

    /// Require this bearer token on /rpc/* (and the event socket).
    #[arg(long, env = "ROTRIX_TOKEN")]
    token: Option<String>,

    /// Print the bound URL and exit the process group into the background only
    /// when a supervisor asks for it; kept for parity with Motrix's `--server`.
    #[arg(long, hide = true)]
    print_url: bool,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("rotrix=info,tower_http=warn")
            }),
        )
        .with_target(false)
        .init();

    let args = Args::parse();
    let rotrix = Arc::new(Rotrix::boot(args.data_dir)?);
    let _scheduler = rotrix.manager.start_background();

    let router = rotrix_server::app::router(rotrix.clone(), args.token.clone());
    let addr = SocketAddr::new(args.host, args.port);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    let url = format!("http://{bound}");
    tracing::info!(%url, data_dir = %rotrix.data_dir.display(), "rotrixd listening");
    if args.print_url {
        println!("{url}");
    }
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}
