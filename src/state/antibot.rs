use super::*;
use crate::config::{Antibot, ConnectionLimits};
use std::collections::VecDeque;

const MAX_IPS: usize = 4096;
const MAX_RECENT: usize = 65536;
const BLOCKED: &str = "Too many connection attempts from this IP address. Try again later.";
const FULL: &str = "Too many players waiting to sign in from this IP address.";
pub(super) const CLOSED: &str = "Registration is closed. Contact staff to get an account.";
const RESTRICTED: &str = "Registration is temporarily closed during attack mode. Try again later.";

#[derive(Default)]
struct Attempts {
    recent: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

fn trim(times: &mut VecDeque<Instant>, now: Instant, window: u64) {
    while times
        .front()
        .is_some_and(|t| now.duration_since(*t).as_secs() >= window)
    {
        times.pop_front();
    }
}

impl Attempts {
    fn expire(&mut self, now: Instant, c: &ConnectionLimits) {
        trim(&mut self.recent, now, c.window_seconds);
        self.blocked_until = self.blocked_until.filter(|end| *end > now);
    }
}

struct Attack {
    until: Instant,
    source: &'static str,
}

#[derive(Default)]
pub(super) struct Shield {
    ips: HashMap<IpAddr, Attempts>,
    recent: VecDeque<Instant>,
    since_spike: usize,
    attack: Option<Attack>,
    rejected: u64,
    notices: VecDeque<String>,
}

impl Shield {
    pub(super) fn reconfigure(&mut self, old: &Config, new: &Config) {
        if old.connection_limits != new.connection_limits {
            self.ips.clear();
        }
        if old.antibot.enabled != new.antibot.enabled
            || old.antibot.window_seconds != new.antibot.window_seconds
            || old.antibot.activation_threshold != new.antibot.activation_threshold
        {
            self.recent.clear();
            self.since_spike = 0;
        }
    }

    fn notice(&mut self, a: &Antibot, message: String) {
        if a.notify_staff {
            if self.notices.len() == 8 {
                self.notices.pop_front();
            }
            self.notices.push_back(message);
        }
    }

    fn stop(&mut self, a: &Antibot) {
        self.attack = None;
        self.since_spike = 0;
        self.notice(a, "Attack mode ended.".into());
    }

    fn expire(&mut self, a: &Antibot, now: Instant) {
        trim(&mut self.recent, now, a.window_seconds);
        if self.attack.as_ref().is_some_and(|m| m.until <= now) {
            self.stop(a);
        }
    }

    pub(super) fn prune(&mut self, c: &Config, now: Instant) {
        self.expire(&c.antibot, now);
        self.ips.retain(|_, attempts| {
            attempts.expire(now, &c.connection_limits);
            attempts.blocked_until.is_some() || !attempts.recent.is_empty()
        });
    }

    fn start(&mut self, a: &Antibot, now: Instant, seconds: u64, source: &'static str) {
        self.since_spike = 0;
        let until = now + Duration::from_secs(seconds);
        if let Some(mode) = &mut self.attack {
            mode.until = mode.until.max(until);
        } else {
            self.attack = Some(Attack { until, source });
            self.notice(a, format!("Attack mode started ({source}) for {seconds}s."));
        }
    }

    fn record(&mut self, c: &Config, ip: Option<IpAddr>, now: Instant) -> Result<(), &'static str> {
        let limits = &c.connection_limits;
        if limits.enabled {
            let ip = ip.ok_or("Cannot determine your IP address.")?;
            if self.ips.len() >= MAX_IPS && !self.ips.contains_key(&ip) {
                return Err("Too many connections. Try again later.");
            }
            let entry = self.ips.entry(ip).or_default();
            entry.expire(now, limits);
            if entry.blocked_until.is_some() {
                return Err(BLOCKED);
            }
            if entry.recent.len() >= limits.connections_per_ip {
                entry.recent.clear();
                entry.blocked_until = Some(now + Duration::from_secs(limits.block_seconds));
                return Err(BLOCKED);
            }
            entry.recent.push_back(now);
        }
        let a = &c.antibot;
        self.expire(a, now);
        if self.recent.len() == MAX_RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(now);
        // Require a fresh threshold's worth of attempts for each extension.
        self.since_spike = (self.since_spike + 1).min(self.recent.len());
        if a.enabled && self.since_spike >= a.activation_threshold {
            self.start(a, now, a.duration_seconds, "automatic");
        }
        Ok(())
    }
}

impl State {
    pub fn notices(&mut self) -> VecDeque<String> {
        std::mem::take(&mut self.shield.notices)
    }

    fn restricted(&mut self, now: Instant) -> bool {
        self.shield.expire(&self.config.antibot, now);
        self.shield.attack.is_some() && self.config.antibot.restrict_registration
    }

    pub(super) fn registration_allowed(&mut self, now: Instant) -> Result<(), String> {
        if !self.config.registration.enabled {
            return Err(CLOSED.into());
        }
        if self.restricted(now) {
            return Err(RESTRICTED.into());
        }
        Ok(())
    }

    fn waiting_full(&self, ip: Option<IpAddr>, exclude: Option<u32>) -> bool {
        let limit = self.config.ip_limits.unauthenticated;
        limit > 0
            && (ip.is_none()
                || self
                    .waiting
                    .keys()
                    .filter(|id| Some(**id) != exclude && self.addresses.get(id) == ip.as_ref())
                    .take(limit)
                    .count()
                    >= limit)
    }

    pub fn pre_login(
        &mut self,
        name: &str,
        uuid: &str,
        ip: Option<IpAddr>,
        now: Instant,
    ) -> Result<(), &'static str> {
        let active = self.shield.attack.as_ref().is_some_and(|a| a.until > now);
        let result = self.shield.record(&self.config, ip, now).and_then(|()| {
            if !self.config.registration.enabled && self.lookup(name).is_none() {
                return Err(CLOSED);
            }
            if self.restricted(now) && self.lookup(name).is_none() {
                return Err(RESTRICTED);
            }
            if self.waiting_full(ip, None)
                && !(self
                    .reconnects
                    .get(name)
                    .is_some_and(|t| t.expires > now && Some(t.ip) == ip)
                    && self.accounts.get(name).and_then(|a| a.uuid.as_deref()) == Some(uuid))
            {
                return Err(FULL);
            }
            Ok(())
        });
        if !active && self.shield.attack.as_ref().is_some_and(|a| a.until > now) {
            self.record(super::Event::AutomaticAttack, None, None, None);
        }
        if result.is_err() {
            self.shield.rejected += 1;
        }
        result
    }

    // Concurrent handshakes may pass the initial check together. At join we also
    // know whether the session ticket was actually accepted by the login policy.
    pub fn join_rejection(&mut self, id: u32, name: &str, now: Instant) -> Option<&'static str> {
        if !self.waiting.contains_key(&id) {
            return None;
        }
        let reason = if !self.config.registration.enabled && self.lookup(name).is_none() {
            CLOSED
        } else if self.restricted(now) && self.lookup(name).is_none() {
            RESTRICTED
        } else if self.waiting_full(self.addresses.get(&id).copied(), Some(id)) {
            FULL
        } else {
            return self
                .issue_captcha(id, self.shield.attack.is_some(), now)
                .err();
        };
        self.shield.rejected += 1;
        Some(reason)
    }

    pub fn blocked_ips(&self, now: Instant) -> Vec<String> {
        if !self.config.administration.show_ips {
            return Vec::new();
        }
        self.shield
            .ips
            .iter()
            .filter(|(_, v)| v.blocked_until.is_some_and(|until| until > now))
            .map(|(ip, _)| ip.to_string())
            .take(100)
            .collect()
    }

    fn set_automatic(&mut self, enabled: bool) -> io::Result<()> {
        let path = self.path.with_file_name("config.toml");
        let mut doc = fs::read_to_string(&path)?
            .parse::<toml_edit::DocumentMut>()
            .map_err(io::Error::other)?;
        let inline = doc
            .get("antibot")
            .is_some_and(|item| item.is_inline_table());
        let section = doc
            .entry("antibot")
            .or_insert(toml_edit::Item::Table(Default::default()))
            .as_table_like_mut()
            .ok_or_else(|| io::Error::other("Invalid antibot table"))?;
        let mut value = toml_edit::Value::from(enabled);
        if let Some(old) = section.get("enabled").and_then(|i| i.as_value()) {
            *value.decor_mut() = old.decor().clone();
        } else if !inline {
            value
                .decor_mut()
                .set_suffix("  # Enable automatic protection");
        }
        section.insert("enabled", toml_edit::Item::Value(value));
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, doc.to_string())?;
        if let Err(error) = Config::load(&tmp).and_then(|_| fs::rename(&tmp, &path)) {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        if self.config.antibot.enabled != enabled {
            self.shield.since_spike = 0;
            self.shield.recent.clear();
            self.config.antibot.enabled = enabled;
        }
        self.config.checkpoint(&path)?;
        Ok(())
    }

    pub fn antibot(&mut self, input: &str, now: Instant) -> Result<String, String> {
        self.shield.prune(&self.config, now);
        let a = &self.config.antibot;
        let remaining = |m: &Attack| m.until.duration_since(now).as_secs_f64().ceil() as u64;
        match input.split_whitespace().collect::<Vec<_>>().as_slice() {
            [] => {
                let auto = if a.enabled { "enabled" } else { "disabled" };
                let mode = self.shield.attack.as_ref().map_or("inactive".into(), |m| {
                    format!("active ({}, {}s remaining)", m.source, remaining(m))
                });
                let registration = if !self.config.registration.enabled {
                    "closed"
                } else if self.shield.attack.is_some() && a.restrict_registration {
                    "restricted"
                } else {
                    "open"
                };
                let blocked = self
                    .shield
                    .ips
                    .values()
                    .filter(|v| v.blocked_until.is_some())
                    .count();
                Ok(format!(
                    "Automatic protection: {auto}\nAttack mode: {mode}\nConnections: {}/{} in {}s\nBlocked IPs: {blocked}\nRejected connections: {}\nRegistration: {registration}\nCAPTCHAs pending: {}",
                    self.shield.recent.len(),
                    a.activation_threshold,
                    a.window_seconds,
                    self.shield.rejected,
                    self.captchas.len()
                ))
            }
            [op @ ("enable" | "disable")] => {
                self.set_automatic(*op == "enable")
                    .map_err(|e| format!("Cannot save automatic protection setting: {e}"))?;
                let mut result = format!("Automatic protection {op}d.");
                if *op == "disable"
                    && let Some(m) = &self.shield.attack
                {
                    result.push_str(&format!(
                        " Attack mode is still active for {}s. Use /pea antibot attack stop to end it now.",
                        remaining(m)
                    ));
                }
                Ok(result)
            }
            ["attack", "start", rest @ ..] => {
                let seconds = match rest {
                    [] => a.duration_seconds,
                    [s] => s
                        .parse()
                        .ok()
                        .filter(|s| (1..=86400).contains(s))
                        .ok_or("Duration must be 1–86400 seconds.")?,
                    _ => return Err("Usage: /pea antibot attack start [seconds]".into()),
                };
                if self.shield.attack.is_some() {
                    return Err("Attack mode is already active.".into());
                }
                self.shield.start(a, now, seconds, "manual");
                Ok(format!("Attack mode started for {seconds}s."))
            }
            ["attack", "stop"] => {
                if self.shield.attack.is_none() {
                    return Err("Attack mode is already inactive.".into());
                }
                self.shield.stop(a);
                Ok("Attack mode stopped.".into())
            }
            ["attack", "stop", ..] => Err("Usage: /pea antibot attack stop".into()),
            ["attack", ..] => Err("Usage: /pea antibot attack <start [seconds]|stop>".into()),
            ["unblock", ip] => {
                let ip = ip
                    .parse::<IpAddr>()
                    .map_err(|_| "Invalid IP address.")?
                    .to_canonical();
                if !self
                    .shield
                    .ips
                    .get(&ip)
                    .is_some_and(|v| v.blocked_until.is_some())
                {
                    return Err("That IP address is not blocked.".into());
                }
                self.shield.ips.remove(&ip);
                Ok("Connection block removed.".into())
            }
            [op @ ("unblock" | "enable" | "disable"), ..] => Err(format!(
                "Usage: /pea antibot {op}{}",
                if *op == "unblock" { " <ip>" } else { "" }
            )),
            _ => Err("Usage: /pea antibot [enable|disable|attack|unblock]".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u32) -> Option<IpAddr> {
        Some(IpAddr::V4((0x0a000001 + n).into()))
    }

    #[test]
    fn distributed_spikes_extend_once_per_threshold_and_expire() {
        let mut c = Config::default();
        c.antibot.enabled = true;
        c.connection_limits.enabled = true;
        let mut shield = Shield::default();
        let now = Instant::now();
        let at = |n| now + Duration::from_secs(n);
        for i in 0..19 {
            shield.record(&c, ip(i), now).unwrap();
        }
        assert!(shield.attack.is_none());
        // A normal burst outside the rolling window no longer contributes.
        shield.record(&c, ip(19), at(10)).unwrap();
        assert!(shield.attack.is_none());
        for i in 20..39 {
            shield.record(&c, ip(i), at(11)).unwrap();
        }
        assert_eq!(shield.attack.as_ref().unwrap().until, at(131));
        for i in 0..19 {
            shield.record(&c, ip(i), at(14)).unwrap();
        }
        assert_eq!(shield.attack.as_ref().unwrap().until, at(131));
        shield.record(&c, ip(19), at(15)).unwrap();
        assert_eq!(shield.attack.as_ref().unwrap().until, at(135));
        assert_eq!(shield.notices.len(), 1);
        shield.prune(&c, at(135));
        assert!(shield.attack.is_none() && shield.ips.is_empty());
        assert_eq!(shield.notices.len(), 2);
    }

    #[test]
    fn blocked_retries_do_not_extend_or_trigger_an_attack() {
        let mut c = Config::default();
        c.connection_limits.enabled = true;
        c.antibot.enabled = true;
        let now = Instant::now();
        let mut shield = Shield::default();
        for _ in 0..5 {
            shield.record(&c, ip(0), now).unwrap();
        }
        for i in 0..60 {
            assert_eq!(
                shield.record(&c, ip(0), now + Duration::from_secs(i)),
                Err(BLOCKED)
            );
        }
        assert!(shield.attack.is_none());
        shield
            .record(&c, ip(0), now + Duration::from_secs(60))
            .unwrap();
        assert_eq!(shield.recent.len(), 1);
        assert_eq!(crate::parse_ip("[::ffff:10.0.0.1]:1234"), ip(0));
        assert_eq!(
            crate::parse_ip("[2001:db8::2]:443"),
            crate::parse_ip("2001:db8::2")
        );
    }

    #[test]
    fn flood_state_is_bounded_and_reclaimed() {
        let mut c = Config::default();
        let now = Instant::now();
        let mut shield = Shield::default();
        for i in 0..100_000 {
            shield.record(&c, ip(i), now).unwrap();
        }
        assert_eq!(shield.recent.len(), MAX_RECENT);
        assert!(shield.ips.is_empty() && shield.attack.is_none());
        c.connection_limits.enabled = true;
        for i in 0..100_000 {
            assert_eq!(
                shield.record(&c, ip(i), now).is_ok(),
                (i as usize) < MAX_IPS
            );
        }
        assert_eq!(shield.ips.len(), MAX_IPS);
        shield.prune(&c, now + Duration::from_secs(10));
        assert!(shield.ips.is_empty() && shield.recent.is_empty());
    }

    #[test]
    fn controls_preserve_config_and_handle_overlapping_joins() {
        let dir = std::env::temp_dir().join(format!("pea-antibot-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut state = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        let original = fs::read_to_string(&path).unwrap();
        assert!(!state.config.antibot.enabled);
        state.antibot("enable", now).unwrap();
        assert!(Config::load(&path).unwrap().antibot.enabled);
        state.antibot("disable", now).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(state.antibot("attack start 0", now).is_err());
        state.antibot("attack start", now).unwrap();
        assert!(
            state
                .antibot("disable", now)
                .unwrap()
                .contains("still active for 120s")
        );
        assert_eq!(state.pre_login("A", "a", ip(1), now), Err(RESTRICTED));
        fs::write(
            &path,
            "antibot = { restrict_registration = false }\n[ip_limits]\nunauthenticated = 1\n",
        )
        .unwrap();
        state.antibot("enable", now).unwrap();
        state.reload().unwrap();
        assert!(state.config.antibot.enabled);
        assert!(state.shield.attack.is_some());
        state.pre_login("A", "a", ip(1), now).unwrap();
        state.pre_login("B", "b", ip(1), now).unwrap();
        for (id, name) in [(1, "A"), (2, "B")] {
            state.set_address(id, ip(1));
            state.connect(id, name, name, ip(1), now);
            assert_eq!(
                state.join_rejection(id, name, now),
                (id == 2).then_some(FULL)
            );
        }
        assert!(state.pre_login("C", "c", ip(2), now).is_ok());
        fs::write(&path, "[antibot]\nwindow_seconds = 0").unwrap();
        assert!(state.antibot("disable", now).is_err());
        assert!(state.config.antibot.enabled);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[antibot]\nwindow_seconds = 0"
        );
        drop(state);
        fs::remove_dir_all(dir).unwrap();
    }
}
