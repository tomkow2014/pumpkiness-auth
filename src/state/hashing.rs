//! Reserve under the state lock, compute without it, then revalidate before committing.
use super::*;
use std::sync::{Arc, Weak};

const CHANGED: &str = "Login state changed. Please retry.";

// A cancelled hash still consumes memory until its owner drops the ticket.
// Weak identity also prevents a late completion from consuming a newer login.
pub(super) type Ticket = Arc<()>;
pub(super) struct Pending {
    ticket: Weak<()>,
    entity: Option<u32>,
    actor: Option<u32>,
    key: String,
    pub(super) cancelled: bool,
}
impl Pending {
    pub(super) fn alive(&self) -> bool {
        self.ticket.strong_count() != 0
    }
}

#[derive(Clone, Copy)]
pub(super) enum Origin {
    Player,
    Admin(Option<u32>),
}

pub struct Write<'a> {
    ticket: Ticket,
    name: String,
    key: String,
    entity: Option<u32>,
    ip: Option<IpAddr>,
    origin: Origin,
    account: Account,
    registration: bool,
    old: Option<&'a str>,
    password: &'a str,
}

pub enum Computed<'a> {
    Done(&'static str),
    Login(Checked<'a>),
    Write(Box<Write<'a>>, Result<(), String>),
}

impl<'a> Action<'a> {
    pub fn resolve<'g>(
        self,
        gate: &'g crate::Gate,
        mut guard: std::sync::MutexGuard<'g, State>,
    ) -> (
        std::sync::MutexGuard<'g, State>,
        Result<&'static str, String>,
    ) {
        if let Self::Done(msg) = self {
            return (guard, Ok(msg));
        }
        drop(guard);
        let computed = self.compute();
        guard = gate.0.lock().unwrap();
        let result = computed.finish(&mut guard, Instant::now());
        (guard, result)
    }

    pub(super) fn compute(self) -> Computed<'a> {
        match self {
            Action::Done(msg) => Computed::Done(msg),
            Action::Verify(check) => Computed::Login(check.verify()),
            Action::Write(mut job) => {
                let result = job
                    .old
                    .map_or(Ok(()), |old| job.account.verify(old))
                    .and_then(|()| job.account.set_password(job.password));
                Computed::Write(job, result)
            }
        }
    }
}

impl Computed<'_> {
    pub fn finish(self, state: &mut State, now: Instant) -> Result<&'static str, String> {
        match self {
            Self::Done(msg) => Ok(msg),
            Self::Login(check) => check.finish(state, now),
            Self::Write(job, result) => job.finish(state, result, now),
        }
    }
}

impl State {
    pub(super) fn check_idle(&self, id: u32) -> Result<(), String> {
        if self
            .pending_hashes
            .iter()
            .any(|p| p.entity == Some(id) && !p.cancelled && p.alive())
        {
            return Err("Already checking your password.".into());
        }
        Ok(())
    }
    pub(super) fn ticket(&mut self, entity: Option<u32>, key: &str, actor: Option<u32>) -> Ticket {
        let ticket = Arc::new(());
        self.pending_hashes.push(Pending {
            ticket: Arc::downgrade(&ticket),
            entity,
            actor,
            key: key.into(),
            cancelled: false,
        });
        ticket
    }
    pub(super) fn cancel_hashes(&mut self, id: u32) {
        for task in &mut self.pending_hashes {
            if task.entity == Some(id) || task.actor == Some(id) {
                task.cancelled = true;
            }
        }
    }
    pub(super) fn invalidate_account(&mut self, name: &str) {
        for task in &mut self.pending_hashes {
            if task.key == name {
                task.cancelled = true;
            }
        }
    }
    pub(super) fn accept(&mut self, ticket: &Ticket) -> bool {
        let token = Arc::downgrade(ticket);
        let Some(index) = self
            .pending_hashes
            .iter()
            .position(|p| p.ticket.ptr_eq(&token))
        else {
            return false;
        };
        !self.pending_hashes.swap_remove(index).cancelled
    }

    pub(super) fn prepare_registration<'a>(
        &mut self,
        name: &str,
        uuid: Option<String>,
        password: &'a str,
        entity: Option<u32>,
        origin: Origin,
    ) -> Result<Action<'a>, String> {
        let registration_ip = self.registration_ip(name, uuid.as_ref(), entity)?;
        self.config.password.check_new(name, password)?;
        if let Err(e) = self.reserve(1) {
            if matches!(origin, Origin::Player) {
                self.retries.remove(name);
            }
            return Err(e);
        }
        let account = Account {
            factor: None,
            require_factor: false,
            registered: None,
            last_login: None,
            last_ip: None,
            uuid,
            registration_ip,
            exact_name: true,
            imported: None,
            salt: [0; 16],
            hash: [0; 32],
        };
        Ok(Action::Write(Box::new(Write {
            ticket: self.ticket(entity, name, origin.actor()),
            entity,
            origin,
            account,
            name: name.into(),
            key: name.into(),
            ip: entity.and_then(|id| self.addresses.get(&id).copied()),
            registration: true,
            old: None,
            password,
        })))
    }

    pub(super) fn prepare_change<'a>(
        &mut self,
        name: &str,
        old: Option<&'a str>,
        password: &'a str,
        entity: Option<u32>,
        origin: Origin,
        now: Instant,
    ) -> Result<Action<'a>, String> {
        let key = self
            .lookup(name)
            .ok_or("No account for that name.")?
            .to_owned();
        self.config.password.check_new(name, password)?;
        if old.is_some() {
            self.throttle(&key, now, self.config.cooldowns.login_seconds)?;
        }
        if let Err(e) = self.reserve(if old.is_some() { 2 } else { 1 }) {
            if old.is_some() {
                self.retries.remove(&key);
            }
            return Err(e);
        }
        Ok(Action::Write(Box::new(Write {
            ticket: self.ticket(entity, &key, origin.actor()),
            entity,
            origin,
            account: self.accounts[&key].clone(),
            name: name.into(),
            key,
            ip: entity.and_then(|id| self.addresses.get(&id).copied()),
            registration: false,
            old,
            password,
        })))
    }
}
impl Origin {
    fn actor(self) -> Option<u32> {
        match self {
            Self::Player => None,
            Self::Admin(actor) => actor,
        }
    }
}

impl Write<'_> {
    fn finish(
        mut self,
        s: &mut State,
        result: Result<(), String>,
        now: Instant,
    ) -> Result<&'static str, String> {
        if !s.accept(&self.ticket)
            || self.entity.and_then(|id| s.addresses.get(&id).copied()) != self.ip
            || self.origin.actor().is_some_and(|id| !s.signed_in(id))
        {
            return Err(CHANGED.into());
        }
        result?;
        let player = matches!(self.origin, Origin::Player);
        if player {
            let id = self.entity.ok_or(CHANGED)?;
            if s.expired(id, now)
                || s.signed_in(id) == self.registration
                || s.captchas.contains_key(&id)
                || s.factor_prompt(id).is_some()
            {
                return Err(CHANGED.into());
            }
            if self.registration {
                s.registration_allowed(now)?;
                s.check_capacity(id)?;
            }
        }
        if self.registration {
            self.account.registration_ip =
                s.registration_ip(&self.name, self.account.uuid.as_ref(), self.entity)?;
            self.account.registered = Some(administration::timestamp());
            s.save_registration(&self.name, self.account)?;
        } else {
            s.save_change(self.key, self.account)?;
        }
        if !player {
            if let Some(id) = self.entity {
                s.join(id, &self.name, now);
            }
            return Ok(if self.registration {
                "Account registered. Sign in with /login <password>."
            } else {
                "Password reset. Sign in with /login <password>."
            });
        }
        let id = self.entity.unwrap();
        if self.registration {
            s.personal(Event::Registered, &self.name, id);
            if s.required(id, &s.accounts[&self.name]) {
                s.challenge(id, &self.name, false, true, now);
                return Ok(two_factor::ENROLL);
            }
            s.waiting.remove(&id);
            s.deadlines.remove(&id);
            s.feed.methods.insert(id, "registration");
            s.sessions.insert(id, Session::Authenticated);
            Ok("Registered and signed in.")
        } else {
            s.personal(Event::Password, &self.name, id);
            s.visuals.forms.remove(&id);
            s.factors.clear(id);
            s.sessions.insert(id, Session::NonResumable);
            Ok("Password changed.")
        }
    }
}

// Sensitive actions must finish the password check before touching setup keys,
// recovery codes or deletion confirmations. Keep immediate replies under the
// original guard and release it only when a password actually needs checking.
type Resume<'a, T> = Box<dyn FnOnce(&mut State, Instant) -> Result<T, String> + Send + 'a>;
pub struct Recheck<'a, T> {
    ticket: Ticket,
    id: u32,
    name: String,
    ip: Option<IpAddr>,
    account: Account,
    password: &'a str,
    resume: Resume<'a, T>,
}
pub enum Step<'a, T> {
    Ready(T),
    Verify(Box<Recheck<'a, T>>),
}
impl State {
    pub(super) fn recheck<'a, T>(
        &mut self,
        id: u32,
        name: &str,
        password: &'a str,
        now: Instant,
        resume: impl FnOnce(&mut State, Instant) -> Result<T, String> + Send + 'a,
    ) -> Result<Step<'a, T>, String> {
        self.check_idle(id)?;
        self.throttle(name, now, self.config.cooldowns.login_seconds)?;
        if let Err(e) = self.reserve(1) {
            self.retries.remove(name);
            return Err(e);
        }
        Ok(Step::Verify(Box::new(Recheck {
            ticket: self.ticket(Some(id), name, None),
            id,
            name: name.into(),
            ip: self.addresses.get(&id).copied(),
            account: self.accounts[name].clone(),
            password,
            resume: Box::new(resume),
        })))
    }
}
impl<T> Recheck<'_, T> {
    fn finish(
        self,
        state: &mut State,
        result: Result<(), String>,
        now: Instant,
    ) -> Result<T, String> {
        if !state.accept(&self.ticket)
            || state.expired(self.id, now)
            || state.addresses.get(&self.id).copied() != self.ip
        {
            return Err(CHANGED.into());
        }
        result?;
        state.retries.remove(&self.name);
        (self.resume)(state, now)
    }
}
impl<T> Step<'_, T> {
    pub fn resolve<'g>(
        self,
        gate: &'g crate::Gate,
        mut guard: std::sync::MutexGuard<'g, State>,
    ) -> (std::sync::MutexGuard<'g, State>, Result<T, String>) {
        match self {
            Self::Ready(reply) => (guard, Ok(reply)),
            Self::Verify(job) => {
                drop(guard);
                let result = job.account.verify(job.password);
                guard = gate.0.lock().unwrap();
                let reply = job.finish(&mut guard, result, Instant::now());
                (guard, reply)
            }
        }
    }
    #[cfg(test)]
    pub(super) fn run(self, s: &mut State, now: Instant) -> Result<T, String> {
        match self {
            Self::Ready(reply) => Ok(reply),
            Self::Verify(job) => {
                let result = job.account.verify(job.password);
                job.finish(s, result, now)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Barrier, Mutex};

    const REGISTER: &str = "register test-only-123 test-only-123";
    fn fixture(label: &str) -> (PathBuf, State) {
        let dir = std::env::temp_dir().join(format!("auth-hashes-{label}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        state.config.failed_logins.hashes_per_second = 0;
        state.config.cooldowns.login_seconds = 0;
        state.config.cooldowns.register_seconds = 0;
        (dir, state)
    }

    #[test]
    fn concurrent_registrations_recheck_shared_limits() {
        let (dir, mut s) = fixture("capacity");
        s.config.ip_limits.registrations = 1;
        let now = Instant::now();
        for id in 1..=3 {
            s.set_address(id, Some("192.0.2.1".parse().unwrap()));
        }
        let a = s.begin(1, "Alice", "a".into(), REGISTER, now).unwrap();
        assert!(
            matches!(s.begin(1,"Alice","a".into(),REGISTER,now),Err(e) if e.contains("Already checking"))
        );
        let b = s.begin(2, "Bob", "b".into(), REGISTER, now).unwrap();
        assert!(matches!(s.begin(3,"Sam","c".into(),REGISTER,now),Err(e) if e.contains("busy")));
        let barrier = Barrier::new(2);
        let state = Mutex::new(s);
        std::thread::scope(|scope| {
            let run = |action: Action<'static>| {
                barrier.wait();
                let result = action.compute();
                barrier.wait();
                result.finish(&mut state.lock().unwrap(), Instant::now())
            };
            let first = scope.spawn(move || run(a));
            let second = run(b);
            let replies = [first.join().unwrap(), second];
            assert_eq!(replies.iter().filter(|r| r.is_ok()).count(), 1);
            assert!(
                replies
                    .iter()
                    .any(|r| matches!(r,Err(e) if e.contains("Registration limit")))
            );
        });
        let state = state.into_inner().unwrap();
        assert_eq!(state.accounts.len(), 1);
        assert_eq!(state.sessions.len(), 1);
        assert_eq!(state.activity.registrations, 1);
        drop(state);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancelled_work_cannot_consume_a_reused_entity_or_release_capacity_early() {
        let (dir, mut s) = fixture("reuse");
        let now = Instant::now();
        let first = s.begin(1, "Alice", "a".into(), REGISTER, now).unwrap();
        s.leave(1, "Alice", None, now);
        s.join(1, "Bob", now);
        let second = s.begin(1, "Bob", "b".into(), REGISTER, now).unwrap();
        assert!(matches!(s.begin(2,"Sam","c".into(),REGISTER,now),Err(e) if e.contains("busy")));
        assert_eq!(first.compute().finish(&mut s, now).unwrap_err(), CHANGED);
        assert!(s.check_idle(1).is_err());
        second.compute().finish(&mut s, now).unwrap();
        assert!(s.signed_in(1) && !s.accounts.contains_key("Alice"));
        let dropped = s.begin(2, "Sam", "c".into(), REGISTER, now).unwrap();
        drop(dropped);
        assert!(s.check_idle(2).is_ok());
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reset_and_reload_invalidate_uncommitted_writes() {
        let (dir, mut s) = fixture("reset");
        let now = Instant::now();
        s.authenticate(1, "Alice", "a".into(), REGISTER, now)
            .unwrap();
        let change = s
            .begin(
                1,
                "Alice",
                "a".into(),
                "changepassword test-only-123 test-only-456",
                now,
            )
            .unwrap();
        s.admin(
            "forcechangepassword",
            "Alice",
            Some((1, "a".into())),
            &["test-only-789"],
            now,
        )
        .unwrap();
        assert_eq!(change.compute().finish(&mut s, now).unwrap_err(), CHANGED);
        assert!(!s.signed_in(1));
        s.accounts["Alice"].verify("test-only-789").unwrap();
        let pending = s.begin(2, "Bob", "b".into(), REGISTER, now).unwrap();
        s.reload().unwrap();
        assert_eq!(pending.compute().finish(&mut s, now).unwrap_err(), CHANGED);
        assert!(!s.accounts.contains_key("Bob"));
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn expired_or_disconnected_sensitive_requests_do_not_commit() {
        let (dir, mut s) = fixture("sensitive");
        let now = Instant::now();
        s.authenticate(1, "Alice", "a".into(), REGISTER, now)
            .unwrap();
        s.config.administration.allow_unregister = true;
        let pending = s
            .begin_unregister(Some(1), "Alice", false, "test-only-123", now)
            .unwrap();
        s.leave(1, "Alice", None, now);
        assert_eq!(pending.run(&mut s, now).unwrap_err(), CHANGED);
        assert!(s.confirmations.is_empty());
        s.join(2, "Bob", now);
        let pending = s.begin(2, "Bob", "b".into(), REGISTER, now).unwrap();
        assert!(
            pending
                .compute()
                .finish(&mut s, now + Duration::from_secs(1000))
                .is_err()
        );
        assert!(!s.accounts.contains_key("Bob"));
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "native lock availability measurement under scrypt load"]
    fn password_lock_benchmark() {
        let (dir, s) = fixture("lock-bench");
        let gate = crate::Gate(Arc::new(Mutex::new(s)));
        for command in [REGISTER, "changepassword test-only-123 test-only-456"] {
            let start = Instant::now();
            let mut reads = 0;
            std::thread::scope(|scope| {
                let worker = scope.spawn(|| {
                    let mut state = gate.0.lock().unwrap();
                    let action = state
                        .begin(1, "Alice", "a".into(), command, Instant::now())
                        .unwrap();
                    let (_state, result) = action.resolve(&gate, state);
                    result.unwrap();
                });
                while !worker.is_finished() {
                    if let Ok(state) = gate.0.try_lock()
                        && state.check_idle(1).is_err()
                    {
                        std::hint::black_box(state.signed_in(1));
                        reads += 1;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                worker.join().unwrap();
            });
            eprintln!(
                "{}: {:?}, {reads} successful lock probes during work",
                command.split_whitespace().next().unwrap(),
                start.elapsed()
            );
            assert!(reads > 0);
        }
        drop(gate);
        fs::remove_dir_all(dir).unwrap();
    }
}
