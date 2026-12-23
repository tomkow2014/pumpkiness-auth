use crate::config::FailedLogins;
use std::{
    collections::{HashMap, VecDeque},
    io,
    net::IpAddr,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub struct Budget(VecDeque<Instant>);

impl Budget {
    pub fn reserve(
        &mut self,
        limit: usize,
        count: usize,
        now: Instant,
    ) -> Result<(), &'static str> {
        if limit == 0 {
            return Ok(());
        }
        while self
            .0
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1))
        {
            self.0.pop_front();
        }
        if self.0.len() + count > limit {
            return Err("Authentication busy. Try again shortly.");
        }
        self.0.extend(std::iter::repeat_n(now, count));
        Ok(())
    }
}

pub struct Lockouts {
    store: crate::state::storage::Store,
    key: &'static str,
    // Use separate namespaces even if the server permits IP-like player names.
    active: HashMap<String, Instant>,
    pub(crate) failures: HashMap<String, (u32, Instant)>,
}

fn epoch() -> io::Result<Duration> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)
}

impl Lockouts {
    pub fn load(store: crate::state::storage::Store, key: &'static str) -> io::Result<Self> {
        let mut result = Self {
            store,
            key,
            active: HashMap::new(),
            failures: HashMap::new(),
        };
        let entries = result.store.entries(key).map_err(io::Error::other)?;
        if !entries.is_empty() {
            let count = entries.len();
            let wall = epoch()?;
            let now = Instant::now();
            for (key, millis) in entries {
                if let Some(left) = Duration::from_millis(millis).checked_sub(wall) {
                    result.active.insert(
                        key,
                        now.checked_add(left).ok_or(io::ErrorKind::InvalidData)?,
                    );
                }
            }
            if count != result.active.len() {
                result.save(now)?;
            }
        }
        Ok(result)
    }

    fn save(&self, now: Instant) -> io::Result<()> {
        let wall = epoch()?;
        let entries: HashMap<_, _> = self
            .active
            .iter()
            .filter(|(_, end)| **end > now)
            .map(|(key, end)| (key, (wall + (*end - now)).as_millis()))
            .collect();
        self.store
            .set_meta(self.key, &serde_json::to_string(&entries)?)
            .map_err(io::Error::other)
    }

    pub fn expire(&mut self, now: Instant) -> io::Result<()> {
        self.failures.retain(|_, (_, end)| *end > now);
        let before = self.active.len();
        self.active.retain(|_, end| *end > now);
        if self.active.len() != before {
            self.save(now)?;
        }
        Ok(())
    }

    pub fn clear_account(&mut self, name: &str) -> io::Result<()> {
        self.clear(format!("name:{name}"))
    }

    pub fn clear_ip(&mut self, ip: IpAddr) -> io::Result<()> {
        self.clear(format!("ip:{}", ip.to_canonical()))
    }

    pub fn penalized_addresses(&self, now: Instant) -> impl Iterator<Item = &str> {
        self.active
            .iter()
            .filter(move |(_, end)| **end > now)
            .map(|(key, _)| key)
            .chain(
                self.failures
                    .iter()
                    .filter(move |(_, (_, end))| *end > now)
                    .map(|(key, _)| key),
            )
            .filter_map(|key| key.strip_prefix("ip:"))
    }

    pub fn counts(&self, now: Instant) -> (usize, usize) {
        let mut counts = (0, 0);
        for (key, end) in &self.active {
            if *end > now {
                if key.starts_with("name:") {
                    counts.0 += 1;
                } else {
                    counts.1 += 1;
                }
            }
        }
        counts
    }

    pub fn status(&self, name: &str, now: Instant) -> (u32, u64) {
        let key = format!("name:{name}");
        let failures = self
            .failures
            .get(&key)
            .filter(|(_, end)| *end > now)
            .map_or(0, |v| v.0);
        let seconds = self.active.get(&key).map_or(0, |end| {
            end.saturating_duration_since(now).as_secs_f64().ceil() as u64
        });
        (failures, seconds)
    }

    fn clear(&mut self, key: String) -> io::Result<()> {
        self.failures.remove(&key);
        if self.active.remove(&key).is_some() {
            self.save(Instant::now())?;
        }
        Ok(())
    }

    pub fn check(&self, name: &str, ip: Option<IpAddr>, now: Instant) -> Result<(), String> {
        let account = self.active.get(&format!("name:{name}"));
        let address = ip.and_then(|ip| self.active.get(&format!("ip:{ip}")));
        if let Some(end) = account.max(address).filter(|end| **end > now) {
            return Err(format!(
                "Try again in {}s.",
                (*end - now).as_secs_f64().ceil() as u64
            ));
        }
        Ok(())
    }

    // Count only attempted verifications. A successful login must not erase
    // failures against other accounts from the same address.
    pub fn failed(
        &mut self,
        name: &str,
        ip: Option<IpAddr>,
        config: &FailedLogins,
        seconds: u32,
        now: Instant,
        error: String,
    ) -> (String, bool) {
        let mut kick = false;
        let mut message = error;
        let account = (format!("name:{name}"), config.limit);
        let address = ip.map(|ip| (format!("ip:{ip}"), config.ip_limit));
        for (key, limit) in std::iter::once(account).chain(address) {
            if limit == 0 {
                continue;
            }
            let (count, end) = self.failures.entry(key.clone()).or_insert((0, now));
            if *end <= now {
                *count = 0;
            }
            *end = now + Duration::from_secs(seconds.max(300).into());
            *count += 1;
            if *count >= limit {
                self.failures.remove(&key);
                self.active
                    .insert(key, now + Duration::from_secs(seconds.into()));
                kick = true;
            } else if key.starts_with("name:") {
                message.push_str(&format!(" Attempts remaining: {}.", limit - *count));
            }
        }
        if kick && let Err(e) = self.save(now) {
            crate::log_error(&format!("Cannot persist authentication lockouts: {e}"));
        }
        (message, kick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rolling_budget_rejects_without_spending() {
        let mut budget = Budget::default();
        let now = Instant::now();
        budget.reserve(2, 1, now).unwrap();
        assert!(budget.reserve(2, 2, now).is_err());
        budget.reserve(2, 1, now).unwrap();
        assert!(
            budget
                .reserve(2, 1, now + Duration::from_millis(999))
                .is_err()
        );
        budget.reserve(2, 2, now + Duration::from_secs(1)).unwrap();
        budget.reserve(0, 2, now).unwrap();
    }

    #[test]
    fn address_penalty_spans_accounts_and_expires_on_disk() {
        let dir = std::env::temp_dir().join(format!("pea-locks-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (path, _) = crate::state::storage::Store::load(&dir, &Default::default()).unwrap();
        let mut locks = Lockouts::load(path.clone(), "lockouts").unwrap();
        let cfg = FailedLogins {
            ip_limit: 2,
            limit: 0,
            ..Default::default()
        };
        let ip = Some("192.0.2.42".parse().unwrap());
        let now = Instant::now();
        assert!(!locks.failed("Alex", ip, &cfg, 60, now, String::new()).1);
        locks.clear_account("Alex").unwrap();
        assert!(locks.failed("Steve", ip, &cfg, 60, now, String::new()).1);
        let mut locks = Lockouts::load(path.clone(), "lockouts").unwrap();
        assert!(locks.check("Sam", ip, now).is_err());
        assert!(
            locks
                .check("Steve", Some("192.0.2.43".parse().unwrap()), now)
                .is_ok()
        );
        locks.expire(now + Duration::from_secs(61)).unwrap();
        assert!(Lockouts::load(path, "lockouts").unwrap().active.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
