use super::hashing::Step;
use super::*;
use crate::factor::{self, ERROR, Factor, Secret};
use std::path::Path;

pub const ENROLL: &str =
    "2FA required. Use /pea 2fa enable <password> to set up your authenticator.";
pub const VERIFY: &str = "Enter your authenticator code with /2fa <code>.";
pub struct Setup {
    pub(crate) secret: Secret,
    pub(crate) until: Instant,
}
pub struct Challenge {
    pub actor: Option<String>,
    pub enroll: bool,
    forced: bool,
    pub registered: bool,
}
#[derive(Default, Clone, Copy)]
pub struct Access {
    pub op: bool,
    pub require_2fa: bool,
    pub disable_sessions: bool,
}

pub struct Factors {
    pub access: HashMap<u32, Access>,
    pub setups: HashMap<u32, Setup>,
    pub pending: HashMap<u32, Challenge>,
    pub resets: HashMap<Option<u32>, (String, Instant)>,
    pub locks: Lockouts,
    pub recovered: u64,
}

impl Factors {
    pub(super) fn validate<'a>(
        dir: &Path,
        accounts: impl Iterator<Item = (&'a String, &'a Account)> + Clone,
    ) -> io::Result<()> {
        if accounts.clone().any(|(_, a)| a.factor.is_some()) {
            let key = factor::key(&dir.join("master.key"), false).map_err(|_| {
                io::Error::other("Missing or invalid 2FA master.key. Restore it from backup.")
            })?;
            for (name, a) in accounts {
                if let Some(f) = &a.factor {
                    f.open(&key, name).map_err(|_| {
                        io::Error::other(
                            "Cannot decrypt 2FA data. Check master.key and account backup.",
                        )
                    })?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn load(store: storage::Store) -> io::Result<Self> {
        Ok(Self {
            access: HashMap::new(),
            setups: HashMap::new(),
            pending: HashMap::new(),
            resets: HashMap::new(),
            locks: Lockouts::load(store, "factor_lockouts")?,
            recovered: 0,
        })
    }
    pub fn clear(&mut self, id: u32) {
        self.setups.remove(&id);
        self.pending.remove(&id);
        self.resets.remove(&Some(id));
    }
    pub fn expire(&mut self, now: Instant) {
        self.setups.retain(|_, s| s.until > now);
        self.resets.retain(|_, (_, until)| *until > now);
        if let Err(e) = self.locks.expire(now) {
            crate::log_error(&format!("Cannot prune 2FA lockouts: {e}"))
        }
    }
}

pub enum Reply {
    Message(String),
    Setup(String, String),
    Codes(Vec<String>, bool),
}

impl State {
    fn operator(&self, id: u32) -> bool {
        !self.config.administration.ignore_native_ops
            && self.factors.access.get(&id).is_some_and(|a| a.op)
    }
    pub fn enrolled(&self, name: &str) -> bool {
        self.lookup(name)
            .is_some_and(|k| self.accounts[k].factor.is_some())
    }
    pub(super) fn required(&self, id: u32, a: &Account) -> bool {
        let cfg = &self.config.two_factor;
        cfg.enabled
            && (a.require_factor
                || cfg.require_all
                || self.factors.access.get(&id).is_some_and(|a| a.require_2fa)
                || (cfg.require_operators && self.operator(id)))
    }
    pub(super) fn session_seconds(&self, name: &str) -> u32 {
        if self.config.two_factor.enabled && self.enrolled(name) {
            self.config.two_factor.sessions.reconnect_seconds
        } else {
            self.config.sessions.reconnect_seconds
        }
    }
    pub(super) fn may_resume(&self, id: u32, name: &str) -> bool {
        let Some(a) = self.accounts.get(name) else {
            return false;
        };
        if self
            .factors
            .access
            .get(&id)
            .is_some_and(|a| a.disable_sessions)
        {
            return false;
        }
        let op = self.operator(id);
        if self.config.two_factor.enabled && a.factor.is_some() {
            !op || self.config.two_factor.sessions.allow_operators
        } else {
            !self.required(id, a) && (!op || self.config.sessions.allow_operators)
        }
    }
    pub(super) fn challenge(
        &mut self,
        id: u32,
        name: &str,
        forced: bool,
        registered: bool,
        now: Instant,
    ) {
        self.disconnect(id);
        self.reconnects.remove(name);
        let enroll = !self.enrolled(name);
        let cfg = &self.config.two_factor;
        let seconds = if enroll {
            cfg.setup_timeout_seconds
        } else {
            cfg.login_timeout_seconds
        };
        self.deadlines
            .insert(id, now + Duration::from_secs(seconds.into()));
        self.waiting.insert(id, (true, seconds));
        self.factors.pending.insert(
            id,
            Challenge {
                actor: None,
                enroll,
                forced,
                registered,
            },
        );
        if let Some(bar) = self.bars.get_mut(&id) {
            *bar = u64::MAX;
        }
    }
    pub fn factor_prompt(&self, id: u32) -> Option<&'static str> {
        self.factors
            .pending
            .get(&id)
            .map(|p| if p.enroll { ENROLL } else { VERIFY })
    }
    fn factor_key(&self) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
        let path = self.path.with_file_name("master.key");
        let create = !path.try_exists().map_err(|_| ERROR)?
            && !self.accounts.values().any(|a| a.factor.is_some());
        factor::key(&path, create).map_err(|_| {
            crate::log_error("Cannot read 2FA master.key. Restore it from backup.");
            ERROR.into()
        })
    }
    fn failed_factor(&mut self, name: &str, now: Instant) -> String {
        self.emit(
            "authentication_failed",
            self.accounts.get(name).and_then(|a| a.uuid.clone()),
            None,
        );
        let cfg = &self.config.two_factor.failed_attempts;
        let limits = crate::config::FailedLogins {
            limit: cfg.limit,
            ip_limit: 0,
            ..Default::default()
        };
        let (message, locked) = self.factors.locks.failed(
            name,
            None,
            &limits,
            cfg.cooldown_seconds,
            now,
            "Invalid or already used code.".into(),
        );
        let cooldown = cfg.cooldown_seconds;
        self.record(super::Event::FactorFailed, Some(name), None, None);
        if locked {
            self.record(super::Event::FactorLocked, Some(name), None, None);
            format!("Too many failed 2FA attempts. Try again in {}s.", cooldown)
        } else {
            message
        }
    }
    fn prove(
        &mut self,
        name: &str,
        code: &str,
        recovery: bool,
        now: Instant,
    ) -> Result<Account, String> {
        self.factors.locks.check(name, None, now)?;
        let mut account = self.accounts[name].clone();
        let f = account.factor.as_mut().ok_or("2FA is not enabled.")?;
        let key = self.factor_key()?;
        let valid = if recovery {
            if !self.config.two_factor.allow_recovery_codes {
                return Err("Recovery codes are disabled.".into());
            }
            f.open(&key, name)?;
            f.recover(code)
        } else {
            f.check(&key, name, code)?
        };
        if !valid {
            return Err(self.failed_factor(name, now));
        }
        f.last_verified = administration::timestamp();
        Ok(account)
    }
    fn commit_factor(&mut self, name: &str, account: Account) -> Result<(), String> {
        self.save(Some(name), name, account)?;
        self.reconnects.remove(name);
        self.confirmations.retain(|_, c| c.key != name);
        self.factors.resets.retain(|_, (n, _)| n != name);
        if let Err(e) = self.factors.locks.clear_account(name) {
            crate::log_error(&format!("Cannot clear 2FA lockout: {e}"))
        }
        Ok(())
    }
    pub(super) fn sensitive(
        &mut self,
        id: u32,
        name: &str,
        args: &[&str],
        now: Instant,
    ) -> Result<(), String> {
        if !self.config.two_factor.enabled || !self.enrolled(name) {
            return if args.is_empty() {
                Ok(())
            } else {
                Err("Unexpected extra argument.".into())
            };
        }
        let [code] = args else {
            return Err("Append your current six-digit 2FA code.".into());
        };
        let account = self.prove(name, code, false, now)?;
        self.commit_factor(name, account)?;
        self.sessions.insert(id, Session::NonResumable);
        Ok(())
    }
    fn issue(&self, f: &mut Factor) -> Result<Vec<String>, String> {
        if self.config.two_factor.allow_recovery_codes {
            Ok(f.generate(self.config.two_factor.recovery_code_count)?)
        } else {
            Ok(vec![])
        }
    }
    // Consume the OTP or recovery code durably before releasing the login gate.
    fn complete(
        &mut self,
        id: u32,
        name: &str,
        mut account: Account,
        recovery: bool,
    ) -> Result<(), String> {
        let pending = self.factors.pending.get(&id);
        let method = pending.map(|p| {
            if p.forced {
                "forced"
            } else if p.registered {
                "registration"
            } else {
                "password"
            }
        });
        let forced_by = pending.and_then(|p| p.actor.clone());
        let password_login = pending.is_some_and(|p| !p.forced && !p.registered);
        let resume = pending.is_some_and(|p| !p.forced && !p.enroll)
            && (!recovery || self.config.two_factor.sessions.allow_recovery_login);
        if pending.is_some() {
            self.check_capacity(id)?;
        }
        if password_login {
            account.last_login = Some(administration::timestamp());
            account.last_ip = self
                .addresses
                .get(&id)
                .copied()
                .filter(|_| self.config.administration.show_ips);
        }
        self.commit_factor(name, account)?;
        if let Some(actor) = forced_by {
            self.record(
                Event::ForceLogin,
                Some(name),
                Some(&actor),
                self.addresses.get(&id).copied(),
            );
        }
        if password_login {
            self.activity.logins += 1;
            self.personal(super::Event::Login, name, id);
        }
        if recovery {
            self.factors.recovered += 1;
            self.personal(super::Event::Recovery, name, id);
        }
        if let Some(method) = method {
            self.disconnect(id);
            self.feed.methods.insert(id, method);
        } else {
            self.factors.clear(id);
        }
        self.sessions.insert(
            id,
            if resume {
                Session::Authenticated
            } else {
                Session::NonResumable
            },
        );
        Ok(())
    }

    #[cfg(test)]
    fn two_factor(
        &mut self,
        id: u32,
        name: &str,
        args: &[&str],
        now: Instant,
    ) -> Result<Reply, String> {
        self.begin_factor(id, name, args, now)?.run(self, now)
    }

    pub fn begin_factor<'a>(
        &mut self,
        id: u32,
        name: &'a str,
        args: &'a [&'a str],
        now: Instant,
    ) -> Result<Step<'a, Reply>, String> {
        let signed = self.signed_in(id);
        let challenge = self.factors.pending.get(&id);
        if self.expired(id, now) {
            return Err("Authentication timed out. Please reconnect.".into());
        }
        if !signed && challenge.is_none() {
            return Err(self.prompt(name).into());
        }
        let a = self.accounts.get(name).ok_or("No account for that name.")?;
        if !self.config.two_factor.enabled && !matches!(args, [] | ["status"]) {
            return Err("2FA is disabled on this server.".into());
        }
        let enrolling = challenge.is_some_and(|p| p.enroll);
        match args {
            [] | ["status"] => {
                if let Some(prompt) = self.factor_prompt(id) {
                    return Ok(Step::Ready(Reply::Message(prompt.into())));
                }
                Ok(Step::Ready(Reply::Message(self.factor_info(
                    name,
                    Some(id),
                    now,
                ))))
            }
            ["cancel"] => {
                self.check_idle(id)?;
                self.factors.setups.remove(&id);
                Ok(Step::Ready(Reply::Message("Setup cancelled.".into())))
            }
            ["enable", password] if signed || enrolling => {
                if !self.config.two_factor.allow_enrollment {
                    return Err("2FA enrollment is disabled.".into());
                }
                if a.factor.is_some() {
                    return Err("2FA is already enabled.".into());
                }
                self.recheck(id, name, password, now, move |state, now| {
                    state.factor_key()?;
                    let secret = Secret::new(factor::random()?);
                    let cfg = &state.config.two_factor;
                    let (key, uri) = factor::setup(&secret, &cfg.issuer, name);
                    state.factors.setups.insert(
                        id,
                        Setup {
                            secret,
                            until: now + Duration::from_secs(cfg.setup_timeout_seconds.into()),
                        },
                    );
                    Ok(Reply::Setup(key, uri))
                })
            }
            ["confirm", code] if signed || enrolling => {
                if !self.config.two_factor.allow_enrollment || a.factor.is_some() {
                    return Err("2FA setup unavailable.".into());
                }
                self.factors.locks.check(name, None, now)?;
                let setup = self
                    .factors
                    .setups
                    .get(&id)
                    .filter(|s| s.until > now)
                    .ok_or("Start setup with /pea 2fa enable <password>.")?;
                let Some(step) = factor::verify(&setup.secret, code, 0)? else {
                    return Err(self.failed_factor(name, now));
                };
                let mut f = Factor::new(
                    &self.factor_key()?,
                    name,
                    &setup.secret,
                    step,
                    administration::timestamp(),
                )?;
                let codes = self.issue(&mut f)?;
                let mut account = a.clone();
                account.factor = Some(f);
                self.complete(id, name, account, false)?;
                self.personal(super::Event::Enrolled, name, id);
                Ok(Step::Ready(Reply::Codes(codes, false)))
            }
            ["disable" | "regenerate", password, code] if signed => {
                if args[0] == "disable" && self.required(id, a) {
                    return Err("2FA is required for this account.".into());
                }
                if args[0] == "regenerate" && !self.config.two_factor.allow_recovery_codes {
                    return Err("Recovery codes are disabled.".into());
                }
                self.recheck(id, name, password, now, move |state, now| {
                    if args[0] == "disable" && state.required(id, &state.accounts[name]) {
                        return Err("2FA is required for this account.".into());
                    }
                    let mut account = state.prove(name, code, false, now)?;
                    let reply = if args[0] == "disable" {
                        account.factor = None;
                        Reply::Message("2FA disabled.".into())
                    } else {
                        Reply::Codes(state.issue(account.factor.as_mut().unwrap())?, true)
                    };
                    state.complete(id, name, account, false)?;
                    state.personal(
                        if args[0] == "disable" {
                            super::Event::Disabled
                        } else {
                            super::Event::Regenerated
                        },
                        name,
                        id,
                    );
                    Ok(reply)
                })
            }
            [code] | ["recover", code] if !signed && !enrolling => {
                let recovery = args.len() == 2;
                let account = self.prove(name, code, recovery, now)?;
                let remaining = account.factor.as_ref().unwrap().recovery.len();
                self.complete(id, name, account, recovery)?;
                let mut msg = "Signed in. Welcome back!".to_owned();
                if recovery && remaining <= 2 {
                    msg.push_str(&format!(" Only {remaining} recovery codes left."));
                }
                Ok(Step::Ready(Reply::Message(msg)))
            }
            _ => Err(self
                .factor_prompt(id)
                .unwrap_or("You are already signed in.")
                .into()),
        }
    }

    pub fn factor_info(&self, name: &str, id: Option<u32>, now: Instant) -> String {
        let a = &self.accounts[name];
        let enabled = if !self.config.two_factor.enabled {
            if a.factor.is_some() {
                "Disabled on server (enrolled)"
            } else {
                "Disabled on server"
            }
        } else if a.factor.is_some() {
            "Enabled"
        } else {
            "Disabled"
        };
        let required = if self.required(id.unwrap_or(u32::MAX), a) {
            "Yes"
        } else {
            "No"
        };
        let (_, lock) = self.factors.locks.status(name, now);
        let mut text = format!(
            "Two-factor authentication: {enabled}\nEnrollment required: {required}\n2FA lockout: {lock}s"
        );
        if let Some(f) = &a.factor {
            text.push_str(&format!(
                "\nRecovery codes remaining: {}/{}\nLast 2FA verification: {}",
                f.recovery.len(),
                f.issued,
                f.last_verified
            ));
        }
        text
    }
    pub fn manage_factor(
        &mut self,
        actor: Option<u32>,
        verb: &str,
        name: &str,
        args: &[&str],
        now: Instant,
    ) -> Result<bool, String> {
        if !self.config.two_factor.enabled {
            return Err("2FA is disabled on this server.".into());
        }
        let mut a = self
            .accounts
            .get(name)
            .ok_or("No account for that name.")?
            .clone();
        match (verb, args) {
            ("reset2fa", []) if a.factor.is_some() => {
                self.factors
                    .resets
                    .insert(actor, (name.into(), now + Duration::from_secs(30)));
                return Ok(false);
            }
            ("reset2fa", ["confirm"]) if a.factor.is_some() => {
                if !self
                    .factors
                    .resets
                    .remove(&actor)
                    .is_some_and(|(n, end)| n == name && end > now)
                {
                    return Err("Request a 2FA reset first.".into());
                }
                a.factor = None;
            }
            ("require2fa", []) => {
                if !self.config.two_factor.allow_enrollment {
                    return Err("Enable 2FA enrollment first.".into());
                }
                a.require_factor = true;
            }
            ("unrequire2fa", []) => a.require_factor = false,
            _ => return Err("Check the account's 2FA status and command arguments.".into()),
        }
        // Changing a policy must not reset a second-factor lockout.
        if verb == "reset2fa" {
            self.commit_factor(name, a)?;
        } else {
            self.save(Some(name), name, a)?;
            self.factors.resets.retain(|_, (n, _)| n != name);
            self.reconnects.remove(name);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_setup_cancel_expire_regenerate_and_disable() {
        let dir = std::env::temp_dir().join(format!("pea-optional-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        s.config.two_factor.enabled = true;
        s.config.two_factor.allow_enrollment = true;
        s.config.failed_logins.hashes_per_second = 0;
        let now = Instant::now();
        let password = "test-only-123";
        s.authenticate(
            1,
            "Alex",
            "id".into(),
            "register test-only-123 test-only-123",
            now,
        )
        .unwrap();
        let enable = ["enable", password];
        s.two_factor(1, "Alex", &enable, now).unwrap();
        s.two_factor(1, "Alex", &["cancel"], now).unwrap();
        assert!(s.factors.setups.is_empty());
        s.two_factor(1, "Alex", &enable, now).unwrap();
        s.has_expired(now + Duration::from_secs(301));
        assert!(s.factors.setups.is_empty());
        assert!(!s.enrolled("Alex"));
        // Start with an already enrolled account to avoid waiting for a new TOTP window.
        let secret = Secret::new(factor::random().unwrap());
        let mut f =
            Factor::new(&s.factor_key().unwrap(), "Alex", &secret, 0, String::new()).unwrap();
        let old = f.generate(8).unwrap();
        s.accounts.get_mut("Alex").unwrap().factor = Some(f);
        let step = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 30;
        let code = factor::totp(secret.as_ref(), step);
        let Reply::Codes(new, true) = s
            .two_factor(1, "Alex", &["regenerate", password, &code], now)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(new.len(), 8);
        assert!(s.prove("Alex", &old[0], true, now).is_err());
        assert!(
            s.two_factor(1, "Alex", &["disable", password, &code], now)
                .is_err()
        );
        let next = factor::totp(secret.as_ref(), step + 1);
        s.two_factor(1, "Alex", &["disable", password, &next], now)
            .unwrap();
        drop(s);
        assert!(!State::load(dir.clone()).unwrap().enrolled("Alex"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn policy_sessions_lockouts_and_key_loss() {
        let dir = std::env::temp_dir().join(format!("pea-factor-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("config.toml"),"[two_factor]\nenabled=true\nallow_enrollment=true\nrequire_operators=true\n[sessions]\nallow_operators=true\n").unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        let ip = Some("192.0.2.1".parse().unwrap());
        s.factors.access.entry(1).or_default().op = true;
        s.authenticate(
            1,
            "Alex",
            "id".into(),
            "register test-only-123 test-only-123",
            now,
        )
        .unwrap();
        assert!(!s.signed_in(1));
        assert_eq!(s.factor_prompt(1), Some(ENROLL));
        s.two_factor(1, "Alex", &["enable", "test-only-123"], now)
            .unwrap();
        let step = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 30;
        let secret = s.factors.setups[&1].secret.clone();
        let code = factor::totp(secret.as_ref(), step);
        let Reply::Codes(codes, _) = s.two_factor(1, "Alex", &["confirm", &code], now).unwrap()
        else {
            panic!()
        };
        assert!(s.signed_in(1));
        assert!(
            s.two_factor(1, "Alex", &["disable", "test-only-123", &code], now)
                .is_err()
        );
        s.leave(1, "Alex", ip, now);
        s.authenticate(2, "Alex", "id".into(), "login test-only-123", now)
            .unwrap();
        for _ in 0..3 {
            assert!(s.two_factor(2, "Alex", &["bad"], now).is_err());
        }
        assert!(!s.signed_in(2));
        let path = dir.join("master.key");
        let backup = fs::read(&path).unwrap();
        drop(s);
        fs::remove_file(&path).unwrap();
        assert!(State::load(dir.clone()).is_err());
        assert!(!path.exists());
        fs::write(path, backup).unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        s.authenticate(2, "Alex", "id".into(), "login test-only-123", now)
            .unwrap();
        assert!(
            s.two_factor(2, "Alex", &["recover", &codes[0]], now)
                .is_err()
        );
        s.unlock("Alex", false).unwrap();
        s.two_factor(2, "Alex", &["recover", &codes[0]], now)
            .unwrap();
        s.leave(2, "Alex", ip, now);
        assert!(s.reconnects.is_empty());
        s.authenticate(3, "Alex", "id".into(), "login test-only-123", now)
            .unwrap();
        let next = factor::totp(secret.as_ref(), step + 1);
        s.two_factor(3, "Alex", &[&next], now).unwrap();
        s.leave(3, "Alex", ip, now);
        assert!(s.reconnects.contains_key("Alex"));
        s.factors.access.entry(4).or_default().op = true;
        assert!(!s.may_resume(4, "Alex"));
        s.config.administration.ignore_native_ops = true;
        assert!(s.may_resume(4, "Alex"));
        assert!(!s.required(4, &s.accounts["Alex"]));
        let access = s.factors.access.get_mut(&4).unwrap();
        access.disable_sessions = true;
        access.require_2fa = true;
        assert!(s.required(4, &s.accounts["Alex"]));
        assert!(!s.may_resume(4, "Alex"));
        s.config.two_factor.enabled = false;
        assert!(!s.required(4, &s.accounts["Alex"]));
        assert!(!s.may_resume(4, "Alex"));
        s.connect(4, "Alex", "id", ip, now);
        assert!(!s.signed_in(4));
        fs::remove_dir_all(dir).unwrap();
    }
}
