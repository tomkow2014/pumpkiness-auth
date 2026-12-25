use super::*;
use sha2::{Digest, Sha256};

const USAGE: &str = "Usage: /pea import authme <file.csv> [confirm]";
const MAX_BYTES: u64 = 4 * 1024 * 1024;

fn sha_parts(value: &str) -> Option<(&str, &str)> {
    let (salt, digest) = value.strip_prefix("$SHA$")?.split_once('$')?;
    (!salt.is_empty()
        && salt.len() <= 128
        && digest.len() == 64
        && digest.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some((salt, digest))
}

fn supported(hash: &str) -> bool {
    sha_parts(hash).is_some()
        || (!hash.starts_with("$2x$")
            && hash
                .parse::<bcrypt::HashParts>()
                .is_ok_and(|v| (4..=14).contains(&v.get_cost())))
}

pub(super) fn verify(password: &str, value: &str) -> Result<(), String> {
    let valid = if let Some((salt, digest)) = sha_parts(value) {
        let inner = format!("{:x}", Sha256::digest(password.as_bytes()));
        let actual = format!("{:x}", Sha256::digest(format!("{inner}{salt}")));
        bool::from(
            actual
                .as_bytes()
                .ct_eq(digest.to_ascii_lowercase().as_bytes()),
        )
    } else {
        supported(value) && password.len() <= 72 && bcrypt::verify(password, value).unwrap_or(false)
    };
    if valid {
        Ok(())
    } else {
        Err("Login failed. Check your name and password.".into())
    }
}

impl State {
    pub fn import_authme(&mut self, input: &str, now: Instant) -> Result<String, String> {
        let args = input.split_whitespace().collect::<Vec<_>>();
        let (file, confirm) = match args.as_slice() {
            ["authme", file] => (*file, false),
            ["authme", file, "confirm"] => (*file, true),
            _ => return Err(USAGE.into()),
        };
        if !file.ends_with(".csv")
            || file.starts_with('.')
            || !file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err("Use a CSV filename in the Auth data directory.".into());
        }
        let path = self.path.with_file_name(file);
        let meta = fs::symlink_metadata(&path).map_err(|_| "Cannot open import file.")?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("Expected a regular CSV file up to 4 MiB.".into());
        }
        let data = fs::read(path).map_err(|_| "Cannot read import file.")?;
        let digest: [u8; 32] = Sha256::digest(&data).into();
        if confirm
            && !self
                .import_preview
                .take()
                .is_some_and(|(hash, end)| hash == digest && now < end)
        {
            return Err("Preview this file again before confirming.".into());
        }
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .trim(csv::Trim::All)
            .from_reader(data.as_slice());
        let mut columns = None;
        let mut names = HashSet::new();
        let mut rows = Vec::new();
        for (index, row) in reader.records().enumerate() {
            let error = || {
                format!(
                    "Invalid AuthMe CSV record {}. Check the name and password hash.",
                    index + 1
                )
            };
            let row = row.map_err(|_| error())?;
            if index == 0 {
                let field = |key: &str| row.iter().position(|v| v.eq_ignore_ascii_case(key));
                if let Some(p) = field("hash").or_else(|| field("password")) {
                    let n = field("realname")
                        .or_else(|| field("nickname"))
                        .or_else(|| field("username"))
                        .ok_or_else(error)?;
                    columns = Some((n, p));
                    continue;
                }
                if row.len() != 2 {
                    return Err(error());
                }
                columns = Some((0, 1));
            }
            let (n, p) = columns.ok_or_else(error)?;
            let name = row.get(n).ok_or_else(error)?;
            let hash = row.get(p).ok_or_else(error)?;
            if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || self.config.names.check(name).is_err()
                || !supported(hash)
            {
                return Err(error());
            }
            let folded = name.to_lowercase();
            if self.folded_names.contains(&folded) || !names.insert(folded) {
                return Err(format!(
                    "Duplicate or existing name at record {}. No accounts imported.",
                    index + 1
                ));
            }
            let mut salt = [0; 16];
            getrandom::fill(&mut salt).map_err(|_| UNAVAILABLE)?;
            rows.push((
                name.to_owned(),
                Account {
                    factor: None,
                    require_factor: false,
                    registered: None,
                    last_login: None,
                    last_ip: None,
                    uuid: None,
                    registration_ip: None,
                    exact_name: true,
                    imported: Some(hash.to_owned()),
                    salt,
                    hash: [0; 32],
                },
            ));
        }
        if rows.is_empty() {
            return Err("No accounts to import.".into());
        }
        let count = rows.len();
        let suffix = if count == 1 { "" } else { "s" };
        if !confirm {
            self.import_preview = Some((digest, now + Duration::from_secs(60)));
            return Ok(format!(
                "Preview: {count} account{suffix}. Passwords only. Confirm within 60s with /pea import authme {file} confirm."
            ));
        }
        if !self.waiting.is_empty() || !self.sessions.is_empty() {
            return Err(
                "Import with no players connected. Preview again when the server is empty.".into(),
            );
        }
        let backup = self.backup(true, "", now)?;
        self.store
            .insert_batch(&rows)
            .map_err(|e| format!("Import failed: {e}"))?;
        self.folded_names.extend(names);
        self.accounts.extend(rows);
        self.record(super::Event::Import, None, Some(""), None);
        Ok(format!("Imported {count} AuthMe account{suffix}. {backup}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcrypt_import_and_registration_window() {
        let dir = std::env::temp_dir().join(format!("pea-import-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        let hash = bcrypt::hash_with_salt("demo-only-123", 4, [1; 16])
            .unwrap()
            .to_string();
        let file = dir.join("accounts.csv");
        fs::write(
            &file,
            format!("username,realname,password\nalice,Alice,{hash}\n"),
        )
        .unwrap();
        assert!(s.import_authme("authme ../accounts.csv", now).is_err());
        s.import_authme("authme accounts.csv", now).unwrap();
        s.import_authme("authme accounts.csv confirm", now).unwrap();
        s.join(1, "Alice", now);
        assert!(
            s.authenticate(1, "Alice", "id".into(), "login incorrect", now)
                .is_err()
        );
        assert!(s.accounts["Alice"].imported.is_some());
        s.authenticate(
            1,
            "Alice",
            "id".into(),
            "login demo-only-123",
            now + Duration::from_secs(10),
        )
        .unwrap();
        let mut a = s.accounts["Alice"].clone();
        assert!(a.imported.is_none());
        assert!(a.in_window(1, 3600));
        a.registered = Some("1970-01-01 00:00:00 UTC".into());
        assert!(a.in_window(0, 3600));
        assert!(a.in_window(1, 3599));
        assert!(!a.in_window(1, 3600));
        drop(s);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_configs_fail_closed_and_reload_preserves_recovery() {
        let dir = std::env::temp_dir().join(format!("pea-recovery-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let good = dir.join("config.last-good.toml");
        fs::write(&path, "[registration]\nenabled=false").unwrap();
        let mut s = State::load(dir.clone()).unwrap();
        let copy = fs::read(&good).unwrap();
        fs::write(&path, "broken").unwrap();
        assert!(s.reload().is_err());
        assert!(!s.config.registration.enabled);
        assert_eq!(copy, fs::read(&good).unwrap());
        drop(s);
        fs::write(&good, "broken").unwrap();
        assert!(State::load(dir.clone()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
