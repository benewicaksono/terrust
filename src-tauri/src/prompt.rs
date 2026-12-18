//! Questions the backend needs a person to answer mid-connection:
//! host key confirmation, a password that wasn't saved, a key passphrase.

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;

/// A question waiting for its answer.
type Waiting = (PromptRequest, oneshot::Sender<Option<String>>);

#[derive(Default)]
pub struct Prompts {
    pending: Mutex<HashMap<String, Waiting>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    pub id: String,
    /// "hostkey" | "hostkey-changed" | "password" | "passphrase"
    pub kind: String,
    pub title: String,
    pub message: String,
    pub detail: String,
}

impl Prompts {
    pub fn answer(&self, id: &str, value: Option<String>) {
        if let Some((_, tx)) = self.pending.lock().remove(id) {
            let _ = tx.send(value);
        }
    }

    pub fn pending(&self) -> Vec<PromptRequest> {
        self.pending
            .lock()
            .values()
            .map(|(r, _)| r.clone())
            .collect()
    }
}

/// Ask every open window; the first answer wins. `None` means dismissed.
pub async fn ask(
    app: &AppHandle,
    kind: &str,
    title: &str,
    message: &str,
    detail: &str,
) -> Option<String> {
    let prompts = app.state::<Prompts>();
    let req = PromptRequest {
        id: uuid::Uuid::new_v4().to_string(),
        kind: kind.into(),
        title: title.into(),
        message: message.into(),
        detail: detail.into(),
    };
    let (tx, rx) = oneshot::channel();
    prompts
        .pending
        .lock()
        .insert(req.id.clone(), (req.clone(), tx));
    let _ = app.emit("prompt", &req);

    let answer = tokio::time::timeout(Duration::from_secs(300), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten();
    prompts.pending.lock().remove(&req.id);
    let _ = app.emit("prompt:done", &req.id);
    answer
}
