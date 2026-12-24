use super::{Account, Factors};
use crate::config::Backups;
use redb::{Database, ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

mod backup;
pub(super) use backup::Schedule;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const ROWS: TableDefinition<&str, &[u8]> = TableDefinition::new("accounts-v1");
const META: TableDefinition<&str, &str> = TableDefinition::new("metadata-v1");
const FILE: &str = "auth.redb";
const MARKER: &str = "auth.initialized";
type Entries = BTreeMap<String, u64>;

#[derive(Clone)]
pub(crate) struct Store {
    db: Arc<Database>,
    path: PathBuf,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    accounts: BTreeMap<String, Account>,
    lockouts: Entries,
    factor_lockouts: Entries,
}

fn legacy(dir: &Path) -> Result<Snapshot> {
    let file = dir.join("accounts-v1.json");
    let marker = dir.join("accounts-v1.initialized");
    let mut data = Snapshot::default();
    if file.try_exists()? {
        data.accounts = serde_json::from_slice(&fs::read(file)?)?;
        if data.accounts.is_empty() && marker.try_exists()? && fs::read(marker)? != b"empty" {
            return Err("Legacy accounts unexpectedly empty".into());
        }
    } else if marker.try_exists()?
        || dir.join("master.key").try_exists()?
        || dir.join("backups").try_exists()?
    {
        return Err("Missing account database. Restore a backup.".into());
    }
    for (file, entries) in [
        ("lockouts-v1.json", &mut data.lockouts),
        ("two-factor-lockouts.json", &mut data.factor_lockouts),
    ] {
        let path = dir.join(file);
        if path.try_exists()? {
            *entries = serde_json::from_slice(&fs::read(path)?)?;
        }
    }
    Ok(data)
}

fn open(path: &Path, create: bool) -> Result<Database> {
    let mut builder = Database::builder();
    builder.set_cache_size(4 << 20);
    if create {
        return Ok(builder.create(path)?);
    }
    if fs::metadata(path)?.len() == 0 {
        return Err("Empty authentication database".into());
    }
    let mut db = builder.open(path)?;
    if !db.check_integrity()? {
        return Err("Database failed integrity check. Verify before restarting.".into());
    }
    Ok(db)
}

impl Store {
    pub(crate) fn load(dir: &Path, cfg: &Backups) -> Result<(Self, HashMap<String, Account>)> {
        let path = dir.join(FILE);
        let marker = dir.join(MARKER);
        let recovery = dir.join("restore-from.txt");
        let emergency = recovery.try_exists()?;
        if emergency && path.try_exists()? {
            return Err(
                "Refusing to overwrite auth.redb. Move the database aside before offline recovery."
                    .into(),
            );
        }
        if !path.try_exists()? {
            let data = if emergency {
                backup::read(dir, fs::read_to_string(&recovery)?.trim())?
            } else {
                if marker.try_exists()? {
                    return Err("Missing auth.redb. Restore a backup.".into());
                }
                let data = legacy(dir)?;
                data.validate(dir)?;
                if cfg.backup_before_migration && dir.join("accounts-v1.json").try_exists()? {
                    backup::write(dir, &data, "migration")?;
                }
                data
            };
            let tmp = dir.join("auth.migrating");
            if tmp.try_exists()? {
                fs::remove_file(&tmp)?;
            }
            let db = open(&tmp, true)?;
            data.replace(&db)?;
            drop(db);
            let db = open(&tmp, false)?;
            if serde_json::to_vec(&Snapshot::read(&db)?)? != serde_json::to_vec(&data)? {
                return Err("Migration verification failed".into());
            }
            drop(db);
            if emergency {
                fs::remove_file(recovery)?;
            }
            fs::rename(tmp, &path)?;
        }
        let db = open(&path, false)?;
        let mut data = Snapshot::read(&db)?;
        data.validate(dir)?;
        if !marker.try_exists()? {
            fs::write(marker, b"redb-v1")?;
        }
        if let Some((id, hash)) = backup::pending(&db)? {
            let next = backup::read(dir, &id)?;
            if backup::digest(&next)? != hash {
                return Err("Backup changed since confirmation".into());
            }
            backup::write(dir, &data, "safety")?;
            next.replace(&db)?;
            data = next;
        }
        Ok((
            Self {
                db: Arc::new(db),
                path,
            },
            data.accounts.into_iter().collect(),
        ))
    }

    pub(crate) fn available(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|m| m.is_file() && m.len() > 0)
    }

    pub(super) fn update(&self, old: Option<&str>, new: Option<(&str, &Account)>) -> Result<()> {
        self.write_rows(old, new.into_iter())
    }

    pub(super) fn insert_batch(&self, rows: &[(String, Account)]) -> Result<()> {
        self.write_rows(None, rows.iter().map(|(name, a)| (name.as_str(), a)))
    }

    fn write_rows<'a>(
        &self,
        old: Option<&str>,
        rows: impl Iterator<Item = (&'a str, &'a Account)>,
    ) -> Result<()> {
        if !self.available() {
            return Err("Database unavailable".into());
        }
        let mut tx = self.db.begin_write()?;
        tx.set_quick_repair(true);
        {
            let mut t = tx.open_table(ROWS)?;
            if let Some(key) = old
                && t.remove(key)?.is_none()
            {
                return Err("Account missing".into());
            }
            for (name, value) in rows {
                if t.insert(name, serde_json::to_vec(value)?.as_slice())?
                    .is_some()
                {
                    return Err("Duplicate account".into());
                }
            }
            tx.open_table(META)?
                .insert("count", t.len()?.to_string().as_str())?;
        }
        tx.commit()?;
        Ok(())
    }
    pub(crate) fn entries(&self, key: &str) -> Result<Entries> {
        let t = self.db.begin_read()?.open_table(META)?;
        Ok(serde_json::from_str(
            t.get(key)?.ok_or("Missing lockouts")?.value(),
        )?)
    }
    pub(crate) fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        if !self.available() {
            return Err("Database unavailable".into());
        }
        let mut tx = self.db.begin_write()?;
        tx.set_quick_repair(true);
        tx.open_table(META)?.insert(key, value)?;
        tx.commit()?;
        Ok(())
    }
}

impl Snapshot {
    fn validate(&self, dir: &Path) -> Result<()> {
        if self.accounts.keys().any(|name| name.trim().is_empty()) {
            return Err("Invalid account name".into());
        }
        for end in self.lockouts.values().chain(self.factor_lockouts.values()) {
            if jiff::Timestamp::from_millisecond(i64::try_from(*end)?).is_err() {
                return Err("Invalid lockout expiry".into());
            }
        }
        Factors::validate(dir, self.accounts.iter())?;
        Ok(())
    }
    fn read(db: &Database) -> Result<Self> {
        let tx = db.begin_read()?;
        let meta = tx.open_table(META)?;
        let rows = tx.open_table(ROWS)?;
        let get = |key: &str| -> Result<String> {
            Ok(meta
                .get(key)?
                .ok_or("Incomplete database metadata")?
                .value()
                .to_owned())
        };
        if get("count")? != rows.len()?.to_string() {
            return Err("Account count mismatch".into());
        }
        let mut accounts = BTreeMap::new();
        for row in rows.iter()? {
            let (name, value) = row?;
            accounts.insert(
                name.value().to_owned(),
                serde_json::from_slice(value.value())?,
            );
        }
        Ok(Self {
            accounts,
            lockouts: serde_json::from_str(&get("lockouts")?)?,
            factor_lockouts: serde_json::from_str(&get("factor_lockouts")?)?,
        })
    }
    // The restore request is consumed in the same transaction as all restored rows.
    fn replace(&self, db: &Database) -> Result<()> {
        let mut tx = db.begin_write()?;
        tx.set_quick_repair(true);
        tx.delete_table(ROWS)?;
        {
            let mut t = tx.open_table(ROWS)?;
            for (name, row) in &self.accounts {
                t.insert(name.as_str(), serde_json::to_vec(row)?.as_slice())?;
            }
            let mut meta = tx.open_table(META)?;
            meta.insert("count", self.accounts.len().to_string().as_str())?;
            meta.insert("lockouts", serde_json::to_string(&self.lockouts)?.as_str())?;
            meta.insert(
                "factor_lockouts",
                serde_json::to_string(&self.factor_lockouts)?.as_str(),
            )?;
            meta.remove("restore")?;
        }
        tx.commit()?;
        Ok(())
    }
}
