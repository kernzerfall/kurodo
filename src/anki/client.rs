use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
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
        let body = json!({ "action": action, "version": API_VERSION, "params": params });
        let response: Response = match self.agent.post(&self.url).send_json(body) {
            Ok(response) => response.into_json().context("reading AnkiConnect's answer")?,
            Err(ureq::Error::Transport(err)) => bail!(
                "cannot reach AnkiConnect at {}. Is Anki running with the AnkiConnect add-on? ({err})",
                self.url
            ),
            Err(err) => bail!("AnkiConnect: {err}"),
        };
        if let Some(error) = response.error {
            bail!("AnkiConnect {action}: {error}");
        }
        serde_json::from_value(response.result).with_context(|| format!("decoding the result of {action}"))
    }

    /// Runs many actions in batches; fails on the first action that failed.
    pub fn multi(&self, actions: &[Action]) -> Result<()> {
        for batch in actions.chunks(BATCH) {
            let results: Vec<Value> = self.call("multi", json!({ "actions": batch }))?;
            for (action, result) in batch.iter().zip(results) {
                if let Some(error) = result.get("error").and_then(Value::as_str) {
                    return Err(anyhow!("AnkiConnect {}: {error}", action.action));
                }
            }
        }
        Ok(())
    }
}
