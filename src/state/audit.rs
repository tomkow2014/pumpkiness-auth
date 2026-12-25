use super::State;
use crate::config::Audit;
use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, net::IpAddr, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const EVENTS: TableDefinition<u64, &[u8]> = TableDefinition::new("events-v1");
const PAGE: usize = 7;

// Only these identifiers, account names, timestamps and optional addresses
// cross the persistence boundary. Never pass command text or error messages.
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Registered,
    Deleted,
    Login,
    Failed,
    Restored,
    Logout,
    Password,
    Locked,
    Enrolled,
    Disabled,
    Regenerated,
    FactorFailed,
    FactorLocked,
    Recovery,
    ForceRegister,
    ForceDelete,
    ForceLogin,
    ForceChallenge,
    ForceLogout,
    ResetPassword,
    ResetFactor,
    RequireFactor,
    UnrequireFactor,
    Unlock,
    UnlockIp,
    AutomaticAttack,
    StartAttack,
    StopAttack,
    EnableShield,
    DisableShield,
    Unblock,
    Backup,
    Restore,
    Import,
    Reload,
}
impl Event {
    fn security(self) -> bool {
        !matches!(
            self,
            Self::Registered | Self::Login | Self::Restored | Self::Logout
        )
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    time: i64,
    event: Event,
    target: Option<String>,
    actor: Option<String>,
    ip: Option<IpAddr>,
}

pub struct Log {
    db: Database,
    // Only this Log writes the table. Mirror committed rows in insertion order
    // so paging never has to decode the entire database under the auth lock.
    rows: VecDeque<(u64, Entry)>,
    next_cleanup: i64,
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

impl Log {
    pub fn open(dir: &Path, cfg: &Audit) -> Option<Self> {
        let path = dir.join("audit.redb");
        if !cfg.enabled && !path.exists() {
            return None;
        }
        let result = (|| -> Result<Self> {
            let mut builder = Database::builder();
            builder.set_cache_size(1 << 20);
            let db = builder.create(path)?;
            let mut rows = VecDeque::new();
            let tx = db.begin_write()?;
            {
                let mut table = tx.open_table(EVENTS)?;
                let excess = table.len()?.saturating_sub(u64::from(cfg.max_entries));
                let cutoff = now() - i64::from(cfg.retention_days) * 86400;
                let mut expired = Vec::new();
                for (index, item) in table.iter()?.enumerate() {
                    let (key, value) = item?;
                    let id = key.value();
                    if (index as u64) < excess {
                        expired.push(id);
                        continue;
                    }
                    let row: Entry = serde_json::from_slice(value.value())?;
                    if row.time < cutoff {
                        expired.push(id)
                    } else {
                        rows.push_back((id, row))
                    }
                }
                for id in expired {
                    table.remove(id)?;
                }
            }
            tx.commit()?;
            Ok(Self {
                rows,
                db,
                next_cleanup: now() + 3600,
            })
        })();
        result
            .map_err(|e| crate::log_error(&format!("Cannot open audit log: {e}")))
            .ok()
    }

    fn write(&mut self, entry: Option<Entry>, cfg: &Audit, time: i64) -> Result<()> {
        let cutoff = time - i64::from(cfg.retention_days) * 86400;
        let excess = (self.rows.len() + usize::from(entry.is_some()))
            .saturating_sub(cfg.max_entries as usize);
        let remove = self
            .rows
            .iter()
            .take_while(|(_, row)| row.time < cutoff)
            .count()
            .max(excess);
        // Full maintenance also covers out-of-order timestamps after a clock correction.
        let cleanup = entry.is_none();
        let stale = cleanup
            && self
                .rows
                .iter()
                .skip(remove)
                .any(|(_, row)| row.time < cutoff);
        if remove == 0 && !stale && cleanup {
            self.next_cleanup = time + 3600;
            return Ok(());
        }
        let id = self.rows.back().map_or(1, |(key, _)| key.saturating_add(1));
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(EVENTS)?;
            for (key, _) in self.rows.iter().take(remove) {
                table.remove(*key)?;
            }
            if stale {
                for (key, row) in self.rows.iter().skip(remove) {
                    if row.time < cutoff {
                        table.remove(*key)?;
                    }
                }
            }
            if let Some(row) = &entry
                && table
                    .insert(id, serde_json::to_vec(row)?.as_slice())?
                    .is_some()
            {
                return Err("Duplicate audit ID".into());
            }
        }
        tx.commit()?;
        self.rows.drain(..remove);
        if stale {
            self.rows.retain(|(_, row)| row.time >= cutoff);
        }
        if let Some(row) = entry {
            self.rows.push_back((id, row));
        }
        if cleanup {
            self.next_cleanup = time + 3600;
        }
        Ok(())
    }

    fn read(&self, query: &Query, show_ips: bool, lang: &str, cutoff: i64) -> Result<String> {
        let mut rows = Vec::with_capacity(PAGE);
        let mut count = 0;
        for (_, row) in self.rows.iter().rev() {
            if row.time < cutoff {
                continue;
            }
            let matches = |s: &Option<String>| s.as_deref() == query.name.as_deref();
            if query.global && !row.event.security() {
                continue;
            }
            if query.name.is_some()
                && !(matches(&row.target)
                    || (query.global && row.actor.is_some() && matches(&row.actor)))
            {
                continue;
            }
            if count / PAGE == query.page - 1 {
                rows.push(row)
            }
            count += 1;
        }
        let render = |key: &str, args: &[(&str, &str)]| crate::locale::translate(lang, key, args);
        let pages = count.div_ceil(PAGE).max(1);
        let title = render(
            if query.global {
                "audit.title"
            } else {
                "audit.history"
            },
            &[],
        );
        let mut out = render(
            "audit.header",
            &[
                ("title", &title),
                (
                    "player",
                    &query
                        .name
                        .as_ref()
                        .map(|n| format!(" {n}"))
                        .unwrap_or_default(),
                ),
                ("page", &query.page.to_string()),
                ("pages", &pages.to_string()),
            ],
        );
        if rows.is_empty() {
            return Ok(render("audit.empty", &[]));
        }
        for row in rows {
            let key = serde_json::to_value(row.event)?;
            let label = render(&format!("audit.events.{}", key.as_str().unwrap()), &[]);
            let time = jiff::Timestamp::from_second(row.time)?
                .strftime("%m-%d %H:%M:%S")
                .to_string();
            let mut details = label;
            if query.global
                && let Some(name) = &row.target
            {
                details = format!("{name} · {details}")
            }
            if let Some(actor) = &row.actor {
                let actor = if actor.is_empty() {
                    render("audit.console", &[])
                } else {
                    actor.clone()
                };
                details = render("audit.by", &[("event", &details), ("actor", &actor)]);
            }
            if show_ips && let Some(ip) = row.ip {
                details.push_str(&format!(" · {ip}"))
            }
            out.push('\n');
            out.push_str(&render(
                "audit.row",
                &[("time", &time), ("event", &details)],
            ));
        }
        Ok(out)
    }
}

struct Query {
    global: bool,
    name: Option<String>,
    page: usize,
}
impl Query {
    fn parse(global: bool, input: &str) -> std::result::Result<Self, String> {
        let usage = if global {
            "Usage: /pea audit [player] [page]"
        } else {
            "Usage: /pea history <player> [page]"
        };
        let args = input.split_whitespace().collect::<Vec<_>>();
        let (name, num) = match args.as_slice() {
            [] if global => (None, "1"),
            [n] if global && n.bytes().all(|c| c.is_ascii_digit()) => (None, *n),
            [n] => (Some(n.to_string()), "1"),
            [n, p] => (Some(n.to_string()), *p),
            _ => return Err(usage.into()),
        };
        let page = num.parse::<usize>().ok().filter(|v| *v > 0).ok_or(usage)?;
        Ok(Self { global, name, page })
    }
}

impl State {
    pub fn audit_cleanup(&mut self, force: bool) {
        if let Some(log) = &mut self.audit {
            let time = now();
            if (force || time >= log.next_cleanup)
                && let Err(e) = log.write(None, &self.config.audit, time)
            {
                log.next_cleanup = time + 3600;
                crate::log_error(&format!("Cannot prune audit log: {e}"));
            }
        }
    }
    pub fn record(
        &mut self,
        event: Event,
        target: Option<&str>,
        actor: Option<&str>,
        ip: Option<IpAddr>,
    ) {
        let cfg = &self.config.audit;
        if !cfg.enabled {
            return;
        }
        if let Some(log) = &mut self.audit {
            let time = now();
            let row = Entry {
                time,
                event,
                target: target.map(str::to_owned),
                actor: actor.map(str::to_owned),
                ip: ip.filter(|_| cfg.record_ips),
            };
            if let Err(e) = log.write(Some(row), cfg, time) {
                crate::log_error(&format!("Cannot record audit event: {e}"));
            }
        }
    }
    pub fn personal(&mut self, event: Event, name: &str, id: u32) {
        self.record(event, Some(name), None, self.addresses.get(&id).copied());
    }
    pub fn history(
        &self,
        global: bool,
        input: &str,
        lang: &str,
    ) -> std::result::Result<String, String> {
        let query = Query::parse(global, input)?;
        if !self.config.audit.enabled {
            return Err("Audit logging is disabled.".into());
        }
        let unavailable = "Audit log unavailable.";
        self.audit
            .as_ref()
            .ok_or(unavailable)?
            .read(
                &query,
                self.config.audit.record_ips && self.config.administration.show_ips,
                lang,
                now() - i64::from(self.config.audit.retention_days) * 86400,
            )
            .map_err(|e| {
                crate::log_error(&format!("Cannot read audit log: {e}"));
                unavailable.into()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn syntax_and_numeric_player_names() {
        assert!(Query::parse(false, "").is_err());
        assert!(Query::parse(false, "Alex 0").is_err());
        assert!(Query::parse(true, "Alex 1 extra").is_err());
        assert_eq!(Query::parse(true, "2").unwrap().page, 2);
        assert_eq!(
            Query::parse(true, "123 1").unwrap().name.as_deref(),
            Some("123")
        );
    }

    #[test]
    fn pruning_survives_restart_and_clock_corrections() {
        let dir = std::env::temp_dir().join(format!("audit-retention-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut cfg = Audit {
            max_entries: 3,
            retention_days: 30,
            ..Audit::default()
        };
        let mut log = Log::open(&dir, &cfg).unwrap();
        let time = now();
        for (name, age) in [("First", 0), ("Second", 0), ("Older", 2), ("Last", 0)] {
            let row = Entry {
                time: time - age * 86400,
                event: Event::Login,
                target: Some(name.into()),
                actor: None,
                ip: None,
            };
            log.write(Some(row), &cfg, time).unwrap();
        }
        assert_eq!(log.rows.len(), 3);
        assert_eq!(
            log.rows.front().unwrap().1.target.as_deref(),
            Some("Second")
        );
        cfg.retention_days = 1;
        log.write(None, &cfg, time).unwrap();
        assert_eq!(log.rows.len(), 2);
        drop(log);
        let log = Log::open(&dir, &cfg).unwrap();
        let names = log
            .rows
            .iter()
            .map(|(_, row)| row.target.as_deref().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(names, ["Second", "Last"]);
        drop(log);
        cfg.max_entries = 1;
        let log = Log::open(&dir, &cfg).unwrap();
        assert_eq!(log.rows.len(), 1);
        assert_eq!(log.rows[0].1.target.as_deref(), Some("Last"));
        drop(log);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn expiry_paging_and_ip_visibility() {
        let dir = std::env::temp_dir().join(format!("audit-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        let ip = "192.0.2.41".parse().unwrap();
        state.config.administration.show_ips = true;
        state.record(Event::Failed, Some("Alex"), None, Some(ip));
        assert!(
            !state
                .history(false, "Alex", "")
                .unwrap()
                .contains("192.0.2.41")
        );
        state.config.audit.record_ips = true;
        for _ in 0..PAGE {
            state.record(Event::Login, Some("Alex"), None, Some(ip));
        }
        let page = state.history(false, "Alex", "").unwrap();
        assert!(
            page.contains("1/2") && page.contains("192.0.2.41") && !page.contains("Failed login")
        );
        assert!(
            state
                .history(false, "Alex 2", "")
                .unwrap()
                .contains("Failed login")
        );
        assert!(
            state
                .history(true, "", "")
                .unwrap()
                .contains("Failed login")
        );
        state.config.administration.show_ips = false;
        assert!(
            !state
                .history(false, "Alex", "")
                .unwrap()
                .contains("192.0.2.41")
        );
        state
            .audit
            .as_mut()
            .unwrap()
            .write(None, &state.config.audit, now() + 31 * 86400)
            .unwrap();
        assert_eq!(
            state.history(false, "Alex", "").unwrap(),
            "No events on this page."
        );
        drop(state);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
#[test]
#[ignore = "run in release mode to measure audit query latency"]
fn audit_query_benchmark() {
    let dir = std::env::temp_dir().join(format!("audit-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = Audit::default();
    {
        let log = Log::open(&dir, &cfg).unwrap();
        let tx = log.db.begin_write().unwrap();
        {
            let mut table = tx.open_table(EVENTS).unwrap();
            for i in 0..10000 {
                let row = Entry {
                    time: now(),
                    event: if i % 5 == 0 {
                        Event::Failed
                    } else {
                        Event::Login
                    },
                    target: Some(format!("Player{}", i % 200)),
                    actor: None,
                    ip: None,
                };
                table
                    .insert(i, serde_json::to_vec(&row).unwrap().as_slice())
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let start = std::time::Instant::now();
    let log = Log::open(&dir, &cfg).unwrap();
    eprintln!("open {:?}", start.elapsed());
    for (global, input, expected) in [
        (true, "", "1/286"),
        (false, "Player17", "1/8"),
        (false, "Absent", "No events"),
    ] {
        let query = Query::parse(global, input).unwrap();
        assert!(log.read(&query, false, "", 0).unwrap().contains(expected));
        let start = std::time::Instant::now();
        for _ in 0..100 {
            std::hint::black_box(log.read(&query, false, "", 0).unwrap());
        }
        eprintln!("{input:?} mean {:?}", start.elapsed() / 100);
    }
    drop(log);
    std::fs::remove_dir_all(dir).unwrap();
}
