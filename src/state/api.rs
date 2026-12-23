// IPC consumers read a bounded change stream. Never call another plugin under State's lock.
use super::*;
use serde_json::{Value, json};
use std::collections::VecDeque;

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    enabled: bool,
    allowed_plugins: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            allowed_plugins: vec!["pumpkiness".into()],
        }
    }
}

#[derive(Default)]
pub(super) struct Feed {
    pub players: HashMap<u32, String>,
    pub methods: HashMap<u32, &'static str>,
    ready: HashSet<u32>,
    history: VecDeque<Value>,
    sequence: u64,
    epoch: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    version: u8,
    op: String,
    uuid: Option<String>,
    epoch: Option<String>,
    after: Option<u64>,
}

impl State {
    pub(super) fn reset_feed(&mut self) {
        self.feed.history.clear();
        self.feed.epoch.clear();
    }
    pub(super) fn emit(&mut self, event: &str, uuid: Option<String>, entity: Option<u32>) {
        if !self.config.api.enabled || self.config.api.allowed_plugins.is_empty() {
            return;
        }
        let f = &mut self.feed;
        f.sequence += 1;
        if f.history.len() == 256 {
            f.history.pop_front();
        }
        f.history.push_back(json!({
            "sequence": f.sequence,
            "event": event,
            "uuid": uuid,
            "entity": entity,
            "method": entity.and_then(|id| f.methods.get(&id))
        }));
    }
    pub(super) fn player_event(&mut self, event: &str, id: u32) {
        if let Some(uuid) = self.feed.players.get(&id).cloned() {
            self.emit(event, Some(uuid), Some(id));
        }
    }
    pub fn ready(&mut self, id: u32) {
        if self.signed_in(id) && self.feed.players.contains_key(&id) && self.feed.ready.insert(id) {
            self.player_event("authenticated", id);
        }
    }
    pub(super) fn end_login(&mut self, id: u32) {
        if self.feed.ready.remove(&id) {
            self.player_event("logged_out", id);
        }
        self.feed.methods.remove(&id);
    }
    fn status(&self, uuid: &str) -> Value {
        let id = self
            .feed
            .players
            .iter()
            .find_map(|(&id, u)| (u == uuid).then_some(id));
        let account = self
            .accounts
            .values()
            .find(|a| a.uuid.as_deref() == Some(uuid));
        let registered = account.is_some();
        let authenticated = id.is_some_and(|i| self.feed.ready.contains(&i));
        let stage = match id {
            None => "offline",
            Some(_) if authenticated => "authenticated",
            Some(i) if self.signed_in(i) => "restoring",
            Some(i) if self.factors.pending.contains_key(&i) => {
                if self.factors.pending[&i].enroll {
                    "enrollment"
                } else {
                    "two_factor"
                }
            }
            Some(i) if self.verifying.contains(&i) => "verifying",
            Some(i) if self.waiting.get(&i).is_some_and(|(known, _)| *known) || registered => {
                "login"
            }
            _ => "registration",
        };
        json!({
            "uuid":uuid, "entity":id, "state":stage,
            "authenticated":authenticated, "registered":registered,
            "has_2fa":account.is_some_and(|a|a.factor.is_some()),
            "method":id.filter(|_|authenticated).and_then(|i|self.feed.methods.get(&i))
        })
    }
    pub fn api(&mut self, sender: &str, input: &[u8]) -> Result<Vec<u8>, String> {
        if sender.is_empty()
            || !self.config.api.enabled
            || !self.config.api.allowed_plugins.iter().any(|p| p == sender)
        {
            return Err("denied".into());
        }
        if input.len() > 2048 {
            return Err("invalid_request".into());
        }
        let q: Query = serde_json::from_slice(input).map_err(|_| "invalid_request")?;
        if q.version != 1 {
            return Err("unsupported_version".into());
        }
        let f = &mut self.feed;
        if f.epoch.is_empty() {
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|_| "unavailable")?;
            f.epoch = data_encoding::HEXLOWER.encode(&bytes);
        }
        let response = match q.op.as_str() {
            "capabilities" => {
                json!({"operations":["capabilities","status","online","subscribe","events"],"history":256})
            }
            "status" => {
                let uuid = q.uuid.ok_or("missing_uuid")?;
                if uuid.len() != 36
                    || !uuid.bytes().enumerate().all(|(i, c)| {
                        if matches!(i, 8 | 13 | 18 | 23) {
                            c == b'-'
                        } else {
                            c.is_ascii_hexdigit()
                        }
                    })
                {
                    return Err("invalid_uuid".into());
                }
                self.status(&uuid.to_ascii_lowercase())
            }
            "online" => {
                let online = f
                    .ready
                    .iter()
                    .filter_map(|id| f.players.get(id).map(|u| (u, *id)))
                    .collect::<HashMap<_, _>>();
                json!({"authenticated":online})
            }
            "subscribe" => json!({"epoch":f.epoch,"cursor":f.sequence}),
            "events" => {
                let after = q.after.ok_or("missing_cursor")?;
                if q.epoch.as_ref() != Some(&f.epoch)
                    || after > f.sequence
                    || f.sequence - after > f.history.len() as u64
                {
                    return Err("resync_required".into());
                }
                let offset = f.history.len() - (f.sequence - after) as usize;
                let events = f.history.range(offset..).collect::<Vec<_>>();
                json!({"epoch":f.epoch,"cursor":f.sequence,"events":events})
            }
            _ => return Err("unknown_operation".into()),
        };
        serde_json::to_vec(&json!({"version":1,"result":response}))
            .map_err(|_| "unavailable".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const UUID: &str = "12345678-1234-1234-1234-0123456789ab";
    fn request(s: &mut State, q: Value) -> Result<Value, String> {
        let result = s.api("pumpkiness", &serde_json::to_vec(&q).unwrap())?;
        let result: Value = serde_json::from_slice(&result).unwrap();
        assert_eq!(result["version"], 1);
        Ok(result["result"].clone())
    }
    #[test]
    fn consumer_contract() {
        let dir = std::env::temp_dir().join(format!("auth-api-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        assert_eq!(s.api("untrusted", b"{}").unwrap_err(), "denied");
        assert_eq!(
            request(&mut s, json!({"version":2,"op":"online"})).unwrap_err(),
            "unsupported_version"
        );
        assert!(request(&mut s, json!({"version":1,"op":"status","uuid":"bad"})).is_err());
        assert!(
            request(
                &mut s,
                json!({"version":1,"op":"status","uuid":UUID,"password":true})
            )
            .is_err()
        );
        assert_eq!(
            request(&mut s, json!({"version":1,"op":"capabilities"})).unwrap()["history"],
            256
        );
        let cursor = request(&mut s, json!({"version":1,"op":"subscribe"})).unwrap();
        let changes =
            json!({"version":1,"op":"events","after":cursor["cursor"],"epoch":cursor["epoch"]});
        let status = json!({"version":1,"op":"status","uuid":UUID});
        let now = Instant::now();
        let ip = Some("192.0.2.1".parse().unwrap());
        s.connect(1, "Alex", UUID, ip, now);
        assert_eq!(
            request(&mut s, status.clone()).unwrap()["state"],
            "registration"
        );
        s.authenticate(
            1,
            "Alex",
            UUID.into(),
            "register test-only-123 test-only-123",
            now,
        )
        .unwrap();
        assert_eq!(s.status(UUID)["state"], "restoring");
        s.ready(1);
        s.ready(1);
        assert_eq!(
            request(&mut s, json!({"version":1,"op":"online"})).unwrap()["authenticated"][UUID],
            1
        );
        assert_eq!(s.status(UUID)["method"], "registration");
        s.leave(1, "Alex", ip, now);
        assert_eq!(s.status(UUID)["state"], "offline");
        s.connect(2, "Alex", UUID, ip, now);
        s.ready(2);
        assert_eq!(s.status(UUID)["method"], "session");
        s.join(2, "Alex", now);
        assert!(
            s.authenticate(2, "Alex", UUID.into(), "login wrong", now)
                .is_err()
        );
        s.admin("forcelogin", "Alex", Some((2, UUID.into())), &[], now)
            .unwrap();
        s.ready(2);
        assert_eq!(s.status(UUID)["method"], "forced");
        let reply = request(&mut s, changes.clone()).unwrap();
        let events = reply["events"].as_array().unwrap();
        assert_eq!(
            events
                .iter()
                .map(|v| v["event"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "registered",
                "authenticated",
                "logged_out",
                "authenticated",
                "logged_out",
                "authentication_failed",
                "authenticated"
            ]
        );
        assert!(!reply.to_string().contains("test-only"));
        s.join(2, "Alex", now);
        s.challenge(2, "Alex", false, false, now);
        assert_eq!(s.status(UUID)["state"], "enrollment");
        assert_eq!(s.status(UUID)["authenticated"], false);
        for _ in 0..257 {
            s.player_event("authentication_failed", 2);
        }
        assert_eq!(request(&mut s, changes).unwrap_err(), "resync_required");
        let cur = request(&mut s, json!({"version":1,"op":"subscribe"})).unwrap();
        fs::write(
            dir.join("config.toml"),
            "[api]\nallowed_plugins=['pumpkiness','example']",
        )
        .unwrap();
        s.reload().unwrap();
        assert_eq!(
            request(
                &mut s,
                json!({"version":1,"op":"events","epoch":cur["epoch"],"after":cur["cursor"]})
            )
            .unwrap_err(),
            "resync_required"
        );
        s.config.api.enabled = false;
        assert_eq!(request(&mut s, status).unwrap_err(), "denied");
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }
}
