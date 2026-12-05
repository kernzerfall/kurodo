use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const API_VERSION: u32 = 6;
/// Actions per `multi` request.
const BATCH: usize = 200;

pub struct AnkiConnect {
    url: String,
    agent: ureq::Agent,
}

/// One action for [`AnkiConnect::multi`].
#[derive(Debug, Clone, Serialize)]
pub struct Action {
    pub action: &'static str,
    pub params: Value,
}

/// Talking to AnkiConnect failed, or AnkiConnect refused an action.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnkiError {
    /// No connection, e.g. Anki isn't running.
    #[error("cannot reach AnkiConnect at {url}. Is Anki running with the AnkiConnect add-on? ({reason})")]
    Unreachable { url: String, reason: String },
    /// An HTTP error status.
    #[error("AnkiConnect: {0}")]
    Http(String),
    #[error("reading AnkiConnect's answer")]
    ReadAnswer(#[source] std::io::Error),
    /// AnkiConnect ran the action and reported an error.
    #[error("AnkiConnect {action}: {message}")]
    Action { action: String, message: String },
    /// The result didn't have the expected shape.
    #[error("decoding the result of {action}")]
    Decode {
        action: String,
        #[source]
        source: serde_json::Error,
    },
}

pub type Result<T> = std::result::Result<T, AnkiError>;

#[derive(Deserialize)]
struct Response {
    result: Value,
    error: Option<String>,
}

impl AnkiConnect {
    pub fn new(url: &str) -> Self {
        // No proxy: AnkiConnect listens on localhost.
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(120)).build();
        Self { url: url.to_owned(), agent }
    }

    /// Runs one action and decodes its result.
    pub fn call<T: DeserializeOwned>(&self, action: &str, params: Value) -> Result<T> {
        log::debug!("AnkiConnect {action}");
        let body = json!({ "action": action, "version": API_VERSION, "params": params });
        let response: Response = match self.agent.post(&self.url).send_json(body) {
            Ok(response) => response.into_json().map_err(AnkiError::ReadAnswer)?,
            Err(ureq::Error::Transport(err)) => {
                return Err(AnkiError::Unreachable { url: self.url.clone(), reason: err.to_string() });
            }
            Err(err) => return Err(AnkiError::Http(err.to_string())),
        };
        if let Some(message) = response.error {
            return Err(AnkiError::Action { action: action.to_owned(), message });
        }
        serde_json::from_value(response.result)
            .map_err(|source| AnkiError::Decode { action: action.to_owned(), source })
    }

    /// Runs many actions in batches; fails on the first action that failed.
    pub fn multi(&self, actions: &[Action]) -> Result<()> {
        for batch in actions.chunks(BATCH) {
            let results: Vec<Value> = self.call("multi", json!({ "actions": batch }))?;
            for (action, result) in batch.iter().zip(results) {
                if let Some(error) = result.get("error").and_then(Value::as_str) {
                    return Err(AnkiError::Action {
                        action: action.action.to_owned(),
                        message: error.to_owned(),
                    });
                }
            }
        }
        Ok(())
    }
}
