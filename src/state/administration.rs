use super::hashing::Step;
use super::*;

#[derive(Default)]
pub(super) struct Activity {
    pub registrations: u64,
    pub logins: u64,
    pub failed: u64,
    pub restored: u64,
}

pub(super) struct Confirmation {
    pub(super) key: String,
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
        if let Some(until) = self.visuals.maps.get(&id) {
            let end = self
                .deadlines
                .get(&id)
                .map_or(until, |deadline| deadline.min(until));
            let left = end.checked_duration_since(now)?;
            return Some((
                false,
                left,
                (left.as_secs_f32() / crate::dialogs::SCAN_SECONDS as f32).min(1.0),
            ));
        }
        let (login, total) = *self.waiting.get(&id)?;
        let left = self.deadlines.get(&id)?.checked_duration_since(now)?;
        Some((login, left, (left.as_secs_f32() / total as f32).min(1.0)))
    }

    pub fn stats(&self, now: Instant) -> String {
        let (names, ips) = self.locks.counts(now);
        let pending = self.factors.pending.len();
        let login = self
            .waiting
            .values()
            .filter(|(login, _)| *login)
            .count()
            .saturating_sub(pending);
        let tickets = self
            .reconnects
            .values()
            .filter(|ticket| ticket.expires > now)
            .count();
        let a = &self.activity;
        let warning = if self.recovered {
            "WARNING: Using config.last-good.toml. Fix config.toml and run /pea reload.\n"
        } else {
            ""
        };
        format!(
            "{warning}Registered accounts: {}\nAuthenticated players: {}\nAwaiting login: {login}\nAwaiting registration: {}\nReconnect sessions: {tickets}\nLocked accounts: {names}\nLocked addresses: {ips}\nSince startup\nPassword logins: {}\nFailed logins: {}\nNew registrations: {}\nRestored sessions: {}\nAccounts with 2FA: {}\nAwaiting 2FA: {pending}\nPending enrollments: {}\n2FA lockouts: {}\nRecovery codes used: {}",
            self.accounts.len(),
            self.sessions.len(),
            self.waiting.len() - login - pending,
            a.logins,
            a.failed,
            a.registrations,
            a.restored,
            self.accounts
                .values()
                .filter(|a| a.factor.is_some())
                .count(),
            self.factors.setups.len(),
            self.factors.locks.counts(now).0,
            self.factors.recovered
        )
    }

    pub fn suggestions(
        &self,
        verb: &str,
        prefix: &str,
        online: &[(u32, String)],
        now: Instant,
    ) -> Vec<String> {
        let prefix = prefix.to_lowercase();
        let mut names = Vec::new();
        let mut add = |name: &str| {
            if name.to_lowercase().starts_with(&prefix) {
                names.push(name.to_owned());
            }
        };
        match verb {
            "reset2fa"
            | "require2fa"
            | "unrequire2fa"
            | "info"
            | "audit"
            | "history"
            | "unlock"
            | "forceunregister"
            | "forcechangepassword" => {
                for name in self.accounts.keys() {
                    add(name);
                }
            }
            "forceregister" | "forcelogin" | "forcelogout" => {
                for (entity, name) in online {
                    let valid = match verb {
                        "forceregister" => self.lookup(name).is_none() && !self.case_taken(name),
                        "forcelogin" => self.lookup(name).is_some() && !self.signed_in(*entity),
                        _ => self.signed_in(*entity),
                    };
                    if valid {
                        add(name);
                    }
                }
                if verb == "forcelogout" {
                    for (name, ticket) in &self.reconnects {
                        if ticket.expires > now {
                            add(name);
                        }
                    }
                }
            }
            "unlockip" if self.config.administration.show_ips => {
                for address in self.locks.penalized_addresses(now) {
                    add(address);
                }
            }
            _ => {}
        }
        names.sort_unstable();
        names.dedup();
        names.truncate(100);
        names
    }

    pub fn info(
        &self,
        name: &str,
        online: Option<u32>,
        now: Instant,
    ) -> Result<(String, Vec<String>), String> {
        let key = self.lookup(name).ok_or("No account for that name.")?;
        let a = &self.accounts[key];
        let status = match online {
            None => "Offline",
            Some(id) if self.signed_in(id) => "Authenticated",
            Some(id) if self.factors.pending.contains_key(&id) => "Awaiting 2FA",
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
        lines.push(self.factor_info(key, online, now));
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
        let mut shared = Vec::new();
        if let Some(ip) = a.registration_ip {
            shared.extend(
                self.accounts
                    .iter()
                    .filter(|(other, b)| *other != key && b.registration_ip == Some(ip))
                    .map(|(name, _)| name.clone()),
            );
            shared.sort_unstable();
        }
        if shared.is_empty() {
            let status = if a.registration_ip.is_some() {
                "None"
            } else {
                "Unknown"
            };
            lines.push(format!("Registration IP shared with: {status}"));
        }
        Ok((lines.join("\n"), shared))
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
        self.factors
            .locks
            .clear_account(&key)
            .map_err(|_| UNAVAILABLE)?;
        self.locks.clear_account(&key).map_err(|_| UNAVAILABLE)?;
        self.retries.remove(&key);
        Ok(format!("{key}: Account unlocked."))
    }

    pub fn account_uuid(&self, name: &str) -> Option<&str> {
        self.accounts.get(self.lookup(name)?)?.uuid.as_deref()
    }

    // Console uses None. Player confirmations belong to this connection only.
    #[cfg(test)]
    fn unregister(
        &mut self,
        actor: Option<u32>,
        name: &str,
        forced: bool,
        input: &str,
        now: Instant,
    ) -> Result<bool, String> {
        self.begin_unregister(actor, name, forced, input, now)?
            .run(self, now)
    }
    pub fn begin_unregister<'a>(
        &mut self,
        actor: Option<u32>,
        name: &str,
        forced: bool,
        input: &'a str,
        now: Instant,
    ) -> Result<Step<'a, bool>, String> {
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
            return Ok(Step::Ready(true));
        }
        if forced {
            if !input.is_empty() {
                return Err("Use /pea forceunregister <player> first.".into());
            }
        } else {
            if input.is_empty() {
                return Err("Usage: /unregister <password>".into());
            }
            let mut words = input.split_whitespace();
            let password = words.next().ok_or("Specify your password.")?;
            self.check_idle(actor.unwrap())?;
            self.sensitive(actor.unwrap(), name, &words.collect::<Vec<_>>(), now)?;
            let account = key.clone();
            return self.recheck(actor.unwrap(), &key, password, now, move |state, now| {
                state.confirm_removal(actor, account, false, now);
                Ok(false)
            });
        }
        self.confirm_removal(actor, key, true, now);
        Ok(Step::Ready(false))
    }
    fn confirm_removal(&mut self, actor: Option<u32>, key: String, forced: bool, now: Instant) {
        self.confirmations.insert(
            actor,
            Confirmation {
                key: key.clone(),
                salt: self.accounts[&key].salt,
                forced,
                until: now + Duration::from_secs(30),
            },
        );
    }

    fn delete_account(&mut self, key: &str) -> Result<(), String> {
        self.store.update(Some(key), None).map_err(|e| {
            crate::log_error(&format!("Cannot delete account: {e}"));
            UNAVAILABLE
        })?;
        let account = self
            .accounts
            .remove(key)
            .ok_or("No account for that name.")?;
        self.invalidate_account(key);
        self.emit("unregistered", account.uuid.clone(), None);
        if let Some(id) = account.uuid {
            self.bound_ids.remove(&id);
        }
        self.folded_names = self.accounts.keys().map(|k| k.to_lowercase()).collect();
        self.reconnects.remove(key);
        self.retries.remove(key);
        self.confirmations.retain(|_, c| c.key != key);
        self.factors.resets.retain(|_, (n, _)| n != key);
        if let Err(e) = self.factors.locks.clear_account(key) {
            crate::log_error(&format!("Cannot clear 2FA lockout: {e}"));
        }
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
        let (info, shared) = s.info("Steve", None, now).unwrap();
        assert_eq!(shared, ["Alex"]);
        assert!(!info.contains("192.0.2.22"));
        assert!(s.stats(now).contains("Failed logins: 1"));
        assert_eq!(s.locks.counts(now), (1, 1));
        assert!(s.suggestions("unlockip", "", &[], now).is_empty());
        s.config.administration.show_ips = true;
        assert_eq!(s.suggestions("unlockip", "192.", &[], now), ["192.0.2.22"]);
        s.unlock("Steve", false).unwrap();
        assert_eq!(s.locks.counts(now), (0, 1));
        assert!(!s.retries.contains_key("Steve"));
        s.unlock("::ffff:192.0.2.22", true).unwrap();
        assert_eq!(s.locks.counts(now), (0, 0));
        assert!(s.suggestions("unlockip", "", &[], now).is_empty());
        s.authenticate(1, "Steve", "1".into(), "login test-only-123", now)
            .unwrap();
        let (info, _) = s.info("Steve", Some(1), now).unwrap();
        assert!(info.contains("Last login IP: 192.0.2.22"));
        assert!(info.contains("Status: Authenticated"));
        drop(s);
        let s = State::load(dir.clone()).unwrap();
        assert!(s.accounts["Steve"].last_login.is_some());
        assert!(!s.info("Steve", None, now).unwrap().0.contains("192.0.2.22"));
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
        drop(s);
        let mut s = State::load(dir.clone()).unwrap();
        assert!(s.accounts.is_empty());
        s.register("steve", Some("id".into()), "test-only-789", None)
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
