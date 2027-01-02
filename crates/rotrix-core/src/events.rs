//! In-process event bus carrying RPC events to the server's WebSocket clients.

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct EventMessage {
    pub channel: String,
    pub payload: Value,
}

#[derive(Debug, Clone)]
pub struct EventBus {
    tx: tokio::sync::broadcast::Sender<EventMessage>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _rx) = tokio::sync::broadcast::channel(1024);
        Self { tx }
    }

    pub fn publish(&self, channel: impl Into<String>, payload: Value) {
        let message = EventMessage {
            channel: channel.into(),
            payload,
        };
        // No subscribers is normal (CLI, tests); ignore the error.
        let _ = self.tx.send(message);
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<EventMessage> {
        self.tx.subscribe()
    }

    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }
}
