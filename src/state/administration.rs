use super::*;

#[derive(Default)]
pub(super) struct Activity {
    pub registrations: u64,
    pub logins: u64,
    pub failed: u64,
    pub restored: u64,
}

pub(super) struct Confirmation {
    key: String,
    salt: [u8; 16],
    forced: bool,
    pub until: Instant,
}

pub(super) fn timestamp() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%d %H:%M:%S UTC")
        .to_string()
}

impl State {
    pub fn countdown(&self, id: u32, now: Instant) -> Option<(bool, Duration, f32)> {
        if !self.config.timeouts.boss_bar {
            return None;
        }
        let (login, total) = *self.waiting.get(&id)?;
        let left = self.deadlines.get(&id)?.checked_duration_since(now)?;
        Some((login, left, (left.as_secs_f32() / total as f32).min(1.0)))
    }

    pub fn stats(&self, now: Instant) -> String {
        let (names, ips) = self.locks.counts(now);
        let login = self.waiting.values().filter(|(login, _)| *login).count();
        let tickets = self
            .reconnects
            .values()
            .filter(|ticket| ticket.expires > now)
            .count();
        let a = &self.activity;
        format!(
            "Registered accounts: {}\nAuthenticated players: {}\nAwaiting login: {login}\nAwaiting registration: {}\nReconnect sessions: {tickets}\nLocked accounts: {names}\nLocked addresses: {ips}\nSince startup\nPassword logins: {}\nFailed logins: {}\nNew registrations: {}\nRestored sessions: {}",
            self.accounts.len(),
            self.sessions.len(),
            self.waiting.len() - login,
            a.logins,
            a.failed,
            a.registrations,
            a.restored
        )
    }

    pub fn matching_accounts(&self, prefix: &str) -> Vec<String> {
        let prefix = prefix.to_lowercase();
        let mut names: Vec<_> = self
            .accounts
            .keys()
            .filter(|name| name.to_lowercase().starts_with(&prefix))
            .cloned()
            .collect();
        names.sort_unstable();
        names.truncate(100);
        names
    }

    pub fn info(&self, name: &str, online: Option<u32>, now: Instant) -> Result<String, String> {
        let key = self.lookup(name).ok_or("No account for that name.")?;
        let a = &self.accounts[key];
        let status = match online {
            None => "Offline",
            Some(id) if self.signed_in(id) => "Authenticated",
            _ => "Awaiting login",
        };
        let (failed, seconds) = self.locks.status(key, now);
        let ticket = self
            .reconnects
            .get(key)
            .filter(|t| t.expires > now)
            .map_or("None".into(), |t| {
                format!("{}s", (t.expires - now).as_secs_f64().ceil())
            });
        let mut lines = vec![
            format!("Player: {key}"),
            format!("UUID: {}", a.uuid.as_deref().unwrap_or("Unbound")),
            format!(
                "Registered: {}",
                a.registered.as_deref().unwrap_or("Unknown")
            ),
            format!(
                "Last password login: {}",
                a.last_login.as_deref().unwrap_or("Unknown")
            ),
            format!("Status: {status}"),
            if self.config.failed_logins.limit == 0 {
                "Failed attempts: Disabled".into()
            } else {
                format!(
                    "Failed attempts: {failed}/{}",
                    self.config.failed_logins.limit
                )
            },
            if seconds == 0 {
                "Account lockout: None".into()
            } else {
                format!("Account lockout: {seconds}s")
            },
            format!("Reconnect session: {ticket}"),
        ];
        for (label, ip) in [
            ("Registration IP", a.registration_ip),
            ("Last login IP", a.last_ip),
        ] {
            let value = if self.config.administration.show_ips {
                ip.map_or("Unknown".into(), |ip| ip.to_string())
            } else {
                "Hidden".into()
            };
            lines.push(format!("{label}: {value}"));
        }
        let shared = if let Some(ip) = a.registration_ip {
            let mut names: Vec<_> = self
                .accounts
                .iter()
                .filter(|(other, b)| *other != key && b.registration_ip == Some(ip))
                .map(|(n, _)| n.as_str())
                .collect();
            names.sort_unstable();
            if names.is_empty() {
                "None".into()
            } else {
                names.join(", ")
            }
        } else {
            "Unknown".into()
        };
        lines.push(format!("Other accounts on this registration IP: {shared}"));
        Ok(lines.join("\n"))
    }

    pub fn unlock(&mut self, target: &str, address: bool) -> Result<String, String> {
        if address {
            let ip = target
                .parse::<IpAddr>()
                .map_err(|_| "Specify a valid IP address.")?;
            self.locks.clear_ip(ip).map_err(|_| UNAVAILABLE)?;
            return Ok("Address unlocked.".into());
        }
        let key = self
            .lookup(target)
            .ok_or("No account for that name.")?
            .to_owned();
        self.locks.clear_account(&key).map_err(|_| UNAVAILABLE)?;
        self.retries.remove(&key);
        Ok(format!("{key}: Account unlocked."))
    }

    pub fn account_uuid(&self, name: &str) -> Option<&str> {
        self.accounts.get(self.lookup(name)?)?.uuid.as_deref()
    }

    // Console uses None. Player confirmations belong to this connection only.
    pub fn unregister(
        &mut self,
        actor: Option<u32>,
        name: &str,
        forced: bool,
        input: &str,
        now: Instant,
    ) -> Result<bool, String> {
        let key = self
            .lookup(name)
            .ok_or("No account for that name.")?
            .to_owned();
        if !forced
            && (!self.config.administration.allow_unregister
                || !actor.is_some_and(|id| self.signed_in(id)))
        {
            return Err("Self-unregistration is disabled or you are not signed in.".into());
        }
        let pending = self.confirmations.remove(&actor);
        if input == "confirm"
            && pending.is_some_and(|c| {
                c.forced == forced
                    && c.key == key
                    && c.salt == self.accounts[&key].salt
                    && c.until > now
            })
        {
            self.delete_account(&key)?;
            return Ok(true);
        }
        if forced {
            if !input.is_empty() {
                return Err("Use /pea forceunregister <player> first.".into());
            }
        } else {
            if input.is_empty() {
                return Err("Use /unregister <password>.".into());
            }
            self.throttle(&key, now, self.config.cooldowns.login_seconds)?;
            self.reserve(1)?;
            self.accounts[&key].verify(input)?;
            self.retries.remove(&key);
        }
        self.confirmations.insert(
            actor,
            Confirmation {
                key: key.clone(),
                salt: self.accounts[&key].salt,
                forced,
                until: now + Duration::from_secs(30),
            },
        );
        Ok(false)
    }

    fn delete_account(&mut self, key: &str) -> Result<(), String> {
        if !self.path.is_file() {
            return Err(UNAVAILABLE.into());
        }
        let account = self
            .accounts
            .remove(key)
            .ok_or("No account for that name.")?;
        let temp = self.path.with_extension("tmp");
        let marker = self.path.with_extension("initialized");
        // Set the marker first. A crash before rename leaves a populated file,
        // which repairs the marker on the next load.
        let write = || -> io::Result<()> {
            fs::write(&temp, serde_json::to_vec(&self.accounts)?)?;
            if self.accounts.is_empty() {
                fs::write(&marker, b"empty")?;
            }
            fs::rename(temp, &self.path)
        };
        if write().is_err() {
            if self.accounts.is_empty()
                && let Err(e) = fs::write(&marker, b"populated")
            {
                crate::log_error(&format!("Cannot restore database marker: {e}"));
            }
            self.accounts.insert(key.into(), account);
            return Err(UNAVAILABLE.into());
        }
        if let Some(id) = account.uuid {
            self.bound_ids.remove(&id);
        }
        self.folded_names = self.accounts.keys().map(|k| k.to_lowercase()).collect();
        self.reconnects.remove(key);
        self.retries.remove(key);
        self.confirmations.retain(|_, c| c.key != key);
        if let Err(e) = self.locks.clear_account(key) {
            crate::log_error(&format!("Cannot clear deleted account penalty: {e}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_info_hides_addresses_and_unlocks_are_independent() {
        let dir = std::env::temp_dir().join(format!("pea-info-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        let ip = "192.0.2.22".parse().unwrap();
        s.config.ip_limits.registrations = 3;
        for (id, name) in [(1, "Steve"), (2, "Alex")] {
            s.set_address(id, Some(ip));
            s.register(name, Some(id.to_string()), "test-only-123", Some(id))
                .unwrap();
        }
        let now = Instant::now();
        s.config.failed_logins.limit = 1;
        s.config.failed_logins.ip_limit = 1;
        assert!(
            s.authenticate(1, "Steve", "1".into(), "login incorrect", now)
                .is_err()
        );
        let info = s.info("Steve", None, now).unwrap();
        assert!(info.contains("Other accounts on this registration IP: Alex"));
        assert!(!info.contains("192.0.2.22"));
        assert!(s.stats(now).contains("Failed logins: 1"));
        assert_eq!(s.locks.counts(now), (1, 1));
        s.unlock("Steve", false).unwrap();
        assert_eq!(s.locks.counts(now), (0, 1));
        assert!(!s.retries.contains_key("Steve"));
        s.unlock("::ffff:192.0.2.22", true).unwrap();
        assert_eq!(s.locks.counts(now), (0, 0));
        s.config.administration.show_ips = true;
        s.authenticate(1, "Steve", "1".into(), "login test-only-123", now)
            .unwrap();
        let info = s.info("Steve", Some(1), now).unwrap();
        assert!(info.contains("Last login IP: 192.0.2.22"));
        assert!(info.contains("Status: Authenticated"));
        let s = State::load(dir.clone()).unwrap();
        assert!(s.accounts["Steve"].last_login.is_some());
        assert!(!s.info("Steve", None, now).unwrap().contains("192.0.2.22"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deletion_requires_matching_fresh_confirmation_and_releases_indexes() {
        let dir = std::env::temp_dir().join(format!("pea-delete-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        s.authenticate(
            1,
            "Steve",
            "id".into(),
            "register test-only-123 test-only-123",
            now,
        )
        .unwrap();
        s.leave(1, "Steve", Some("192.0.2.1".parse().unwrap()), now);
        assert!(!s.unregister(None, "Steve", true, "", now).unwrap());
        assert!(
            s.unregister(Some(2), "Steve", true, "confirm", now)
                .is_err()
        );
        assert!(
            s.unregister(
                None,
                "Steve",
                true,
                "confirm",
                now + Duration::from_secs(30)
            )
            .is_err()
        );
        assert!(!s.unregister(None, "Steve", true, "", now).unwrap());
        s.change("Steve", None, "test-only-456", now).unwrap();
        assert!(s.unregister(None, "Steve", true, "confirm", now).is_err());
        assert!(!s.unregister(None, "Steve", true, "", now).unwrap());
        assert!(s.unregister(None, "Steve", true, "confirm", now).unwrap());
        assert!(s.reconnects.is_empty());
        assert!(State::load(dir.clone()).unwrap().accounts.is_empty());
        s.register("steve", Some("id".into()), "test-only-789", None)
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
