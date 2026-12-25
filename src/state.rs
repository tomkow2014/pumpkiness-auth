mod administration;
pub mod audit;
use audit::Event;
mod antibot;
pub mod api;
pub mod captcha;
mod import;
pub(crate) mod storage;
pub mod two_factor;
use administration::{Activity, Confirmation};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    net::IpAddr,
    path::PathBuf,
    time::{Duration, Instant},
};
use two_factor::Factors;

use crate::{
    config::Config,
    limits::{Budget, Lockouts},
};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

pub const REGISTER: &str = "Register with /register <password> <confirm>. Use a unique password.";
pub const LOGIN: &str = "Sign in with /login <password>.";
const CASE_TAKEN: &str = "That name is registered with different capitalization.";
const UNAVAILABLE: &str = "Authentication unavailable. Please contact staff.";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Account {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    factor: Option<crate::factor::Factor>,
    #[serde(default)]
    require_factor: bool,
    #[serde(default)]
    registered: Option<String>,
    #[serde(default)]
    last_login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_ip: Option<IpAddr>,
    uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    registration_ip: Option<IpAddr>,
    #[serde(default)]
    exact_name: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    imported: Option<String>,
    salt: [u8; 16],
    hash: [u8; 32],
}

// The filename versions the serialized schema and scrypt parameters together.
fn derive(password: &str, salt: &[u8; 16]) -> Result<[u8; 32], &'static str> {
    let params = scrypt::Params::new(15, 8, 3, 32).map_err(|_| UNAVAILABLE)?;
    let mut hash = [0; 32];
    scrypt::scrypt(password.as_bytes(), salt, &params, &mut hash).map_err(|_| UNAVAILABLE)?;
    Ok(hash)
}

enum Session {
    Authenticated,
    Restored(Instant),
    NonResumable,
}

struct Reconnect {
    ip: IpAddr,
    expires: Instant,
}

pub struct State {
    audit: Option<audit::Log>,
    shield: antibot::Shield,
    pub captchas: HashMap<u32, captcha::Challenge>,
    feed: api::Feed,
    pub visuals: crate::dialogs::Visuals,
    pub factors: Factors,
    activity: Activity,
    confirmations: HashMap<Option<u32>, Confirmation>,
    waiting: HashMap<u32, (bool, u32)>,
    pub bars: HashMap<u32, u64>,
    pub config: Config,
    recovered: bool,
    warned_proxy: bool,
    import_preview: Option<([u8; 32], Instant)>,
    locks: Lockouts,
    budget: Budget,
    verifying: HashSet<u32>,
    folded_names: HashSet<String>,
    bound_ids: HashSet<String>,
    pub kicks: HashMap<u32, u32>,
    deadlines: HashMap<u32, Instant>,
    path: PathBuf,
    store: storage::Store,
    backups: storage::Schedule,
    accounts: HashMap<String, Account>,
    sessions: HashMap<u32, Session>,
    addresses: HashMap<u32, IpAddr>,
    reconnects: HashMap<String, Reconnect>,
    retries: HashMap<String, Instant>,
}

impl State {
    pub fn load(directory: PathBuf) -> io::Result<Self> {
        let (config, recovered) = Config::startup(&directory.join("config.toml"))?;
        crate::locale::Catalog::startup(&directory, &config);
        let path = directory.join("auth.redb");
        let (store, accounts) =
            storage::Store::load(&directory, &config.backups).map_err(io::Error::other)?;
        Ok(Self {
            audit: audit::Log::open(&directory, &config.audit),
            shield: Default::default(),
            captchas: Default::default(),
            feed: Default::default(),
            visuals: Default::default(),
            factors: Factors::load(store.clone())?,
            activity: Activity::default(),
            confirmations: HashMap::new(),
            waiting: HashMap::new(),
            bars: HashMap::new(),
            config,
            recovered,
            warned_proxy: false,
            import_preview: None,
            locks: Lockouts::load(store.clone(), "lockouts")?,
            store,
            backups: Default::default(),
            budget: Budget::default(),
            verifying: HashSet::new(),
            folded_names: accounts.keys().map(|k| k.to_lowercase()).collect(),
            bound_ids: accounts.values().filter_map(|a| a.uuid.clone()).collect(),
            kicks: HashMap::new(),
            deadlines: HashMap::new(),
            path,
            accounts,
            sessions: HashMap::new(),
            addresses: HashMap::new(),
            reconnects: HashMap::new(),
            retries: HashMap::new(),
        })
    }

    pub fn reload_by(&mut self, actor: &str) -> io::Result<()> {
        self.reload()?;
        self.record(Event::Reload, None, Some(actor), None);
        Ok(())
    }

    pub fn reload(&mut self) -> io::Result<()> {
        let path = self.path.with_file_name("config.toml");
        // Missing settings during a manual reload should not reset a live server.
        fs::metadata(&path)?;
        let config = Config::load(&path)?;
        let locales = crate::locale::Catalog::load(path.parent().unwrap(), &config)?;
        config.checkpoint(&path)?;
        locales.activate();
        self.recovered = false;
        self.import_preview = None;
        let policy_changed = config.two_factor != self.config.two_factor
            || config.administration.ignore_native_ops
                != self.config.administration.ignore_native_ops
            || config.administration.ignore_security_permissions
                != self.config.administration.ignore_security_permissions;
        if policy_changed {
            self.factors.setups.clear();
            self.factors.resets.clear();
        }
        if policy_changed
            || config.sessions.reconnect_seconds != self.config.sessions.reconnect_seconds
            || config.sessions.allow_operators != self.config.sessions.allow_operators
        {
            self.reconnects.clear();
            for session in self.sessions.values_mut() {
                if policy_changed || matches!(session, Session::Restored(_)) {
                    *session = Session::NonResumable;
                }
            }
        }
        self.confirmations.clear();
        self.visuals.forms.clear();
        self.backups = Default::default();
        if config.api != self.config.api {
            self.reset_feed();
        }
        self.shield.reconfigure(&self.config, &config);
        self.config = config;
        if self.audit.is_none() {
            self.audit = audit::Log::open(path.parent().unwrap(), &self.config.audit);
        }
        self.audit_cleanup(true);
        if self.config.antibot.captcha.mode == crate::config::CaptchaMode::Off {
            let now = Instant::now();
            for (id, _) in std::mem::take(&mut self.captchas) {
                if let Some(&(registered, _)) = self.waiting.get(&id) {
                    self.resume_wait(id, registered, now);
                }
            }
        }
        if !self.config.two_factor.enabled {
            // A pending challenge is not an authenticated session, even after a forced login.
            let now = Instant::now();
            for (id, _) in std::mem::take(&mut self.factors.pending) {
                self.disconnect(id);
                self.start_wait(id, true, now);
                if let Some(bar) = self.bars.get_mut(&id) {
                    *bar = u64::MAX;
                }
            }
        }
        Ok(())
    }

    pub fn signed_in(&self, entity: u32) -> bool {
        self.sessions.contains_key(&entity)
    }

    pub fn leave(&mut self, entity: u32, name: &str, ip: Option<IpAddr>, now: Instant) {
        self.captchas.remove(&entity);
        self.visuals.forms.remove(&entity);
        self.factors.clear(entity);
        self.confirmations.remove(&Some(entity));
        self.waiting.remove(&entity);
        self.verifying.remove(&entity);
        self.visuals.maps.remove(&entity);
        let can_resume = self.may_resume(entity, name);
        self.factors.access.remove(&entity);
        self.bars.remove(&entity);
        self.addresses.remove(&entity);
        self.kicks.remove(&entity);
        self.deadlines.remove(&entity);
        self.end_login(entity);
        self.feed.players.remove(&entity);
        let session = self.sessions.remove(&entity);
        let Some(ip) = ip.filter(|_| can_resume) else {
            return;
        };
        let expires = match session {
            Some(Session::Authenticated) => {
                now + Duration::from_secs(self.session_seconds(name).into())
            }
            // Repeated disconnects must not extend a password-free session.
            Some(Session::Restored(until)) => until,
            _ => return,
        };
        if now < expires {
            self.reconnects
                .insert(name.into(), Reconnect { ip, expires });
        }
    }

    pub fn set_address(&mut self, entity: u32, ip: Option<IpAddr>) {
        if let Some(ip) = ip {
            let ip = ip.to_canonical();
            if !self.warned_proxy
                && ip.is_loopback()
                && self
                    .addresses
                    .iter()
                    .any(|(&id, &addr)| id != entity && addr == ip)
            {
                self.warned_proxy = true;
                crate::log_warning(
                    "Multiple players share a loopback address. Check proxy IP forwarding. Reconnect sessions and IP limits may affect unrelated players.",
                );
            }
            self.addresses.insert(entity, ip);
        } else {
            self.addresses.remove(&entity);
        }
    }

    fn check_capacity(&self, entity: u32) -> Result<(), &'static str> {
        let limit = self.config.ip_limits.logged_in;
        if limit == 0 {
            return Ok(());
        }
        let ip = self
            .addresses
            .get(&entity)
            .ok_or("Cannot determine your IP address.")?;
        if self
            .sessions
            .keys()
            .filter(|id| **id != entity && self.addresses.get(id) == Some(ip))
            .count()
            >= limit
        {
            return Err("Too many players signed in from this IP address.");
        }
        Ok(())
    }

    pub fn connect(
        &mut self,
        entity: u32,
        name: &str,
        uuid: &str,
        ip: Option<IpAddr>,
        now: Instant,
    ) -> &'static str {
        let prompt = self.join(entity, name, now);
        self.feed.players.insert(entity, uuid.to_owned());
        if let Some(ticket) = self.reconnects.remove(name)
            && self.store.available()
            && self.may_resume(entity, name)
            && now < ticket.expires
            && Some(ticket.ip) == ip
            && self.accounts.get(name).and_then(|a| a.uuid.as_deref()) == Some(uuid)
        {
            if let Err(message) = self.check_capacity(entity) {
                return message;
            }
            self.feed.methods.insert(entity, "session");
            self.activity.restored += 1;
            self.record(Event::Restored, Some(name), None, ip);
            self.waiting.remove(&entity);
            self.deadlines.remove(&entity);
            self.sessions
                .insert(entity, Session::Restored(ticket.expires));
            return "Welcome back! Your session was restored.";
        }
        prompt
    }

    pub fn disconnect(&mut self, entity: u32) {
        self.captchas.remove(&entity);
        self.visuals.forms.remove(&entity);
        self.factors.clear(entity);
        self.confirmations.remove(&Some(entity));
        self.waiting.remove(&entity);
        self.verifying.remove(&entity);
        self.end_login(entity);
        self.sessions.remove(&entity);
        self.deadlines.remove(&entity);
    }

    pub fn join(&mut self, entity: u32, name: &str, now: Instant) -> &'static str {
        self.disconnect(entity);
        let registered = self.lookup(name).is_some();
        self.start_wait(entity, registered, now);
        self.prompt(name)
    }

    fn start_wait(&mut self, entity: u32, registered: bool, now: Instant) {
        let seconds = if registered {
            self.config.timeouts.login_seconds
        } else {
            self.config.timeouts.register_seconds
        };
        self.waiting.insert(entity, (registered, seconds));
        if seconds > 0 {
            self.deadlines
                .insert(entity, now + Duration::from_secs(seconds.into()));
        }
    }

    pub fn expired(&self, entity: u32, now: Instant) -> bool {
        self.deadlines
            .get(&entity)
            .is_some_and(|deadline| now >= *deadline)
    }

    pub fn needs_timer(&self, id: u32) -> bool {
        self.deadlines.contains_key(&id)
            || self.bars.contains_key(&id)
            || self.visuals.maps.contains_key(&id)
    }

    pub fn has_deadlines(&self) -> bool {
        !self.deadlines.is_empty()
    }
    pub fn has_expired(&mut self, now: Instant) -> bool {
        if let Err(e) = self.locks.expire(now) {
            crate::log_error(&format!("Cannot prune authentication lockouts: {e}"));
        }
        self.shield.prune(&self.config, now);
        self.factors.expire(now);
        self.confirmations.retain(|_, c| c.until > now);
        self.reconnects.retain(|_, ticket| ticket.expires > now);
        self.retries.retain(|_, until| *until > now);
        self.deadlines.values().any(|deadline| now >= *deadline)
    }

    pub fn prompt(&self, name: &str) -> &'static str {
        if self.lookup(name).is_some() {
            LOGIN
        } else if !self.config.registration.enabled {
            antibot::CLOSED
        } else if self.case_taken(name) {
            CASE_TAKEN
        } else {
            REGISTER
        }
    }

    // Older releases stored only a lowercase key. Reserve that spelling until
    // the original UUID authenticates and we can safely recover the exact name.
    fn lookup(&self, name: &str) -> Option<&str> {
        self.accounts
            .get_key_value(name)
            .or_else(|| {
                self.accounts
                    .get_key_value(&name.to_lowercase())
                    .filter(|(_, a)| !a.exact_name)
            })
            .map(|(key, _)| key.as_str())
    }

    fn save(&mut self, old: Option<&str>, name: &str, account: Account) -> Result<(), String> {
        self.store
            .update(old, Some((name, &account)))
            .map_err(|e| {
                crate::log_error(&format!("Cannot save account: {e}"));
                UNAVAILABLE
            })?;
        if let Some(key) = old {
            self.accounts.remove(key);
        }
        self.accounts.insert(name.to_owned(), account);
        // Accounts only gain a UUID, and legacy renames preserve the folded name.
        self.folded_names.insert(name.to_lowercase());
        if let Some(id) = &self.accounts[name].uuid {
            self.bound_ids.insert(id.clone());
        }
        Ok(())
    }

    fn reserve(&mut self, count: usize) -> Result<(), String> {
        self.budget
            .reserve(
                self.config.failed_logins.hashes_per_second,
                count,
                Instant::now(),
            )
            .map_err(str::to_owned)
    }

    fn throttle(&mut self, key: &str, now: Instant, seconds: u32) -> Result<(), String> {
        if let Some(until) = self.retries.get(key).filter(|until| **until > now) {
            let remaining = (*until - now).as_secs_f64().ceil() as u64;
            return Err(format!("Try again in {remaining}s."));
        }
        if seconds > 0 {
            self.retries
                .insert(key.into(), now + Duration::from_secs(seconds.into()));
        }
        Ok(())
    }

    fn case_taken(&self, name: &str) -> bool {
        if !self.config.names.block_case_variants {
            return false;
        }
        let folded = name.to_lowercase();
        self.folded_names.contains(&folded)
    }

    fn register(
        &mut self,
        name: &str,
        uuid: Option<String>,
        password: &str,
        entity: Option<u32>,
    ) -> Result<(), String> {
        self.config.names.check(name)?;
        if self.lookup(name).is_some() {
            return Err("That name is already registered.".into());
        }
        if self.case_taken(name) {
            return Err(CASE_TAKEN.into());
        }
        if uuid.as_ref().is_some_and(|id| self.bound_ids.contains(id)) {
            return Err("That UUID already has an account.".into());
        }
        self.config.password.check_new(name, password)?;
        let registration_ip = match (entity, self.config.ip_limits.registrations) {
            (Some(id), limit) if limit > 0 => {
                let ip = self
                    .addresses
                    .get(&id)
                    .copied()
                    .ok_or("Cannot determine your IP address.")?;
                let hours = self.config.ip_limits.registration_window_hours;
                let now = jiff::Timestamp::now().as_second();
                if self
                    .accounts
                    .values()
                    .filter(|a| a.registration_ip == Some(ip) && a.in_window(hours, now))
                    .take(limit)
                    .count()
                    >= limit
                {
                    return Err("Registration limit reached for this IP address.".into());
                }
                Some(ip)
            }
            (Some(id), _) if self.config.administration.show_ips => {
                self.addresses.get(&id).copied()
            }
            _ => None,
        };
        self.reserve(1)?;
        let mut account = Account {
            factor: None,
            require_factor: false,
            registered: Some(administration::timestamp()),
            last_login: None,
            last_ip: None,
            uuid,
            registration_ip,
            exact_name: true,
            imported: None,
            salt: [0; 16],
            hash: [0; 32],
        };
        account.set_password(password)?;
        self.save(None, name, account)?;
        self.emit("registered", self.accounts[name].uuid.clone(), None);
        self.activity.registrations += 1;
        self.retries.remove(name);
        Ok(())
    }

    fn finish_login(
        &mut self,
        entity: u32,
        name: &str,
        uuid: String,
        verified: Option<[u8; 16]>,
        upgrade: Option<[u8; 32]>,
    ) -> Result<(), String> {
        if !self.store.available() {
            return Err(UNAVAILABLE.into());
        }
        let key = self
            .lookup(name)
            .ok_or("No account for that name.")?
            .to_owned();
        let mut account = self.accounts[&key].clone();
        if account.uuid.as_ref().is_some_and(|id| id != &uuid)
            || (account.uuid.is_none() && self.bound_ids.contains(&uuid))
        {
            return Err("Account identity does not match.".into());
        }
        if let Some(snapshot) = verified
            && snapshot != account.salt
        {
            return Err("Account changed. Please retry.".into());
        }
        let challenge = (self.config.two_factor.enabled && account.factor.is_some())
            || self.required(entity, &account);
        if verified.is_some() && !challenge {
            account.last_login = Some(administration::timestamp());
            account.last_ip = self
                .addresses
                .get(&entity)
                .copied()
                .filter(|_| self.config.administration.show_ips);
        }
        if let Some(hash) = upgrade {
            account.imported = None;
            account.hash = hash;
        }
        if upgrade.is_some()
            || !account.exact_name
            || account.uuid.is_none()
            || (verified.is_some() && !challenge)
        {
            account.uuid = Some(uuid);
            account.exact_name = true;
            self.save(Some(&key), name, account)?;
        }
        if let Err(e) = self.locks.clear_account(&key) {
            crate::log_error(&format!("Cannot clear authentication lockout: {e}"));
        }
        self.retries.remove(&key);
        self.captchas.remove(&entity);
        if challenge {
            self.challenge(entity, name, verified.is_none(), false, Instant::now());
            return Ok(());
        }
        self.factors.clear(entity);
        if verified.is_some() {
            self.activity.logins += 1;
            self.personal(Event::Login, name, entity);
        }
        self.waiting.remove(&entity);
        self.deadlines.remove(&entity);
        self.reconnects.remove(name);
        self.feed.methods.insert(
            entity,
            if verified.is_some() {
                "password"
            } else {
                "forced"
            },
        );
        self.sessions.insert(
            entity,
            if verified.is_some() {
                Session::Authenticated
            } else {
                Session::NonResumable
            },
        );
        Ok(())
    }

    fn change(
        &mut self,
        name: &str,
        old: Option<&str>,
        password: &str,
        now: Instant,
    ) -> Result<(), String> {
        let key = self
            .lookup(name)
            .ok_or("No account for that name.")?
            .to_owned();
        let mut account = self.accounts[&key].clone();
        self.config.password.check_new(name, password)?;
        if let Some(old) = old {
            self.throttle(&key, now, self.config.cooldowns.login_seconds)?;
            if let Err(e) = self.reserve(2) {
                self.retries.remove(&key);
                return Err(e);
            }
            account.verify(old)?;
        } else {
            self.reserve(1)?;
        }
        account.set_password(password)?;
        self.save(Some(&key), &key, account)?;
        self.emit("password_changed", self.accounts[&key].uuid.clone(), None);
        self.reconnects.remove(&key);
        if let Err(e) = self.locks.clear_account(&key) {
            crate::log_error(&format!("Cannot clear authentication lockout: {e}"));
        }
        self.retries.remove(&key);
        Ok(())
    }

    pub fn admin(
        &mut self,
        verb: &str,
        name: &str,
        online: Option<(u32, String)>,
        args: &[&str],
        now: Instant,
    ) -> Result<&'static str, String> {
        let message = match (verb, args) {
            ("forceregister", [password]) => {
                self.register(
                    name,
                    online.as_ref().map(|(_, uuid)| uuid.clone()),
                    password,
                    online.as_ref().map(|(id, _)| *id),
                )?;
                "Account registered. Sign in with /login <password>."
            }
            ("forcechangepassword", [password]) => {
                self.change(name, None, password, now)?;
                "Password reset. Sign in with /login <password>."
            }
            ("forcelogin", []) => {
                let (id, uuid) = online.ok_or("Player must be online.")?;
                self.check_capacity(id)?;
                self.finish_login(id, name, uuid, None, None)?;
                return Ok(self
                    .factor_prompt(id)
                    .unwrap_or("Signed in by an administrator."));
            }
            ("forcelogout", []) => {
                if online.is_none() && self.reconnects.remove(name).is_some() {
                    return Ok("Reconnect session revoked.");
                }
                let (id, _) = online.as_ref().ok_or("Player must be online.")?;
                if !self.signed_in(*id) {
                    return Err("Player is already signed out.".into());
                }
                "Signed out by an administrator. Use /login <password>."
            }
            _ => {
                return Err(format!(
                    "Usage: /pea {verb} <player> {}",
                    if matches!(verb, "forceregister" | "forcechangepassword") {
                        "<password>"
                    } else {
                        ""
                    }
                ));
            }
        };
        if let Some((id, _)) = online {
            self.join(id, name, now);
        }
        Ok(message)
    }

    #[cfg(test)]
    fn login(
        &mut self,
        entity: u32,
        name: &str,
        uuid: String,
        password: Option<&str>,
    ) -> Result<(), String> {
        let account = self.accounts[self.lookup(name).unwrap()].clone();
        if let Some(p) = password {
            account.verify(p)?;
        }
        self.finish_login(entity, name, uuid, password.map(|_| account.salt), None)
    }

    #[cfg(test)]
    fn authenticate(
        &mut self,
        entity: u32,
        name: &str,
        uuid: String,
        command: &str,
        now: Instant,
    ) -> Result<&'static str, String> {
        match self.begin(entity, name, uuid, command, now)? {
            Action::Done(msg) => Ok(msg),
            Action::Verify(check) => check.verify().finish(self, now),
        }
    }

    pub fn begin<'a>(
        &mut self,
        entity: u32,
        name: &str,
        uuid: String,
        command: &'a str,
        now: Instant,
    ) -> Result<Action<'a>, String> {
        if !self.store.available() {
            return Err(UNAVAILABLE.into());
        }
        let mut words = command.split_whitespace();
        let verb = words.next().unwrap_or_default().to_ascii_lowercase();
        let args = words.collect::<Vec<_>>();
        if self.signed_in(entity) {
            return match (verb.as_str(), args.as_slice()) {
                ("logout", []) => {
                    self.personal(Event::Logout, name, entity);
                    self.join(entity, name, now);
                    Ok(Action::Done("Signed out. Use /login <password>."))
                }
                ("logout", _) => Err("Usage: /logout".into()),
                ("changepassword", [old, new, ..]) => {
                    self.sensitive(entity, name, &args[2..], now)?;
                    self.change(name, Some(old), new, now)?;
                    self.personal(Event::Password, name, entity);
                    self.visuals.forms.remove(&entity);
                    self.factors.clear(entity);
                    self.sessions.insert(entity, Session::NonResumable);
                    Ok(Action::Done("Password changed."))
                }
                ("changepassword", _) => Err("Usage: /changepassword <old> <new>".into()),
                _ => Err("You are already signed in.".into()),
            };
        }
        if self.expired(entity, now) {
            return Err("Authentication timed out. Please reconnect.".into());
        }
        if self.captchas.contains_key(&entity) {
            return Err(captcha::PROMPT.into());
        }
        if let Some(prompt) = self.factor_prompt(entity) {
            return Err(prompt.into());
        }
        let key = self.lookup(name).map(str::to_owned);
        if verb == "register" && key.is_none() {
            self.registration_allowed(now)?;
        }
        match (verb.as_str(), args.as_slice(), key) {
            ("register", [password, confirm], None) => {
                self.check_capacity(entity)?;
                self.throttle(name, now, self.config.cooldowns.register_seconds)?;
                if password != confirm {
                    return Err("Passwords do not match.".into());
                }
                self.register(name, Some(uuid), password, Some(entity))?;
                self.personal(Event::Registered, name, entity);
                if self.required(entity, &self.accounts[name]) {
                    self.challenge(entity, name, false, true, now);
                    return Ok(Action::Done(two_factor::ENROLL));
                }
                self.waiting.remove(&entity);
                self.deadlines.remove(&entity);
                self.feed.methods.insert(entity, "registration");
                self.sessions.insert(entity, Session::Authenticated);
                Ok(Action::Done("Registered and signed in."))
            }
            ("login" | "l", [password], Some(key)) => {
                self.check_capacity(entity)?;
                if self.verifying.contains(&entity) {
                    return Err("Already checking your password.".into());
                }
                let ip = self.addresses.get(&entity).copied();
                self.locks.check(&key, ip, now)?;
                self.throttle(&key, now, self.config.cooldowns.login_seconds)?;
                let imported = self.accounts[&key].imported.clone();
                if let Err(e) = self.reserve(if imported.is_some() { 2 } else { 1 }) {
                    self.retries.remove(&key);
                    return Err(e);
                }
                self.verifying.insert(entity);
                Ok(Action::Verify(LoginCheck {
                    entity,
                    key: key.clone(),
                    name: name.into(),
                    uuid,
                    ip,
                    salt: self.accounts[&key].salt,
                    hash: self.accounts[&key].hash,
                    imported,
                    password,
                }))
            }
            ("register", _, None) => Err("Usage: /register <password> <confirm>".into()),
            ("login" | "l", _, Some(_)) => Err(format!("Usage: /{verb} <password>")),
            _ => Err(self.prompt(name).into()),
        }
    }
}

pub enum Action<'a> {
    Done(&'static str),
    Verify(LoginCheck<'a>),
}

pub struct LoginCheck<'a> {
    entity: u32,
    key: String,
    name: String,
    uuid: String,
    ip: Option<IpAddr>,
    salt: [u8; 16],
    hash: [u8; 32],
    password: &'a str,
    imported: Option<String>,
}

pub struct Checked<'a>(LoginCheck<'a>, Result<Option<[u8; 32]>, String>);

impl<'a> LoginCheck<'a> {
    pub fn verify(self) -> Checked<'a> {
        let result = if let Some(value) = &self.imported {
            import::verify(self.password, value).and_then(|()| {
                derive(self.password, &self.salt)
                    .map(Some)
                    .map_err(String::from)
            })
        } else {
            verify_password(self.password, &self.salt, &self.hash).map(|()| None)
        };
        Checked(self, result)
    }
}

impl Checked<'_> {
    pub fn finish(self, state: &mut State, now: Instant) -> Result<&'static str, String> {
        let Checked(check, result) = self;
        let LoginCheck {
            entity,
            key,
            name,
            uuid,
            ip,
            salt,
            ..
        } = check;
        if !state.verifying.remove(&entity)
            || state.signed_in(entity)
            || state.expired(entity, now)
            || state.addresses.get(&entity).copied() != ip
            || state
                .accounts
                .get(&key)
                .is_none_or(|current| current.salt != salt || current.imported != check.imported)
        {
            return Err("Login state changed. Please retry.".into());
        }
        state.locks.check(&key, ip, now)?;
        state.check_capacity(entity)?;
        if let Err(error) = result {
            if error == UNAVAILABLE {
                return Err(error);
            }
            state.player_event("authentication_failed", entity);
            state.activity.failed += 1;
            let config = &state.config.failed_logins;
            let seconds = config
                .cooldown_seconds
                .max(state.config.cooldowns.login_seconds);
            let (message, kick) = state.locks.failed(&key, ip, config, seconds, now, error);
            state.record(Event::Failed, Some(&key), None, ip);
            if kick {
                state.record(Event::Locked, Some(&key), None, ip);
                state.kicks.insert(entity, seconds);
            }
            return Err(message);
        }
        state.finish_login(entity, &name, uuid, Some(salt), result?)?;
        Ok(state
            .factor_prompt(entity)
            .unwrap_or("Signed in. Welcome back!"))
    }
}

impl Account {
    fn in_window(&self, hours: u32, now: i64) -> bool {
        hours == 0
            || self
                .registered
                .as_deref()
                .and_then(|s| {
                    s.strip_suffix(" UTC").and_then(|s| {
                        format!("{}Z", s.replace(' ', "T"))
                            .parse::<jiff::Timestamp>()
                            .ok()
                    })
                })
                .is_none_or(|stamp| stamp.as_second() > now - i64::from(hours) * 3600)
    }
    fn set_password(&mut self, password: &str) -> Result<(), String> {
        getrandom::fill(&mut self.salt).map_err(|_| UNAVAILABLE)?;
        self.hash = derive(password, &self.salt)?;
        self.imported = None;
        Ok(())
    }

    fn verify(&self, password: &str) -> Result<(), String> {
        if let Some(value) = &self.imported {
            return import::verify(password, value);
        }
        verify_password(password, &self.salt, &self.hash)
    }
}

fn verify_password(password: &str, salt: &[u8; 16], hash: &[u8; 32]) -> Result<(), String> {
    if !bool::from(derive(password, salt)?.ct_eq(hash)) {
        return Err("Login failed. Check your name and password.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_lifecycle() {
        let dir = std::env::temp_dir().join(format!("pumpkinessauth-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        let attempt = |state: &mut State, command, seconds| {
            state.authenticate(
                7,
                "Alex",
                "id".into(),
                command,
                now + Duration::from_secs(seconds),
            )
        };
        state.join(7, "Alex", now);
        assert!(!state.expired(7, now + Duration::from_secs(119)));
        assert!(state.expired(7, now + Duration::from_secs(120)));
        assert!(attempt(&mut state, "register longpassword longpassword", 120).is_err());
        state.disconnect(7);
        state.config.timeouts.register_seconds = 0;
        state.join(7, "Alex", now);
        assert!(!state.expired(7, now + Duration::from_secs(999)));
        assert!(attempt(&mut state, "register short short", 0).is_err());
        assert_eq!(
            attempt(&mut state, "register short short", 1),
            Err("Try again in 1s.".into())
        );
        state.has_expired(now + Duration::from_secs(2));
        state.config.cooldowns.register_seconds = 0;
        for command in [
            "help",
            "login test",
            "register short short",
            "register longpassword mismatch",
        ] {
            assert!(attempt(&mut state, command, 0).is_err());
            assert!(!state.signed_in(7));
        }
        let register = "register longpassword longpassword";
        let tmp = state.path.with_extension("tmp");
        fs::rename(&state.path, &tmp).unwrap();
        assert_eq!(attempt(&mut state, register, 0), Err(UNAVAILABLE.into()));
        assert!(!state.signed_in(7));
        assert!(state.accounts.is_empty());
        fs::rename(tmp, &state.path).unwrap();
        attempt(&mut state, register, 6).unwrap();
        assert!(state.signed_in(7));
        assert!(!state.signed_in(8));
        state.disconnect(7);
        assert!(!state.signed_in(7));
        assert!(!String::from_utf8_lossy(&fs::read(&state.path).unwrap()).contains("longpassword"));
        drop(state);
        let mut state = State::load(dir.clone()).unwrap();
        assert_eq!(state.join(7, "Alex", now), LOGIN);
        assert!(!state.expired(7, now + Duration::from_secs(59)));
        assert!(state.expired(7, now + Duration::from_secs(60)));
        // Registration policy changes must not lock out existing accounts.
        state.config =
            serde_yaml_ng::from_str("password: {min_length: 20, require_digit: true}").unwrap();
        assert_eq!(attempt(&mut state, register, 7), Err(LOGIN.into()));
        assert!(attempt(&mut state, "login wrong", 8).is_err());
        state.disconnect(7);
        state.join(7, "Alex", now + Duration::from_secs(9));
        assert!(attempt(&mut state, "login longpassword", 9).is_err());
        assert!(!state.signed_in(7));
        attempt(&mut state, "login longpassword", 14).unwrap();
        assert!(state.signed_in(7));
        assert!(!state.has_expired(now + Duration::from_secs(120)));
        drop(state);
        fs::write(dir.join("auth.redb"), "{").unwrap();
        assert!(State::load(dir.clone()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn name_rules_and_offline_administration() {
        let dir = std::env::temp_dir().join(format!("auth-names-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        let password = "longpassword";
        state.config.names.min_length = 4;
        state.config.names.max_length = 5;
        for name in ["Bob", "Steven"] {
            assert!(
                state
                    .admin("forceregister", name, None, &[password], now)
                    .is_err()
            );
            assert!(
                state
                    .authenticate(
                        5,
                        name,
                        "id".into(),
                        "register longpassword longpassword",
                        now
                    )
                    .is_err()
            );
        }
        state
            .admin("forceregister", "steve", None, &[password], now)
            .unwrap();
        assert_eq!(state.prompt("Steve"), CASE_TAKEN);
        assert!(
            state
                .admin("forceregister", "Steve", None, &[password], now)
                .is_err()
        );
        assert!(
            state
                .authenticate(
                    1,
                    "Steve",
                    "id".into(),
                    "register longpassword longpassword",
                    now
                )
                .is_err()
        );
        assert!(state.admin("forcelogin", "steve", None, &[], now).is_err());
        state
            .authenticate(1, "steve", "id".into(), "l longpassword", now)
            .unwrap();
        let online = Some((1, "id".to_owned()));
        state
            .admin("forcelogout", "steve", online.clone(), &[], now)
            .unwrap();
        assert!(!state.signed_in(1));
        state
            .admin("forcelogin", "steve", online.clone(), &[], now)
            .unwrap();
        assert!(state.signed_in(1));
        state
            .admin(
                "forcechangepassword",
                "steve",
                online,
                &["newpassword"],
                now,
            )
            .unwrap();
        assert!(!state.signed_in(1));
        state.config.names.block_case_variants = false;
        state
            .register("Steve", Some("id2".into()), password, None)
            .unwrap();
        assert!(state.register("Steve", None, password, None).is_err());
        drop(state);
        let mut state = State::load(dir.clone()).unwrap();
        assert!(
            state
                .login(1, "steve", "id".into(), Some(password))
                .is_err()
        );
        state
            .login(1, "steve", "id".into(), Some("newpassword"))
            .unwrap();
        state
            .login(2, "Steve", "id2".into(), Some(password))
            .unwrap();
        assert_eq!(state.accounts.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_case_recovery_and_password_change() {
        let dir = std::env::temp_dir().join(format!("auth-legacy-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        state
            .register("alex", Some("id".into()), "longpassword", None)
            .unwrap();
        let mut data: serde_json::Value = serde_json::to_value(&state.accounts).unwrap();
        data["alex"].as_object_mut().unwrap().remove("exact_name");
        drop(state);
        fs::remove_file(dir.join("auth.redb")).unwrap();
        fs::remove_file(dir.join("auth.initialized")).unwrap();
        fs::write(
            dir.join("accounts-v1.json"),
            serde_json::to_vec(&data).unwrap(),
        )
        .unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        assert!(
            state
                .login(1, "ALEX", "wrong".into(), Some("longpassword"))
                .is_err()
        );
        state
            .login(1, "Alex", "id".into(), Some("longpassword"))
            .unwrap();
        assert_eq!(state.prompt("alex"), CASE_TAKEN);
        let now = Instant::now();
        let run = |state: &mut State, cmd, seconds| {
            state.authenticate(
                1,
                "Alex",
                "id".into(),
                cmd,
                now + Duration::from_secs(seconds),
            )
        };
        assert!(run(&mut state, "changepassword wrong newpassword", 0).is_err());
        assert!(run(&mut state, "changepassword longpassword newpassword", 1).is_err());
        run(&mut state, "changepassword longpassword newpassword", 5).unwrap();
        run(&mut state, "logout", 6).unwrap();
        assert!(!state.signed_in(1));
        drop(state);
        let mut state = State::load(dir.clone()).unwrap();
        run(&mut state, "l newpassword", 7).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reconnect_window_and_revocation() {
        let dir = std::env::temp_dir().join(format!("auth-reconnect-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        let ip = Some("192.0.2.1".parse().unwrap());
        let later = |seconds| now + Duration::from_secs(seconds);
        state
            .authenticate(
                1,
                "Alex",
                "id".into(),
                "register longpassword longpassword",
                now,
            )
            .unwrap();
        state.leave(1, "Alex", ip, now);
        let saved = std::mem::take(&mut state.reconnects);
        drop(state);
        let mut state = State::load(dir.clone()).unwrap();
        assert_eq!(state.connect(2, "Alex", "id", ip, now), LOGIN);
        state.reconnects = saved;
        state.connect(2, "Alex", "id", ip, later(119));
        assert!(state.signed_in(2));
        assert!(!state.deadlines.contains_key(&2));
        state.leave(2, "Alex", ip, later(119));
        assert_eq!(state.connect(3, "Alex", "id", ip, later(120)), LOGIN);
        assert!(!state.signed_in(3));

        let now = later(121);
        for (uuid, address) in [
            ("wrong", ip),
            ("id", None),
            ("id", Some("192.0.2.2".parse().unwrap())),
        ] {
            state
                .login(3, "Alex", "id".into(), Some("longpassword"))
                .unwrap();
            state.leave(3, "Alex", ip, now);
            assert_eq!(state.connect(4, "Alex", uuid, address, now), LOGIN);
            assert!(!state.signed_in(4));
            assert!(state.reconnects.is_empty());
        }
        state.login(4, "Alex", "id".into(), None).unwrap();
        state.leave(4, "Alex", ip, now);
        assert!(state.reconnects.is_empty());
        state
            .login(4, "Alex", "id".into(), Some("longpassword"))
            .unwrap();
        state.leave(4, "Alex", ip, now);
        state.admin("forcelogout", "Alex", None, &[], now).unwrap();
        assert!(state.reconnects.is_empty());
        state
            .login(4, "Alex", "id".into(), Some("longpassword"))
            .unwrap();
        state.leave(4, "Alex", ip, now);
        state
            .admin("forcechangepassword", "Alex", None, &["otherpassword"], now)
            .unwrap();
        assert!(state.reconnects.is_empty());
        state.config.sessions.reconnect_seconds = 0;
        state
            .login(4, "Alex", "id".into(), Some("otherpassword"))
            .unwrap();
        state.leave(4, "Alex", ip, now);
        assert!(state.reconnects.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_login_penalty_survives_reconnect() {
        let dir = std::env::temp_dir().join(format!("auth-penalty-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        state
            .register("Steve", Some("id".into()), "longpassword", None)
            .unwrap();
        state.config.failed_logins.limit = 2;
        state.config.failed_logins.cooldown_seconds = 30;
        let now = Instant::now();
        let attempt = |s: &mut State, cmd, sec| {
            s.authenticate(1, "Steve", "id".into(), cmd, now + Duration::from_secs(sec))
        };
        assert!(attempt(&mut state, "l wrong", 0).is_err());
        assert!(attempt(&mut state, "l wrong", 2).is_err());
        assert!(state.kicks.is_empty());
        state.leave(1, "Steve", None, now);
        assert!(attempt(&mut state, "login wrong", 5).is_err());
        assert_eq!(state.kicks.remove(&1), Some(30));
        assert_eq!(
            attempt(&mut state, "login longpassword", 6),
            Err("Try again in 29s.".into())
        );
        attempt(&mut state, "login longpassword", 35).unwrap();
        assert!(state.locks.failures.is_empty());
        state.config.failed_logins.limit = 0;
        state.disconnect(1);
        assert!(attempt(&mut state, "l wrong", 40).is_err());
        assert!(state.locks.failures.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn limits_survive_restart_and_cover_reconnects() {
        let dir = std::env::temp_dir().join(format!("auth-ip-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("config.yml"),
            "ip_limits: {registrations: 1, logged_in: 1}",
        )
        .unwrap();
        let ip = Some("192.0.2.1".parse().unwrap());
        let other = Some("2001:db8::2".parse().unwrap());
        let now = Instant::now();
        let mut s = State::load(dir.clone()).unwrap();
        s.set_address(1, ip);
        s.authenticate(
            1,
            "Alex",
            "a".into(),
            "register longpassword longpassword",
            now,
        )
        .unwrap();
        drop(s);
        let mut s = State::load(dir.clone()).unwrap();
        s.set_address(2, Some("::ffff:192.0.2.1".parse().unwrap()));
        let register = "register longpassword longpassword";
        assert!(
            s.authenticate(2, "Steve", "b".into(), register, now)
                .unwrap_err()
                .contains("Registration limit")
        );
        assert!(!s.accounts.contains_key("Steve"));
        s.set_address(2, other);
        s.authenticate(
            2,
            "Steve",
            "b".into(),
            register,
            now + Duration::from_secs(3),
        )
        .unwrap();
        s.leave(2, "Steve", other, now);
        s.set_address(1, other);
        s.authenticate(1, "Alex", "a".into(), "l longpassword", now)
            .unwrap();
        s.set_address(3, other);
        assert!(s.connect(3, "Steve", "b", other, now).contains("Too many"));
        assert!(!s.signed_in(3));
        assert!(
            s.authenticate(3, "Steve", "b".into(), "l longpassword", now)
                .is_err()
        );
        assert!(
            s.admin("forcelogin", "Steve", Some((3, "b".into())), &[], now)
                .is_err()
        );
        assert!(s.locks.failures.is_empty());
        s.authenticate(1, "Alex", "a".into(), "logout", now)
            .unwrap();
        s.authenticate(3, "Steve", "b".into(), "login longpassword", now)
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn policy_applies_to_admin_and_change_and_pending_logins_are_revocable() {
        let dir = std::env::temp_dir().join(format!("pea-policy-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("config.toml"),
            "password = {blocked = ['custom-banned']}",
        )
        .unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        for bad in ["Password123", "CUSTOM-banned", "longPlayerName"] {
            assert!(
                s.admin("forceregister", "LongPlayerName", None, &[bad], now)
                    .is_err()
            );
        }
        s.register("Alex", None, "longpassword", None).unwrap();
        assert!(
            s.change("Alex", Some("longpassword"), "Minecraft123", now)
                .is_err()
        );
        assert!(
            s.admin("forcechangepassword", "Alex", None, &["password123"], now)
                .is_err()
        );
        s.join(1, "Alex", now);
        let Action::Verify(check) = s
            .begin(1, "Alex", "id".into(), "l longpassword", now)
            .unwrap()
        else {
            panic!()
        };
        s.leave(1, "Alex", None, now);
        assert!(check.verify().finish(&mut s, now).is_err());
        assert!(!s.signed_in(1));
        fs::remove_file(&s.path).unwrap();
        assert!(s.register("Steve", None, "longpassword", None).is_err());
        assert!(State::load(dir.clone()).is_err());
        assert!(!s.path.exists());
        fs::write(&s.path, b"{}").unwrap();
        assert!(State::load(dir.clone()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
