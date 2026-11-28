//! Home Assistant REST client, run on a worker thread so the UI never blocks.

use crate::config::Config;
use serde::Deserialize;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// Give Home Assistant a moment to apply a service call before re-reading states.
const SETTLE_DELAY: Duration = Duration::from_millis(300);

pub struct Entity {
    pub id: String,
    pub name: String,
    pub state: String,
}

pub enum Cmd {
    Refresh,
    /// Toggle / trigger the entity with this id.
    Activate(String),
}

pub enum Update {
    States(Vec<Entity>),
    Error(String),
}

#[derive(Deserialize)]
struct RawState {
    entity_id: String,
    state: String,
    #[serde(default)]
    attributes: RawAttributes,
}

#[derive(Deserialize, Default)]
struct RawAttributes {
    friendly_name: Option<String>,
}

struct Client {
    agent: ureq::Agent,
    base: String,
    auth: String,
    domains: Vec<String>,
}

fn domain_of(entity_id: &str) -> &str {
    entity_id.split('.').next().unwrap_or("")
}

fn describe(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(401, _) => "Unauthorized - check the token in config.json".into(),
        ureq::Error::Status(code, _) => format!("Home Assistant returned HTTP {code}"),
        ureq::Error::Transport(t) => format!("Cannot reach Home Assistant: {t}"),
    }
}

impl Client {
    fn states(&self) -> Result<Vec<Entity>, String> {
        let raw: Vec<RawState> = self
            .agent
            .get(&format!("{}/api/states", self.base))
            .set("Authorization", &self.auth)
            .call()
            .map_err(describe)?
            .into_json()
            .map_err(|e| format!("Bad response from Home Assistant: {e}"))?;

        let rank = |id: &str| self.domains.iter().position(|d| d == domain_of(id));
        let mut entities: Vec<(usize, Entity)> = raw
            .into_iter()
            .filter_map(|s| {
                let rank = rank(&s.entity_id)?;
                let name = s.attributes.friendly_name.unwrap_or_else(|| s.entity_id.clone());
                Some((rank, Entity { id: s.entity_id, name, state: s.state }))
            })
            .collect();
        entities.sort_by(|(ra, a), (rb, b)| {
            ra.cmp(rb).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entities.into_iter().map(|(_, e)| e).collect())
    }

    fn activate(&self, entity_id: &str) -> Result<(), String> {
        let (domain, service) = match domain_of(entity_id) {
            "scene" | "script" => ("homeassistant", "turn_on"),
            d @ ("button" | "input_button") => (d, "press"),
            _ => ("homeassistant", "toggle"),
        };
        self.agent
            .post(&format!("{}/api/services/{domain}/{service}", self.base))
            .set("Authorization", &self.auth)
            .send_json(ureq::json!({ "entity_id": entity_id }))
            .map_err(describe)?;
        Ok(())
    }
}

/// Starts the worker. It fetches states immediately, then on every command
/// and every `POLL_INTERVAL`, and exits when either channel end is dropped.
pub fn spawn(cfg: Config) -> (Sender<Cmd>, Receiver<Update>) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (update_tx, update_rx) = mpsc::channel();

    thread::spawn(move || {
        let client = Client {
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(10))
                .build(),
            base: cfg.url.trim_end_matches('/').to_owned(),
            auth: format!("Bearer {}", cfg.token),
            domains: cfg.domains,
        };

        let mut cmd = Cmd::Refresh;
        loop {
            let result = match &cmd {
                Cmd::Refresh => client.states(),
                Cmd::Activate(id) => client.activate(id).and_then(|()| {
                    thread::sleep(SETTLE_DELAY);
                    client.states()
                }),
            };
            let update = result.map_or_else(Update::Error, Update::States);
            if update_tx.send(update).is_err() {
                break;
            }
            cmd = match cmd_rx.recv_timeout(POLL_INTERVAL) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                Err(RecvTimeoutError::Disconnected) => break,
            };
        }
    });

    (cmd_tx, update_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs `tools/mock_ha.py` running on 127.0.0.1:8123:
    /// `cargo test -- --ignored`
    #[test]
    #[ignore = "needs tools/mock_ha.py"]
    fn activate_toggles_entity() {
        let cfg: Config =
            serde_json::from_str(r#"{"url": "http://127.0.0.1:8123/", "token": "x"}"#).unwrap();
        let (tx, rx) = spawn(cfg);
        let state_of = |update: Update| match update {
            Update::States(list) => {
                list.into_iter().find(|e| e.id == "light.kitchen").unwrap().state
            }
            Update::Error(e) => panic!("{e}"),
        };

        let before = state_of(rx.recv().unwrap());
        tx.send(Cmd::Activate("light.kitchen".into())).unwrap();
        let after = state_of(rx.recv().unwrap());
        assert_ne!(before, after);
    }
}
