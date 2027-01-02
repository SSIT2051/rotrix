//! NAT / UPnP port mapping, built on `librqbit-upnp` (the SSDP + SOAP
//! implementation rqbit uses for its own port forwarding).
//!
//! `command:enableNat` leases the BT listen port on the home router, `disable`
//! removes it, and the diagnostic channels report what the SSDP probe found.

use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct GatewayInfo {
    pub location: String,
    pub friendly_name: String,
    pub model_name: String,
    pub services: Vec<String>,
}

/// SSDP probe for a WANIPConnection-capable gateway.
pub async fn probe_gateway(timeout: Duration) -> Result<GatewayInfo, String> {
    use librqbit_upnp::{
        discover_once, discover_services, UpnpDiscoverResponse, SSDP_SEARCH_WAN_IPCONNECTION_ST,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<UpnpDiscoverResponse>();
    discover_once(&tx, SSDP_SEARCH_WAN_IPCONNECTION_ST, timeout, None)
        .await
        .map_err(|error| error.to_string())?;
    drop(tx);
    let response = rx
        .recv()
        .await
        .ok_or_else(|| "no UPnP gateway answered the SSDP search".to_string())?;
    let root = discover_services(response.location.clone())
        .await
        .map_err(|error| error.to_string())?;
    let device = root
        .devices
        .first()
        .ok_or_else(|| "gateway description has no device".to_string())?;
    let mut services = Vec::new();
    for service in &device.service_list.services {
        services.push(service.service_type.clone());
    }
    for child in &device.device_list.devices {
        for service in &child.service_list.services {
            services.push(service.service_type.clone());
        }
    }
    Ok(GatewayInfo {
        location: response.location.to_string(),
        friendly_name: device.name().to_string(),
        model_name: device.device_type.clone(),
        services,
    })
}

/// A valid mapping port is a real, non-privileged TCP port.
pub fn valid_port(port: u16) -> bool {
    port >= 1024
}

pub fn status_json(
    enabled: bool,
    port: u16,
    gateway: Option<&GatewayInfo>,
    error: Option<&str>,
    remaps: u32,
) -> Value {
    json!({
        "enabled": enabled,
        "mapping": if enabled { "active" } else { "inactive" },
        "port": port,
        "externalPort": if enabled { Value::from(port) } else { Value::Null },
        "externalIp": Value::Null,
        "gateway": gateway.map(|info| json!({
            "friendlyName": info.friendly_name,
            "modelName": info.model_name,
            "location": info.location,
            "services": info.services,
        })),
        "remaps": remaps,
        "lastError": error,
    })
}

pub fn diagnostic_json(
    gateway: Result<&GatewayInfo, &str>,
    port: u16,
    engine_port: Option<u16>,
) -> Value {
    let (reachable, gateway_value, message) = match gateway {
        Ok(info) => (
            true,
            json!({
                "friendlyName": info.friendly_name,
                "modelName": info.model_name,
                "location": info.location,
                "services": info.services,
            }),
            "UPnP gateway found".to_string(),
        ),
        Err(error) => (false, Value::Null, error.to_string()),
    };
    json!({
        "checkedAt": chrono::Utc::now().timestamp_millis(),
        "upnp": reachable,
        "port": port,
        "enginePort": engine_port,
        "portMatchesEngine": engine_port.map(|engine| engine == port).unwrap_or(false),
        "gateway": gateway_value,
        "message": message,
    })
}

/// Report bundle written by `command:exportNatBundle`.
pub fn bundle_json(status: Value, diagnostic: Value) -> Value {
    json!({
        "generatedAt": chrono::Utc::now().timestamp_millis(),
        "app": format!("rotrix {}", env!("CARGO_PKG_VERSION")),
        "status": status,
        "diagnostic": diagnostic,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_below_the_unprivileged_range_are_rejected() {
        assert!(valid_port(51413));
        assert!(!valid_port(80));
    }

    #[test]
    fn status_reports_mapping_state_and_gateway() {
        let gateway = GatewayInfo {
            location: "http://192.168.1.1:5000/rootDesc.xml".into(),
            friendly_name: "Home Router".into(),
            model_name: "RT-1".into(),
            services: vec!["urn:schemas-upnp-org:service:WANIPConnection:1".into()],
        };
        let active = status_json(true, 51413, Some(&gateway), None, 2);
        assert_eq!(active["enabled"], true);
        assert_eq!(active["mapping"], "active");
        assert_eq!(active["externalPort"], 51413);
        assert_eq!(active["gateway"]["friendlyName"], "Home Router");
        let inactive = status_json(false, 51413, None, Some("SSDP timeout"), 0);
        assert_eq!(inactive["mapping"], "inactive");
        assert_eq!(inactive["lastError"], "SSDP timeout");
    }

    #[test]
    fn diagnostics_explain_a_missing_gateway() {
        let report = diagnostic_json(Err("no gateway"), 51413, Some(51413));
        assert_eq!(report["upnp"], false);
        assert_eq!(report["portMatchesEngine"], true);
        assert_eq!(report["message"], "no gateway");
    }

    #[test]
    fn bundles_carry_both_reports() {
        let bundle = bundle_json(json!({"enabled": true}), json!({"upnp": false}));
        assert_eq!(bundle["status"]["enabled"], true);
        assert_eq!(bundle["diagnostic"]["upnp"], false);
    }
}
