//! aria2 JSON-RPC client, ported from Motrix `src/core/engine/aria2/`
//! (`aria2-rpc-client.ts`, `json-rpc-protocol.ts`, `web-socket-transport.ts`).
//!
//! Rotrix speaks the same protocol so an existing Motrix/aria2 daemon can be
//! driven by it, but the built-in Rust engine does not need aria2 at all.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, thiserror::Error)]
pub enum RpcError {
    #[error("rpc transport: {0}")]
    Transport(String),
    #[error("rpc error {code}: {message}")]
    Remote { code: i64, message: String },
    #[error("rpc payload: {0}")]
    Payload(String),
}

impl RpcError {
    pub fn code(&self) -> Option<i64> {
        match self {
            RpcError::Remote { code, .. } => Some(*code),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Aria2Client {
    endpoint: String,
    ws_endpoint: String,
    secret: String,
    http: reqwest::Client,
    next_id: std::sync::Arc<AtomicU64>,
}

impl Aria2Client {
    pub fn new(host: &str, port: u16, secret: impl Into<String>) -> Self {
        let host = host.trim_matches(|c| c == '[' || c == ']');
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        Self {
            endpoint: format!("http://{host}:{port}/jsonrpc"),
            ws_endpoint: format!("ws://{host}:{port}/jsonrpc"),
            secret: secret.into(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .unwrap_or_default(),
            next_id: std::sync::Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn ws_endpoint(&self) -> &str {
        &self.ws_endpoint
    }

    fn params(&self, mut params: Vec<Value>) -> Vec<Value> {
        if !self.secret.is_empty() {
            params.insert(0, Value::String(format!("token:{}", self.secret)));
        }
        params
    }

    pub async fn call(&self, method: &str, params: Vec<Value>) -> Result<Value, RpcError> {
        let id = format!("rotrix-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": self.params(params),
        });
        let response = self
            .http
            .post(&self.endpoint)
            .json(&body)
            .send()
            .await
            .map_err(|e| RpcError::Transport(e.to_string()))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| RpcError::Transport(e.to_string()))?;
        if !status.is_success() && text.is_empty() {
            return Err(RpcError::Transport(format!("HTTP {status}")));
        }
        let value: Value =
            serde_json::from_str(&text).map_err(|e| RpcError::Payload(e.to_string()))?;
        if let Some(error) = value.get("error") {
            return Err(RpcError::Remote {
                code: error.get("code").and_then(Value::as_i64).unwrap_or(-1),
                message: error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown aria2 error")
                    .to_string(),
            });
        }
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn get_version(&self) -> Result<String, RpcError> {
        let value = self.call("aria2.getVersion", vec![]).await?;
        Ok(value
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string())
    }

    pub async fn add_uri(&self, uris: &[String], options: Value) -> Result<String, RpcError> {
        let value = self
            .call("aria2.addUri", vec![json!(uris), options])
            .await?;
        value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| RpcError::Payload("missing gid".into()))
    }

    pub async fn add_torrent(&self, base64: &str, options: Value) -> Result<String, RpcError> {
        let value = self
            .call("aria2.addTorrent", vec![json!(base64), json!([]), options])
            .await?;
        value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| RpcError::Payload("missing gid".into()))
    }

    pub async fn tell_status(&self, gid: &str) -> Result<Aria2Status, RpcError> {
        let keys = [
            "gid",
            "status",
            "totalLength",
            "completedLength",
            "uploadLength",
            "downloadSpeed",
            "uploadSpeed",
            "connections",
            "errorMessage",
            "errorCode",
            "dir",
            "files",
            "bittorrent",
            "infoHash",
            "pieceLength",
        ];
        let value = self
            .call("aria2.tellStatus", vec![json!(gid), json!(keys)])
            .await?;
        serde_json::from_value(value).map_err(|e| RpcError::Payload(e.to_string()))
    }

    pub async fn pause(&self, gid: &str) -> Result<String, RpcError> {
        Ok(self
            .call("aria2.pause", vec![json!(gid)])
            .await?
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    pub async fn unpause(&self, gid: &str) -> Result<String, RpcError> {
        Ok(self
            .call("aria2.unpause", vec![json!(gid)])
            .await?
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    pub async fn remove(&self, gid: &str) -> Result<String, RpcError> {
        Ok(self
            .call("aria2.remove", vec![json!(gid)])
            .await?
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    pub async fn pause_all(&self) -> Result<(), RpcError> {
        self.call("aria2.pauseAll", vec![]).await.map(|_| ())
    }

    pub async fn unpause_all(&self) -> Result<(), RpcError> {
        self.call("aria2.unpauseAll", vec![]).await.map(|_| ())
    }

    pub async fn tell_active(&self) -> Result<Vec<Aria2Status>, RpcError> {
        self.tell_list("aria2.tellActive").await
    }

    pub async fn tell_waiting(&self, offset: u32, num: u32) -> Result<Vec<Aria2Status>, RpcError> {
        let keys: Vec<String> = Vec::new();
        let value = self
            .call(
                "aria2.tellWaiting",
                vec![json!(offset), json!(num), json!(keys)],
            )
            .await?;
        serde_json::from_value(value).map_err(|e| RpcError::Payload(e.to_string()))
    }

    pub async fn tell_stopped(&self, offset: u32, num: u32) -> Result<Vec<Aria2Status>, RpcError> {
        let keys: Vec<String> = Vec::new();
        let value = self
            .call(
                "aria2.tellStopped",
                vec![json!(offset), json!(num), json!(keys)],
            )
            .await?;
        serde_json::from_value(value).map_err(|e| RpcError::Payload(e.to_string()))
    }

    async fn tell_list(&self, method: &str) -> Result<Vec<Aria2Status>, RpcError> {
        let keys: Vec<String> = Vec::new();
        let value = self.call(method, vec![json!(keys)]).await?;
        serde_json::from_value(value).map_err(|e| RpcError::Payload(e.to_string()))
    }

    pub async fn get_global_stat(&self) -> Result<Aria2GlobalStat, RpcError> {
        let value = self.call("aria2.getGlobalStat", vec![]).await?;
        serde_json::from_value(value).map_err(|e| RpcError::Payload(e.to_string()))
    }

    pub async fn change_global_option(&self, options: Value) -> Result<(), RpcError> {
        self.call("aria2.changeGlobalOption", vec![options])
            .await
            .map(|_| ())
    }

    pub async fn wake_up(&self) -> Result<(), RpcError> {
        self.call("system.multicall", vec![]).await.map(|_| ())
    }

    /// Long-lived WebSocket notification stream (`aria2.onDownloadStart`,
    /// `onDownloadComplete`, `onDownloadError`, ...). Reconnects are the
    /// caller's job; Motrix's `PollingScheduler` backs this up with polling.
    pub async fn subscribe(
        &self,
    ) -> Result<tokio::sync::mpsc::Receiver<Aria2Notification>, RpcError> {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let endpoint = self.ws_endpoint.clone();
        let secret = self.secret.clone();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
        tokio::spawn(async move {
            let (stream, _) = match tokio_tungstenite::connect_async(&endpoint).await {
                Ok(pair) => pair,
                Err(error) => {
                    let _ = ready_tx.send(Err(error.to_string()));
                    return;
                }
            };
            let (mut sink, mut source) = stream.split();
            use futures_util::SinkExt;
            let request = json!({
                "jsonrpc": "2.0",
                "id": "rotrix-subscribe",
                "method": "system.listNotifications",
                "params": if secret.is_empty() { json!([]) } else { json!([format!("token:{secret}")]) },
            });
            if let Err(error) = sink
                .send(tokio_tungstenite::tungstenite::Message::Text(
                    request.to_string(),
                ))
                .await
            {
                let _ = ready_tx.send(Err(error.to_string()));
                return;
            }
            let _ = ready_tx.send(Ok(()));
            while let Some(message) = source.next().await {
                let Ok(message) = message else { break };
                let text = match message {
                    tokio_tungstenite::tungstenite::Message::Text(text) => text.to_string(),
                    tokio_tungstenite::tungstenite::Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let Some(method) = value.get("method").and_then(Value::as_str) else {
                    continue;
                };
                let gid = value
                    .get("params")
                    .and_then(|p| p.as_array())
                    .and_then(|a| a.first())
                    .and_then(|p| p.get("gid"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if tx
                    .send(Aria2Notification {
                        method: method.to_string(),
                        gid,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        match ready_rx.await {
            Ok(Ok(())) => Ok(rx),
            Ok(Err(error)) => Err(RpcError::Transport(error)),
            Err(_) => Err(RpcError::Transport("websocket task dropped".into())),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Aria2Notification {
    pub method: String,
    pub gid: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Aria2File {
    pub index: String,
    pub path: String,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub length: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub completed_length: u64,
    pub selected: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Aria2Status {
    pub gid: String,
    pub status: String,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub total_length: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub completed_length: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub upload_length: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub download_speed: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub upload_speed: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub connections: u64,
    pub error_message: Option<String>,
    pub error_code: Option<String>,
    pub dir: Option<String>,
    pub files: Vec<Aria2File>,
    pub info_hash: Option<String>,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub piece_length: u64,
}

impl Aria2Status {
    /// aria2 reports HTTP failures through `status == "error"` + `errorCode`;
    /// map that to the Rotrix task status vocabulary.
    pub fn is_error(&self) -> bool {
        self.status == "error"
    }

    pub fn first_file_name(&self) -> Option<String> {
        self.files
            .first()
            .and_then(|f| std::path::Path::new(&f.path).file_name())
            .map(|n| n.to_string_lossy().into_owned())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Aria2GlobalStat {
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub download_speed: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub upload_speed: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub num_active: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub num_waiting: u64,
    #[serde(deserialize_with = "de_u64_from_string_or_number")]
    pub num_stopped: u64,
}

fn de_u64_from_string_or_number<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    let value = Option::<Value>::deserialize(deserializer)?;
    match value {
        None | Some(Value::Null) => Ok(0),
        Some(Value::String(s)) => Ok(s.parse::<u64>().unwrap_or(0)),
        Some(Value::Number(n)) => Ok(n.as_u64().unwrap_or(0)),
        Some(other) => Err(D::Error::custom(format!(
            "expected byte count, got {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_decodes_string_byte_counts() {
        let raw = json!({
            "gid": "2089b05ecca3d829",
            "status": "active",
            "totalLength": "10485760",
            "completedLength": "5242880",
            "downloadSpeed": "1024",
            "uploadSpeed": "0",
            "connections": "8",
            "files": [{ "index": "1", "path": "/tmp/a.bin", "length": "10485760", "completedLength": "5242880" }],
            "pieceLength": "1048576"
        });
        let status: Aria2Status = serde_json::from_value(raw).unwrap();
        assert_eq!(status.total_length, 10_485_760);
        assert_eq!(status.completed_length, 5_242_880);
        assert_eq!(status.connections, 8);
        assert_eq!(status.first_file_name().as_deref(), Some("a.bin"));
        assert!(!status.is_error());
    }

    #[test]
    fn client_builds_token_prefixed_params() {
        let client = Aria2Client::new("127.0.0.1", 16800, "s3cret");
        let params = client.params(vec![json!("gid")]);
        assert_eq!(params[0], json!("token:s3cret"));
        assert_eq!(params[1], json!("gid"));
        assert_eq!(client.endpoint(), "http://127.0.0.1:16800/jsonrpc");

        let anon = Aria2Client::new("::1", 6800, "");
        assert_eq!(anon.params(vec![json!("gid")]).len(), 1);
        assert_eq!(anon.endpoint(), "http://[::1]:6800/jsonrpc");
    }
}
