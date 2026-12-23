use super::*;
use crate::state::State;
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(in crate::state) struct Schedule {
    next: Option<Instant>,
    confirm: Option<(String, String, Instant)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive<T> {
    version: u32,
    id: String,
    sha256: String,
    data: T,
}

pub(super) fn digest(data: &Snapshot) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(data)?)))
}
fn valid(id: &str) -> bool {
    id.split_once('-').is_some_and(|(ts, kind)| {
        ts.len() == 13
            && ts.bytes().all(|b| b.is_ascii_digit())
            && matches!(kind, "auto" | "manual" | "safety" | "migration")
    })
}
fn stamp(id: &str) -> Result<jiff::Timestamp> {
    if !valid(id) {
        return Err("Invalid backup ID".into());
    }
    Ok(jiff::Timestamp::from_millisecond(id[..13].parse()?)?)
}
fn path(dir: &Path, id: &str) -> Result<PathBuf> {
    if !valid(id) {
        return Err("Invalid backup ID".into());
    }
    Ok(dir.join("backups").join(format!("{id}.json")))
}
fn ids(dir: &Path) -> Result<Vec<String>> {
    let folder = dir.join("backups");
    if !folder.try_exists()? {
        return Ok(vec![]);
    }
    let mut ids = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            && valid(id)
            && entry.file_type()?.is_file()
        {
            ids.push(id.to_owned());
        }
    }
    ids.sort_unstable_by(|a, b| b.cmp(a));
    Ok(ids)
}
fn decode(dir: &Path, file: &Path, id: &str) -> Result<Snapshot> {
    let archive: Archive<Snapshot> = serde_json::from_slice(&fs::read(file)?)?;
    if archive.version != 1 || archive.id != id || archive.sha256 != digest(&archive.data)? {
        return Err("Invalid backup checksum or format".into());
    }
    archive.data.validate(dir)?;
    Ok(archive.data)
}
pub(super) fn read(dir: &Path, id: &str) -> Result<Snapshot> {
    decode(dir, &path(dir, id)?, id)
}
pub(super) fn write(dir: &Path, data: &Snapshot, kind: &str) -> Result<String> {
    fs::create_dir_all(dir.join("backups"))?;
    let mut ts = jiff::Timestamp::now().as_millisecond();
    let (id, file) = loop {
        let id = format!("{ts}-{kind}");
        let file = path(dir, &id)?;
        if !file.try_exists()? {
            break (id, file);
        }
        ts += 1;
    };
    let tmp = file.with_extension("tmp");
    let hash = digest(data)?;
    let mut out = std::io::BufWriter::new(fs::File::create(&tmp)?);
    serde_json::to_writer(
        &mut out,
        &Archive {
            version: 1,
            id: id.clone(),
            sha256: hash.clone(),
            data,
        },
    )?;
    out.flush()?;
    out.get_ref().sync_all()?;
    drop(out);
    let checked = decode(dir, &tmp, &id)?;
    if digest(&checked)? != hash {
        return Err("Backup verification failed".into());
    }
    fs::rename(tmp, file)?;
    Ok(id)
}
pub(super) fn pending(db: &Database) -> Result<Option<(String, String)>> {
    let t = db.begin_read()?.open_table(META)?;
    Ok(t.get("restore")?
        .map(|v| serde_json::from_str(v.value()))
        .transpose()?)
}
impl State {
    fn backup_dir(&self) -> &Path {
        self.path.parent().unwrap()
    }
    fn create_backup(&self, kind: &str) -> Result<String> {
        if !self.store.available() {
            return Err("Database unavailable".into());
        }
        let dir = self.backup_dir();
        let data = Snapshot::read(&self.store.db)?;
        let id = write(dir, &data, kind)?;
        let pinned = pending(&self.store.db)?.map(|(id, _)| id);
        for old in ids(dir)?
            .into_iter()
            .filter(|x| x.ends_with(kind) && x != &id && Some(x) != pinned.as_ref())
            .skip(self.config.backups.keep - 1)
        {
            fs::remove_file(path(dir, &old)?)?;
        }
        Ok(id)
    }
    fn scheduled(&mut self, now: Instant, wall: i64) -> Result<()> {
        let interval = Duration::from_secs(u64::from(self.config.backups.interval_hours) * 3600);
        let dir = self.backup_dir();
        if let Some(id) = ids(dir)?.into_iter().find(|id| id.ends_with("-auto")) {
            let age = wall - stamp(&id)?.as_millisecond();
            if age >= 0 && age < interval.as_millis() as i64 {
                self.backups.next = Some(now + interval - Duration::from_millis(age as u64));
                return Ok(());
            }
            if let Ok(last) = read(dir, &id)
                && digest(&last)? == digest(&Snapshot::read(&self.store.db)?)?
            {
                self.backups.next = Some(now + interval);
                return Ok(());
            }
        }
        self.create_backup("auto")?;
        self.backups.next = Some(now + interval);
        Ok(())
    }
    pub fn backup_tick(&mut self, now: Instant) {
        if !self.config.backups.enabled || self.backups.next.is_some_and(|t| now < t) {
            return;
        }
        if let Err(e) = self.scheduled(now, jiff::Timestamp::now().as_millisecond()) {
            self.backups.next = Some(now + Duration::from_secs(300));
            crate::log_error(&format!("Automatic backup failed: {e}"));
        }
    }
    pub fn backup_ids(&self) -> Vec<String> {
        ids(self.backup_dir()).unwrap_or_default()
    }
    pub fn backup(
        &mut self,
        console: bool,
        input: &str,
        now: Instant,
    ) -> std::result::Result<String, String> {
        let args = input.split_whitespace().collect::<Vec<_>>();
        if args.first() == Some(&"restore") && !console {
            return Err("Only the console can restore backups.".into());
        }
        let folder = self.backup_dir().to_owned();
        let dir = folder.as_path();
        let describe = |id: &str| -> Result<String> {
            let size = fs::metadata(path(dir, id)?)?.len();
            Ok(format!(
                "{id} • {} • {size} bytes",
                stamp(id)?.strftime("%Y-%m-%d %H:%M:%S UTC")
            ))
        };
        let result: Result<String> = (|| match args.as_slice() {
            [] => Ok(format!("Backup created: {}", self.create_backup("manual")?)),
            ["list"] => {
                let items = ids(dir)?
                    .iter()
                    .map(|id| describe(id))
                    .collect::<Result<Vec<_>>>()?;
                Ok(if items.is_empty() {
                    "No backups found.".into()
                } else {
                    items.join("\n")
                })
            }
            ["info", id] => Ok(format!(
                "{} • Accounts: {} • Integrity verified.",
                describe(id)?,
                read(dir, id)?.accounts.len()
            )),
            ["restore", id] | ["restore", id, "confirm"] => {
                let data = read(dir, id)?;
                let hash = digest(&data)?;
                if args.len() == 2 {
                    self.backups.confirm =
                        Some((id.to_string(), hash, now + Duration::from_secs(30)));
                    return Ok(format!(
                        "Restore {} accounts on next startup, replacing current passwords and 2FA data. Confirm within 30s with /pea backup restore {id} confirm.",
                        data.accounts.len()
                    ));
                }
                if !self
                    .backups
                    .confirm
                    .take()
                    .is_some_and(|(selected, checked, until)| {
                        selected == *id && checked == hash && now < until
                    })
                {
                    return Err("Request the restore again before confirming.".into());
                }
                self.store
                    .set_meta("restore", &serde_json::to_string(&(id, hash))?)?;
                Ok(format!("Restore scheduled for next startup: {id}"))
            }
            ["restore", ..] => Err("Usage: /pea backup restore <id> [confirm]".into()),
            ["info", ..] => Err("Usage: /pea backup info <id>".into()),
            _ => Err("Usage: /pea backup [list|info <id>|restore <id>]".into()),
        })();
        result.map_err(|e| {
            crate::log_error(&format!("Backup command: {e}"));
            if console || e.to_string().starts_with("Usage:") {
                e.to_string()
            } else {
                "Backup unavailable. Check the backup ID or server log.".into()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_data_rotation_and_persisted_lockouts() {
        let dir = std::env::temp_dir().join(format!("pea-rotation-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("config.toml"), "[backups]\nenabled=false\nkeep=1").unwrap();
        let now = Instant::now();
        let mut s = State::load(dir.clone()).unwrap();
        s.backup_tick(now);
        assert!(s.backup_ids().is_empty());
        s.config.backups.enabled = true;
        s.backup_tick(now);
        let first = s.backup_ids();
        assert_eq!(first.len(), 1);
        let wall = stamp(&first[0]).unwrap().as_millisecond() + 86_400_000;
        s.scheduled(now, wall).unwrap();
        assert_eq!(first, s.backup_ids());
        s.store
            .set_meta("factor_lockouts", r#"{"name:Alex":2100000000000}"#)
            .unwrap();
        s.scheduled(now, wall).unwrap();
        assert_eq!(s.backup_ids().len(), 1);
        assert_ne!(first, s.backup_ids());
        let id = s.backup_ids().pop().unwrap();
        assert_eq!(
            read(&dir, &id).unwrap().factor_lockouts["name:Alex"],
            2100000000000
        );
        assert!(s.backup(true, "info ../../config", now).is_err());
        s.backup(true, &format!("restore {id}"), now).unwrap();
        assert!(
            s.backup(
                true,
                &format!("restore {id} confirm"),
                now + Duration::from_secs(31)
            )
            .is_err()
        );
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }
}
