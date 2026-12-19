use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub ip_limits: IpLimits,
    pub protection: Protection,
    pub login_effects: LoginEffects,
    pub failed_logins: FailedLogins,
    pub sessions: Sessions,
    pub names: Names,
    pub password: Password,
    pub timeouts: Timeouts,
    pub cooldowns: Cooldowns,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoginEffects {
    pub action_bar: bool,
    pub particles: bool,
    pub sound: bool,
}

impl Default for LoginEffects {
    fn default() -> Self {
        Self {
            action_bar: true,
            particles: true,
            sound: true,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct IpLimits {
    pub registrations: usize,
    pub logged_in: usize,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WaitingMode {
    Adventure,
    Survival,
    Off,
}

fn commented(yaml: &str) -> String {
    let mut result = String::new();
    let mut section = "";
    for line in yaml.lines() {
        // Remove only complete 0.7.0 comment blocks directly above their section.
        let legacy = match line {
            "ip_limits:" => {
                "# Zero disables each limit. Proxies must forward real client addresses.\n# registrations caps new accounts per IP and stores the address when enabled.\n# logged_in caps simultaneous authenticated players sharing an address."
            }
            "protection:" => {
                "# Waiting mode choices are adventure, survival and off. Vision accepts blindness, darkness and off.\n# at_spawn and empty_inventory also protect the player save on disconnect."
            }
            "sessions:" => {
                "# Reconnect window after disconnect, in seconds. Zero disables it.\n# A shared IP can allow impersonation, especially if operators are included."
            }
            "failed_logins:" => {
                "# Kick after this many wrong passwords (zero disables kicks). The penalty survives reconnects."
            }
            "timeouts:" => {
                "# Seconds from joining until a kick. Zero disables the corresponding deadline."
            }
            "cooldowns:" => {
                "# Minimum seconds between failed attempts, separate from the kick penalty."
            }
            "names:" => {
                "# Limits apply to new accounts. Blocking case variants reserves Alex and alex together."
            }
            "password:" => {
                "# Length in characters. Rules apply to new passwords, including admin resets."
            }
            _ => "",
        };
        if !legacy.is_empty()
            && let Some(prefix) = result
                .strip_suffix('\n')
                .and_then(|s| s.strip_suffix(legacy))
            && (prefix.is_empty() || prefix.ends_with('\n'))
        {
            result.truncate(prefix.len());
        }
        if !line.starts_with([' ', '#'])
            && let Some((key, _)) = line.split_once(':')
        {
            section = key;
            if !result.is_empty()
                && !result.ends_with("\n\n")
                && !result
                    .lines()
                    .next_back()
                    .unwrap_or_default()
                    .trim_start()
                    .starts_with('#')
            {
                result.push('\n');
            }
        }
        result.push_str(line);
        if line.starts_with(' ')
            && !line.contains('#')
            && let Some((key, value)) = line.trim().split_once(':')
            && !value.trim().is_empty()
        {
            let hint = match (section, key) {
                ("ip_limits", "registrations") => {
                    "Accounts per IP (0 = unlimited). Stores the IP when enabled."
                }
                ("ip_limits", "logged_in") => "Players online at once per IP (0 = unlimited)",
                ("protection", "game_mode") => "adventure, survival or off",
                ("protection", "at_spawn") => {
                    "Wait at spawn until login, then return to the saved location"
                }
                ("login_effects", "action_bar") => "Show a welcome above the hotbar",
                ("login_effects", "particles") => "Show a burst of sparkles",
                ("login_effects", "sound") => "Play a soft amethyst chime",
                ("protection", "vision") => "blindness, darkness or off",
                ("failed_logins", "limit") => "Wrong passwords before a kick (0 = off)",
                ("failed_logins", "cooldown_seconds") => "Wait after a kick",
                ("sessions", "allow_operators") => "Let operators skip login on reconnect",
                ("sessions", "reconnect_seconds") => {
                    "Time to rejoin from the same IP without a password (0 = off)"
                }
                ("names", "block_case_variants") => "Treat Steve and steve as the same name",
                ("timeouts", "register_seconds") => "Time to register before a kick (0 = off)",
                ("timeouts", "login_seconds") => "Time to log in before a kick (0 = off)",
                ("cooldowns", "register_seconds") => "Wait between registration attempts",
                ("cooldowns", "login_seconds") => "Wait after a wrong password",
                _ => "",
            };
            if !hint.is_empty() {
                result.push_str("  # ");
                result.push_str(hint);
            }
        }
        result.push('\n');
    }
    result
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Vision {
    Blindness,
    Darkness,
    Off,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Protection {
    pub game_mode: WaitingMode,
    pub at_spawn: bool,
    pub empty_inventory: bool,
    pub vision: Vision,
    pub invulnerable: bool,
}

impl Default for Protection {
    fn default() -> Self {
        Self {
            game_mode: WaitingMode::Adventure,
            at_spawn: true,
            empty_inventory: true,
            vision: Vision::Blindness,
            invulnerable: true,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FailedLogins {
    pub limit: u32,
    pub cooldown_seconds: u32,
}

impl Default for FailedLogins {
    fn default() -> Self {
        Self {
            limit: 3,
            cooldown_seconds: 60,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sessions {
    pub allow_operators: bool,
    pub reconnect_seconds: u32,
}

impl Default for Sessions {
    fn default() -> Self {
        Self {
            allow_operators: false,
            reconnect_seconds: 120,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Names {
    pub min_length: usize,
    pub max_length: usize,
    pub block_case_variants: bool,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            min_length: 3,
            max_length: 16,
            block_case_variants: true,
        }
    }
}

impl Names {
    pub fn check(&self, name: &str) -> Result<(), String> {
        if !(self.min_length..=self.max_length).contains(&name.chars().count()) {
            return Err(format!(
                "Names must have {} to {} characters.",
                self.min_length, self.max_length
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Password {
    min_length: usize,
    max_length: usize,
    require_uppercase: bool,
    require_lowercase: bool,
    require_digit: bool,
    require_symbol: bool,
}

impl Default for Password {
    fn default() -> Self {
        Self {
            min_length: 10,
            max_length: 100,
            require_uppercase: false,
            require_lowercase: false,
            require_digit: false,
            require_symbol: false,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timeouts {
    pub register_seconds: u32,
    pub login_seconds: u32,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            register_seconds: 120,
            login_seconds: 60,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cooldowns {
    pub register_seconds: u32,
    pub login_seconds: u32,
}

impl Default for Cooldowns {
    fn default() -> Self {
        Self {
            register_seconds: 2,
            login_seconds: 5,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> io::Result<Self> {
        let yaml = match fs::read_to_string(path) {
            Ok(yaml) => yaml,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let defaults = Self::default();
                fs::write(
                    path,
                    commented(&serde_yaml_ng::to_string(&defaults).map_err(io::Error::other)?),
                )?;
                return Ok(defaults);
            }
            Err(e) => return Err(e),
        };
        let config: Self = serde_yaml_ng::from_str(&yaml).map_err(io::Error::other)?;
        if !(1..=config.names.max_length).contains(&config.names.min_length) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "names requires 1 <= min_length <= max_length",
            ));
        }
        let p = &config.password;
        let required = [
            p.require_uppercase,
            p.require_lowercase,
            p.require_digit,
            p.require_symbol,
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        if !(1..=100).contains(&p.max_length)
            || !(1..=p.max_length).contains(&p.min_length)
            || required > p.max_length
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "password requires 1 <= min_length <= max_length <= 100 and room for all required character types",
            ));
        }
        // Append missing sections without reformatting existing settings.
        let mut updated = yaml.clone();
        if !yaml
            .lines()
            .any(|line| line.trim_start().starts_with("allow_operators:"))
        {
            updated = updated.replacen("sessions:\n", "sessions:\n  allow_operators: false\n", 1);
        }
        if !yaml
            .lines()
            .any(|line| line.trim_start().starts_with("game_mode:"))
        {
            updated = updated.replacen("protection:\n", "protection:\n  game_mode: adventure\n", 1);
        }
        for key in [
            "names",
            "sessions",
            "protection",
            "failed_logins",
            "ip_limits",
            "login_effects",
        ] {
            if !yaml
                .lines()
                .any(|line| line.starts_with(&format!("{key}:")))
            {
                let defaults = serde_yaml_ng::to_value(&config).map_err(io::Error::other)?;
                let section = std::collections::BTreeMap::from([(key, &defaults[key])]);
                updated.push('\n');
                updated.push_str(&serde_yaml_ng::to_string(&section).map_err(io::Error::other)?);
            }
        }
        let updated = commented(&updated);
        if updated != yaml && serde_yaml_ng::from_str::<Self>(&updated).is_ok() {
            let tmp = path.with_extension("yml.tmp");
            fs::write(&tmp, updated)?;
            fs::rename(tmp, path)?;
        }
        Ok(config)
    }
}

impl Password {
    pub fn check(&self, password: &str) -> Result<(), String> {
        if !(self.min_length..=self.max_length).contains(&password.chars().count()) {
            return Err(format!(
                "Use {} to {} characters without spaces.",
                self.min_length, self.max_length
            ));
        }
        if self.require_uppercase && !password.chars().any(char::is_uppercase) {
            return Err("Include an uppercase letter.".into());
        }
        if self.require_lowercase && !password.chars().any(char::is_lowercase) {
            return Err("Include a lowercase letter.".into());
        }
        if self.require_digit && !password.chars().any(|c| c.is_ascii_digit()) {
            return Err("Include a digit (0-9).".into());
        }
        if self.require_symbol
            && !password
                .chars()
                .any(|c| !c.is_alphanumeric() && !c.is_whitespace())
        {
            return Err("Include a symbol.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_comments_preserve_custom_notes() {
        let old = "# My setup\n# Seconds from joining until a kick. Zero disables the corresponding deadline.\ntimeouts:\n  login_seconds: 42  # My deadline\n  register_seconds: 90\ncooldowns:\n  login_seconds: 3\n";
        let updated = commented(old);
        assert_eq!(
            updated,
            "# My setup\ntimeouts:\n  login_seconds: 42  # My deadline\n  register_seconds: 90  # Time to register before a kick (0 = off)\n\ncooldowns:\n  login_seconds: 3  # Wait after a wrong password\n"
        );
        assert_eq!(commented(&updated), updated);
    }

    #[test]
    fn config_defaults_overrides_and_validation() {
        let path = std::env::temp_dir().join(format!("pumpkinessauth-{}.yml", std::process::id()));
        Config::load(&path).unwrap();
        let defaults = Config::load(&path).unwrap();
        assert_eq!(defaults.timeouts.login_seconds, 60);
        assert_eq!(defaults.cooldowns.register_seconds, 2);
        assert!(!defaults.sessions.allow_operators);
        assert!(defaults.protection.empty_inventory);
        fs::write(
            &path,
            "password:\n  min_length: 4\nsessions:\n  reconnect_seconds: 90\n",
        )
        .unwrap();
        Config::load(&path).unwrap();
        let migrated = Config::load(&path).unwrap();
        assert_eq!(migrated.password.min_length, 4);
        assert_eq!(migrated.sessions.reconnect_seconds, 90);
        let yaml = fs::read_to_string(&path).unwrap();
        for field in ["allow_operators: false", "failed_logins:", "protection:"] {
            assert_eq!(yaml.matches(field).count(), 1);
        }
        assert!(yaml.contains("game_mode: adventure  # adventure, survival or off"));
        assert!(yaml.contains("game_mode: adventure"));
        assert!(yaml.contains("logged_in: 0"));
        assert!(yaml.contains("login_effects:\n  action_bar: true"));
        assert!(yaml.contains("at_spawn: true  # Wait at spawn until login"));
        Config::load(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), yaml);
        for yaml in [
            "protection: {game_mode: creative}",
            "ip_limits: {logged_in: -1}",
            "protection: {vision: invalid}",
            "failed_logins: {limit: -1}",
            "names: {min_length: 0}",
            "names: {min_length: 18, max_length: 16}",
            "password: {min_length: 0}",
            "password: {min_length: 12, max_length: 8}",
            "timeouts: {login_seconds: -1}",
            "cooldowns: {typo: 5}",
        ] {
            fs::write(&path, yaml).unwrap();
            assert!(Config::load(&path).is_err());
        }
        fs::write(&path, "password: {min_length: 4, max_length: 5, require_uppercase: true, require_lowercase: true, require_digit: true, require_symbol: true}").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.cooldowns.login_seconds, 5);
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("block_case_variants: true")
        );
        for invalid in ["A1!", "Aa123!", "aa1!", "AA1!", "Aa!!", "Aa12"] {
            assert!(config.password.check(invalid).is_err());
        }
        assert!(config.password.check("Äa1!").is_ok());
        fs::remove_file(path).unwrap();
    }
}
