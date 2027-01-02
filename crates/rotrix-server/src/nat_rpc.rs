//! NAT/UPnP channels: `command:enableNat|disableNat|forceRemapNat|
//! exportNatBundle|getNatDiagnostic|runNatDiagnostic` and `query:natStatus`.

use crate::handlers::AppState;
use rotrix_core::nat;
use serde_json::{json, Value};
use std::time::Duration;

pub struct NatRuntime {
    pub enabled: bool,
    pub port: u16,
    pub remaps: u32,
    pub last_error: Option<String>,
    pub gateway: Option<nat::GatewayInfo>,
    pub diagnostic: Option<Value>,
    forwarder: Option<tokio::task::JoinHandle<()>>,
}

impl NatRuntime {
    pub fn new(port: u16) -> Self {
        Self {
            enabled: false,
            port,
            remaps: 0,
            last_error: None,
            gateway: None,
            diagnostic: None,
            forwarder: None,
        }
    }

    fn stop(&mut self) {
        if let Some(handle) = self.forwarder.take() {
            handle.abort();
        }
        self.enabled = false;
    }

    fn start(&mut self) {
        self.stop();
        let ports = vec![self.port];
        self.forwarder = Some(tokio::spawn(async move {
            match librqbit_upnp::UpnpPortForwarder::new(ports, None, None) {
                Ok(forwarder) => forwarder.run_forever().await,
                Err(error) => tracing::warn!(%error, "upnp forwarder could not start"),
            }
        }));
        self.enabled = true;
    }

    pub fn status(&self) -> Value {
        nat::status_json(
            self.enabled,
            self.port,
            self.gateway.as_ref(),
            self.last_error.as_deref(),
            self.remaps,
        )
    }
}

fn requested_port(args: &Value, fallback: u16) -> u16 {
    args.get("port")
        .and_then(Value::as_u64)
        .map(|port| port as u16)
        .filter(|port| nat::valid_port(*port))
        .unwrap_or(fallback)
}

pub async fn handle_command(state: &AppState, channel: &str, args: &Value) -> Option<Value> {
    let mut runtime = state.nat.lock().await;
    match channel {
        "command:enableNat" => {
            let port = requested_port(args, runtime.port);
            runtime.port = port;
            runtime.start();
            drop(runtime);
            let gateway = nat::probe_gateway(Duration::from_secs(3)).await;
            let mut runtime = state.nat.lock().await;
            match gateway {
                Ok(info) => {
                    runtime.gateway = Some(info);
                    runtime.last_error = None;
                }
                Err(error) => runtime.last_error = Some(error),
            }
            let status = runtime.status();
            drop(runtime);
            state.rotrix.events.publish(
                rotrix_core::protocol::event::NAT_STATE_CHANGED,
                json!({ "status": status }),
            );
            Some(json!({ "ok": true, "status": status }))
        }
        "command:disableNat" => {
            runtime.stop();
            let status = runtime.status();
            drop(runtime);
            state.rotrix.events.publish(
                rotrix_core::protocol::event::NAT_STATE_CHANGED,
                json!({ "status": status }),
            );
            Some(json!({ "ok": true, "status": status }))
        }
        "command:forceRemapNat" => {
            runtime.remaps = runtime.remaps.saturating_add(1);
            runtime.start();
            Some(json!({ "ok": true, "remaps": runtime.remaps, "status": runtime.status() }))
        }
        "command:runNatDiagnostic" => {
            let port = runtime.port;
            drop(runtime);
            let engine_port = state
                .rotrix
                .manager
                .started_bt_engine()
                .and_then(|engine| engine.listen_port());
            let probe = nat::probe_gateway(Duration::from_secs(3)).await;
            let report = match &probe {
                Ok(info) => nat::diagnostic_json(Ok(info), port, engine_port),
                Err(error) => nat::diagnostic_json(Err(error.as_str()), port, engine_port),
            };
            let mut runtime = state.nat.lock().await;
            if let Ok(info) = probe {
                runtime.gateway = Some(info);
                runtime.last_error = None;
            } else if let Err(error) = probe {
                runtime.last_error = Some(error);
            }
            runtime.diagnostic = Some(report.clone());
            Some(json!({ "ok": true, "diagnostic": report }))
        }
        "command:getNatDiagnostic" => Some(json!({ "diagnostic": runtime.diagnostic })),
        "command:exportNatBundle" => {
            let bundle = nat::bundle_json(
                runtime.status(),
                runtime.diagnostic.clone().unwrap_or(Value::Null),
            );
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| state.rotrix.data_dir.join("nat-bundle.json"));
            let written = std::fs::write(
                &path,
                serde_json::to_vec_pretty(&bundle).unwrap_or_default(),
            );
            Some(match written {
                Ok(()) => json!({ "ok": true, "path": path.to_string_lossy(), "bundle": bundle }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            })
        }
        _ => None,
    }
}

pub async fn handle_query(state: &AppState, channel: &str) -> Option<Value> {
    match channel {
        "query:getNatDiagnostic" => {
            let runtime = state.nat.lock().await;
            Some(json!({ "diagnostic": runtime.diagnostic }))
        }
        "query:getNatStatus" | "query:natStatus" => {
            let runtime = state.nat.lock().await;
            Some(json!({ "status": runtime.status() }))
        }
        _ => None,
    }
}
