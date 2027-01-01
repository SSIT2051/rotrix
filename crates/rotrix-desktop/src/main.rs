//! Rotrix desktop shell.
//!
//! Rotrix keeps Motrix's process layout: a long-lived controller that owns the
//! download engine and serves the renderer. Here the controller is `rotrixd`'s
//! router running in-process, and the renderer is either the system browser
//! (default) or a native webview window (`--features webview`).

#[cfg(feature = "tray")]
mod tray;

use clap::Parser;
use rotrix_core::Rotrix;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(
    name = "rotrix",
    version,
    about = "Rotrix desktop launcher (Motrix, in Rust)"
)]
struct Args {
    /// Loopback address for the embedded server.
    #[arg(long, default_value = "127.0.0.1")]
    host: IpAddr,

    /// Port for the embedded server. 0 picks a free port.
    #[arg(long, default_value_t = 0)]
    port: u16,

    /// Data directory (settings.json lives here).
    #[arg(long, env = "ROTRIX_HOME")]
    data_dir: Option<PathBuf>,

    /// Require this bearer token on /rpc/*.
    #[arg(long, env = "ROTRIX_TOKEN")]
    token: Option<String>,

    /// Start the server but do not open a window or browser.
    #[arg(long)]
    headless: bool,

    /// Write a JSON report once the native window and webview exist, then keep
    /// running. Used by the Windows and macOS smoke jobs to prove the GUI
    /// really opened on those platforms.
    #[arg(long)]
    window_probe: Option<PathBuf>,

    /// Keep a system tray item (Motrix's tray: show/hide, new task, quit).
    #[cfg(feature = "tray")]
    #[arg(long)]
    tray: bool,

    /// Show the tray even when the settings' run mode hides it.
    #[cfg(feature = "tray")]
    #[arg(long)]
    force_tray: bool,
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("rotrix=info")),
        )
        .with_target(false)
        .init();

    let args = Args::parse();
    let (url, engine) = match start_server(&args) {
        Ok(started) => started,
        Err(error) => {
            eprintln!("rotrix: could not start the local server: {error}");
            std::process::exit(1);
        }
    };
    println!("Rotrix is running at {url}");

    #[cfg(feature = "tray")]
    if args.tray || args.force_tray {
        start_tray(&args, engine.clone(), &url);
    }

    #[cfg(all(feature = "webview", not(test)))]
    {
        if !args.headless {
            run_webview(&url, args.window_probe.clone());
        }
        park();
    }

    #[cfg(any(not(feature = "webview"), test))]
    {
        let _ = &engine;
        if !args.headless {
            if let Err(error) = webbrowser::open(&url) {
                eprintln!("rotrix: could not open a browser ({error}); open {url} manually");
            }
        }
        park();
    }
}

/// Boot the engine + HTTP server on a background thread and return its URL.
fn start_server(args: &Args) -> Result<(String, Arc<Rotrix>), Box<dyn std::error::Error>> {
    let listener = std::net::TcpListener::bind(SocketAddr::new(args.host, args.port))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let rotrix = Arc::new(Rotrix::boot(args.data_dir.clone())?);
    let router = rotrix_server::app::router(rotrix.clone(), args.token.clone());
    let server_rotrix = rotrix.clone();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                tracing::error!(%error, "could not build the tokio runtime");
                return;
            }
        };
        runtime.block_on(async move {
            // The manager spawns its scheduler, so it needs the runtime first.
            server_rotrix.manager.start_background();
            let listener = match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => listener,
                Err(error) => {
                    tracing::error!(%error, "could not adopt the listener");
                    return;
                }
            };
            if let Err(error) = axum::serve(listener, router).await {
                tracing::error!(%error, "server stopped");
            }
        });
    });
    Ok((format!("http://{addr}"), rotrix))
}

/// Motrix's tray runs beside the window; here it gets its own thread so the
/// window (or the browser launcher) keeps the main one.
#[cfg(feature = "tray")]
fn start_tray(args: &Args, rotrix: Arc<Rotrix>, url: &str) {
    if args.force_tray {
        std::thread::spawn({
            let rotrix = rotrix.clone();
            move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tray runtime");
                runtime.block_on(async {
                    let mut settings = rotrix.manager.settings().await;
                    settings.app.run_mode = 1;
                    let _ = rotrix.manager.replace_settings(settings).await;
                });
            }
        });
    }
    let url = url.to_string();
    std::thread::spawn(move || {
        let toggle = url.clone();
        if let Err(error) = tray::run(
            rotrix,
            Box::new(move || {
                let _ = webbrowser::open(&toggle);
            }),
            Box::new(|| std::process::exit(0)),
        ) {
            eprintln!("rotrix: tray unavailable ({error})");
        }
    });
}

fn park() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

#[cfg(feature = "webview")]
fn run_webview(url: &str, probe: Option<PathBuf>) {
    use tao::dpi::LogicalSize;
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;

    let event_loop = EventLoop::new();
    let window = match WindowBuilder::new()
        .with_title("Rotrix")
        .with_inner_size(LogicalSize::new(1160.0, 760.0))
        .with_min_inner_size(LogicalSize::new(720.0, 480.0))
        .build(&event_loop)
    {
        Ok(window) => window,
        Err(error) => {
            eprintln!("rotrix: could not create a window ({error}); open {url} manually");
            park();
        }
    };
    let builder = wry::WebViewBuilder::new().with_url(url);

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(container) => builder.build_gtk(container),
            None => {
                eprintln!("rotrix: GTK container unavailable; open {url} manually");
                park();
            }
        }
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window);

    let webview = match webview {
        Ok(webview) => webview,
        Err(error) => {
            eprintln!("rotrix: could not create the webview ({error}); open {url} manually");
            park();
        }
    };

    if let Some(path) = probe.as_ref() {
        let size = window.inner_size();
        let report = format!(
            "{{\"platform\":\"{}\",\"url\":\"{url}\",\"title\":\"Rotrix\",\"width\":{},\"height\":{},\"webview\":\"created\"}}",
            std::env::consts::OS,
            size.width,
            size.height
        );
        if let Err(error) = std::fs::write(path, report) {
            eprintln!("rotrix: could not write the window probe ({error})");
        }
    }

    event_loop.run(move |_event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _ = &webview;
    });
}
