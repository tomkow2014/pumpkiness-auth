use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audit {
    pub enabled: bool,
    pub retention_days: u32,
    pub max_entries: u32,
    pub record_ips: bool,
}
impl Default for Audit {
    fn default() -> Self {
        Self {
            enabled: true,
            retention_days: 30,
            max_entries: 10000,
            record_ips: false,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub locale: crate::locale::Name,
    pub use_client_locale: bool,
    pub colors: crate::locale::Colors,
    pub administration: Administration,
    pub api: crate::state::api::Config,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub messages: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub languages: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    pub registration: Registration,
    pub ip_limits: IpLimits,
    pub connection_limits: ConnectionLimits,
    pub antibot: Antibot,
    pub protection: Protection,
    pub login_effects: LoginEffects,
    pub failed_logins: FailedLogins,
    pub sessions: Sessions,
    pub names: Names,
    pub password: Password,
    pub timeouts: Timeouts,
    pub cooldowns: Cooldowns,
    pub backups: Backups,
    pub audit: Audit,
    pub two_factor: TwoFactor,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Administration {
    pub ignore_native_ops: bool,
    pub ignore_security_permissions: bool,
    pub show_ips: bool,
    pub allow_unregister: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Registration {
    pub enabled: bool,
}
impl Default for Registration {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl Config {
    pub fn startup(path: &Path) -> io::Result<(Self, bool)> {
        let good = path.with_file_name("config.last-good.toml");
        let result = if !path.try_exists()?
            && (good.try_exists()?
                || (path.with_file_name("auth.initialized").try_exists()?
                    && !path.with_extension("yml").try_exists()?))
        {
            Err(io::Error::other("Missing config.toml"))
        } else {
            Self::load(path)
        };
        match result {
            Ok(mut cfg) => {
                match crate::locale::migrate(path, &cfg) {
                    Ok(true) => cfg = Self::load(path)?,
                    Err(e) => crate::log_warning(&format!("Keeping legacy message overrides: {e}")),
                    Ok(false) => {}
                }
                cfg.checkpoint(path)?;
                Ok((cfg, false))
            }
            Err(e) if good.is_file() => {
                let cfg = Self::load(&good).map_err(|err| {
                    io::Error::other(format!("config.toml: {e}. Recovery copy: {err}"))
                })?;
                crate::log_error(&format!(
                    "Cannot load config.toml: {e}. Using config.last-good.toml. Fix config.toml and run /pea reload."
                ));
                Ok((cfg, true))
            }
            Err(e) => Err(e),
        }
    }
    pub fn checkpoint(&self, path: &Path) -> io::Result<()> {
        let good = path.with_file_name("config.last-good.toml");
        let tmp = good.with_extension("toml.tmp");
        let data = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if fs::read_to_string(&good).is_ok_and(|old| old == data) {
            return Ok(());
        }
        fs::write(&tmp, data)?;
        fs::rename(tmp, good)
    }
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
    pub registration_window_hours: u32,
    pub logged_in: usize,
    pub unauthenticated: usize,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ConnectionLimits {
    pub enabled: bool,
    pub connections_per_ip: usize,
    pub window_seconds: u64,
    pub block_seconds: u64,
}

impl Default for ConnectionLimits {
    fn default() -> Self {
        Self {
            enabled: false,
            connections_per_ip: 5,
            window_seconds: 10,
            block_seconds: 60,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Antibot {
    pub enabled: bool,
    pub activation_threshold: usize,
    pub window_seconds: u64,
    pub duration_seconds: u64,
    pub restrict_registration: bool,
    pub notify_staff: bool,
    pub captcha: Captcha,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptchaMode {
    Off,
    Attack,
    Always,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Captcha {
    pub mode: CaptchaMode,
    pub timeout_seconds: u32,
    pub attempts: u8,
}

impl Default for Captcha {
    fn default() -> Self {
        Self {
            mode: CaptchaMode::Off,
            timeout_seconds: 45,
            attempts: 3,
        }
    }
}

impl Default for Antibot {
    fn default() -> Self {
        Self {
            enabled: false,
            activation_threshold: 20,
            window_seconds: 10,
            duration_seconds: 120,
            restrict_registration: true,
            notify_staff: true,
            captcha: Captcha::default(),
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WaitingMode {
    Adventure,
    Survival,
    Off,
}

const DEFAULT_CONFIG: &str = include_str!("../config.example.toml");

fn commented(input: &str) -> String {
    let mut result = String::new();
    let mut section = "";
    for line in input.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name;
        }
        result.push_str(line);
        if !line.contains('#')
            && let Some((key, _)) = line.split_once(" = ")
        {
            let hint = match (section, key) {
                ("audit", "enabled") => {
                    "Record authentication and administrative events in audit.redb"
                }
                ("audit", "record_ips") => {
                    "Save IP addresses with events. Viewing them also requires administration.show_ips"
                }
                ("", "locale") => "Server language in locales/<locale>.toml",
                ("", "use_client_locale") => {
                    "Use the player's Minecraft language when available, then the server language"
                }
                ("api", "allowed_plugins") => {
                    "Exact plugin names allowed to read authentication status and events"
                }
                ("backups", "enabled") => {
                    "Create automatic backups when account or lockout data changes"
                }
                ("backups", "keep") => "Number to keep per type (automatic and manual)",
                ("registration", "enabled") => {
                    "Allow players to register. Staff can still use /pea forceregister."
                }
                ("ip_limits", "registration_window_hours") => {
                    "Count registrations within this many hours (0 = all time)"
                }
                ("ip_limits", "registrations") => {
                    "Accounts per IP (0 = unlimited). Stores the IP when enabled."
                }
                ("ip_limits", "logged_in") => "Players signed in at once per IP (0 = unlimited)",
                ("ip_limits", "unauthenticated") => {
                    "Players waiting to register or sign in per IP (0 = unlimited)"
                }
                ("connection_limits", "enabled") => {
                    "Limit connection attempts per IP independently of attack mode"
                }
                ("connection_limits", "connections_per_ip") => {
                    "Allowed attempts within the window before a temporary block"
                }
                ("antibot", "enabled") => {
                    "Enable automatic protection. Disabling it lets active attack mode run until its timer expires."
                }
                ("antibot", "activation_threshold") => {
                    "Connections within the window that trigger attack mode"
                }
                ("antibot", "duration_seconds") => "Seconds attack mode lasts after the last spike",
                ("antibot", "restrict_registration") => {
                    "Only registered accounts may join during attack mode"
                }
                ("antibot.captcha", "mode") => {
                    r#""off", "attack" during attack mode, or "always" before registration and login. Restored sessions skip CAPTCHA."#
                }
                ("antibot.captcha", "attempts") => {
                    "Wrong answers before disconnect. Retrying does not reset the timer."
                }
                ("antibot", "notify_staff") => "Notify staff when attack mode starts or ends",
                ("protection", "game_mode") => "adventure, survival or off",
                ("protection", "at_spawn") => {
                    "Wait at spawn until login, then return to the saved location"
                }
                ("login_effects", "action_bar") => "Show a welcome above the hotbar",
                ("login_effects", "particles") => "Show a burst of sparkles",
                ("login_effects", "sound") => "Play a soft amethyst chime",
                ("protection", "vision") => "blindness, darkness or off",
                ("failed_logins", "ip_limit") => "Failures across accounts per address (0 = off)",
                ("failed_logins", "hashes_per_second") => "Global scrypt budget (0 = unlimited)",
                ("failed_logins", "limit") => "Wrong passwords before a kick (0 = off)",
                ("failed_logins", "cooldown_seconds") => "Wait after a kick",
                ("sessions", "allow_operators") => "Let operators skip login on reconnect",
                ("sessions", "reconnect_seconds") => {
                    "Time to rejoin from the same IP without a password (0 = off)"
                }
                ("password", "block_common_passwords") => "Reject passwords on the built-in list",
                ("names", "block_case_variants") => "Treat Steve and steve as the same name",
                ("two_factor", "enabled") => {
                    "Enable enrollment and enforcement. Disabling does not delete stored factors."
                }
                ("two_factor", "allow_enrollment") => {
                    "Allow new enrollments. Existing factors remain enforced unless 2fa is disabled."
                }
                ("two_factor", "issuer") => "Server name shown in the authenticator app",
                ("two_factor", "require_all") => "Require every account to enroll at login",
                ("two_factor", "require_operators") => {
                    "Require operators to enroll even when require_all is false"
                }
                ("two_factor.sessions", "allow_operators") => {
                    "Allow operators to skip login on reconnect"
                }
                ("two_factor.sessions", "allow_recovery_login") => {
                    "Allow reconnects without signing in after using a recovery code"
                }
                ("two_factor.administration", "operator_reset_console_only") => {
                    "Only the server console can reset an operator’s 2FA"
                }
                ("administration", "ignore_security_permissions") => {
                    "Ignore all pumpkinessauth:security.* grants, including those from *"
                }
                ("administration", "ignore_native_ops") => {
                    "Ignore server OP status for 2FA requirements, 2FA resets, reconnects and account deletion"
                }
                ("administration", "show_ips") => {
                    "Record last login IP and show addresses in /pea info"
                }
                ("administration", "allow_unregister") => {
                    "Allow players to delete their login account. Minecraft player data stays intact."
                }
                ("timeouts", "boss_bar") => "Show remaining login or registration time",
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
    pub ip_limit: u32,
    pub hashes_per_second: usize,
    pub cooldown_seconds: u32,
}

impl Default for FailedLogins {
    fn default() -> Self {
        Self {
            limit: 3,
            ip_limit: 10,
            hashes_per_second: 6,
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
    block_common_passwords: bool,
    blocked: Vec<String>,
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
            block_common_passwords: true,
            blocked: Vec::new(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timeouts {
    pub register_seconds: u32,
    pub boss_bar: bool,
    pub login_seconds: u32,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            register_seconds: 120,
            boss_bar: true,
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
        let exists = path.try_exists()?;
        let legacy = path.with_extension("yml");
        let migrate_yaml = !exists && legacy.try_exists()?;
        let config: Self = if exists {
            let input = fs::read_to_string(path)?;
            if input.trim().is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Empty configuration",
                ));
            }
            let mut table: toml::Table = toml::from_str(&input).map_err(io::Error::other)?;
            // Earlier releases used the opposite polarity for these settings.
            for (section, old, new) in [
                ("two_factor", "paused", "enabled"),
                ("administration", "use_native_ops", "ignore_native_ops"),
            ] {
                if let Some(settings) = table.get_mut(section).and_then(toml::Value::as_table_mut)
                    && let Some(value) = settings.remove(old)
                {
                    let flag = value.as_bool().ok_or_else(|| {
                        io::Error::other(format!("{section}.{old} must be a boolean"))
                    })?;
                    if settings.insert(new.into(), (!flag).into()).is_some() {
                        return Err(io::Error::other(format!(
                            "Remove {section}.{old} when using {new}"
                        )));
                    }
                }
            }
            table.try_into().map_err(io::Error::other)?
        } else if migrate_yaml {
            serde_yaml_ng::from_slice(&fs::read(&legacy)?)
                .map_err(|e| io::Error::other(format!("{}: {e}", legacy.display())))?
        } else {
            toml::from_str(DEFAULT_CONFIG).map_err(io::Error::other)?
        };
        if !(1..=config.names.max_length).contains(&config.names.min_length) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "names requires 1 <= min_length <= max_length",
            ));
        }
        if config.failed_logins.hashes_per_second == 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "hashes_per_second must allow at least two hashes for password changes, or be 0",
            ));
        }
        if config.backups.keep == 0 || config.backups.interval_hours == 0 {
            return Err(io::Error::other(
                "Backup keep and interval_hours must be positive",
            ));
        }
        let f = &config.two_factor;
        if f.enabled
            && !f.allow_enrollment
            && (f.require_all || (!config.administration.ignore_native_ops && f.require_operators))
        {
            return Err(io::Error::other(
                "Enable two_factor.allow_enrollment before requiring enrollment",
            ));
        }
        if f.issuer.trim().is_empty()
            || f.issuer.contains(':')
            || f.issuer.len() > 64
            || !(1..=32).contains(&f.recovery_code_count)
            || f.login_timeout_seconds == 0
            || f.setup_timeout_seconds == 0
            || f.failed_attempts.limit == 0
            || f.failed_attempts.cooldown_seconds == 0
        {
            return Err(io::Error::other(
                "Invalid two_factor issuer, recovery count (1-32), timeout or attempt limit (must be positive)",
            ));
        }
        let c = &config.connection_limits;
        let a = &config.antibot;
        if !(1..=600).contains(&a.captcha.timeout_seconds)
            || !(1..=10).contains(&a.captcha.attempts)
        {
            return Err(io::Error::other(
                "antibot.captcha requires timeout_seconds 1–600 and attempts 1–10",
            ));
        }
        if !(1..=256).contains(&c.connections_per_ip)
            || !(1..=65536).contains(&a.activation_threshold)
            || [
                c.window_seconds,
                c.block_seconds,
                a.window_seconds,
                a.duration_seconds,
            ]
            .iter()
            .any(|n| !(1..=86400).contains(n))
        {
            return Err(io::Error::other(
                "Expected connections_per_ip 1–256, activation_threshold 1–65536 and connection_limits/antibot times 1–86400 seconds",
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
        crate::locale::validate(&config)?;
        if config.audit.retention_days == 0 || !(1..=100000).contains(&config.audit.max_entries) {
            return Err(io::Error::other(
                "audit requires retention_days >= 1 and max_entries between 1 and 100000",
            ));
        }
        let mut config = config;
        for (key, value) in crate::locale::colors() {
            config.colors.entry(key).or_insert(value);
        }
        if !exists {
            let tmp = path.with_extension("toml.tmp");
            if migrate_yaml {
                let data = toml::to_string_pretty(&config).map_err(io::Error::other)?;
                fs::write(&tmp, commented(&data))?;
            } else {
                fs::write(&tmp, DEFAULT_CONFIG)?;
            }
            fs::rename(tmp, path)?;
        }
        Ok(config)
    }
}

impl Password {
    pub fn check_new(&self, name: &str, password: &str) -> Result<(), String> {
        self.check(password)?;
        let folded = password.to_lowercase();
        if folded == name.to_lowercase() {
            return Err("Your password cannot be your player name.".into());
        }
        if (self.block_common_passwords
            && include_str!("common-passwords.txt")
                .lines()
                .any(|word| word == folded))
            || self
                .blocked
                .iter()
                .any(|word| word.to_lowercase() == folded)
        {
            return Err("That password is blocked. Choose a unique password.".into());
        }
        Ok(())
    }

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

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TwoFactor {
    pub enabled: bool,
    pub allow_enrollment: bool,
    pub issuer: String,
    pub require_all: bool,
    pub require_operators: bool,
    pub allow_recovery_codes: bool,
    pub recovery_code_count: usize,
    pub setup_timeout_seconds: u32,
    pub login_timeout_seconds: u32,
    pub failed_attempts: FactorAttempts,
    pub sessions: FactorSessions,
    pub administration: FactorAdmin,
}
impl Default for TwoFactor {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_enrollment: false,
            issuer: "PumpkinEssAuth".into(),
            require_all: false,
            require_operators: false,
            allow_recovery_codes: true,
            recovery_code_count: 8,
            setup_timeout_seconds: 300,
            login_timeout_seconds: 60,
            failed_attempts: Default::default(),
            sessions: Default::default(),
            administration: Default::default(),
        }
    }
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FactorAttempts {
    pub limit: u32,
    pub cooldown_seconds: u32,
}
impl Default for FactorAttempts {
    fn default() -> Self {
        Self {
            limit: 3,
            cooldown_seconds: 60,
        }
    }
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FactorSessions {
    pub reconnect_seconds: u32,
    pub allow_operators: bool,
    pub allow_recovery_login: bool,
}
impl Default for FactorSessions {
    fn default() -> Self {
        Self {
            reconnect_seconds: 120,
            allow_operators: false,
            allow_recovery_login: false,
        }
    }
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FactorAdmin {
    pub operator_reset_console_only: bool,
}
impl Default for FactorAdmin {
    fn default() -> Self {
        Self {
            operator_reset_console_only: true,
        }
    }
}
#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Backups {
    pub enabled: bool,
    pub interval_hours: u32,
    pub keep: usize,
    pub backup_before_migration: bool,
}
impl Default for Backups {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_hours: 24,
            keep: 7,
            backup_before_migration: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_password_switch_only_controls_the_builtin_list() {
        let defaults: Config = toml::from_str("[password]\nmin_length = 3").unwrap();
        assert!(defaults.password.check_new("Alex", "PaSSword123").is_err());
        let config: Config = toml::from_str(
            "[password]\nblock_common_passwords = false\nblocked = ['minecraft123']",
        )
        .unwrap();
        let rules = config.password;
        assert!(rules.check_new("Alex", "PaSSword123").is_ok());
        assert!(rules.check_new("Alex", "Minecraft123").is_err());
        assert!(rules.check_new("Password123", "password123").is_err());
        assert!(rules.check_new("Alex", "short").is_err());
    }

    #[test]
    fn inline_comments_preserve_custom_notes() {
        let old = "# My setup\n[timeouts]\nlogin_seconds = 42  # My deadline\nregister_seconds = 90\n[cooldowns]\nlogin_seconds = 3\n";
        let updated = commented(old);
        assert_eq!(
            updated,
            "# My setup\n[timeouts]\nlogin_seconds = 42  # My deadline\nregister_seconds = 90  # Time to register before a kick (0 = off)\n[cooldowns]\nlogin_seconds = 3  # Wait after a wrong password\n"
        );
        assert_eq!(commented(&updated), updated);
    }

    #[test]
    fn first_run_writes_the_complete_default_template() {
        let dir = std::env::temp_dir().join(format!("pea-template-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let (_, recovered) = Config::startup(&path).unwrap();
        assert!(!recovered);
        let generated = fs::read_to_string(&path).unwrap();
        assert_eq!(generated, DEFAULT_CONFIG);
        let defaults = Config {
            colors: crate::locale::colors(),
            ..Config::default()
        };
        assert_eq!(
            toml::from_str::<toml::Table>(&generated).unwrap(),
            toml::Table::try_from(&defaults).unwrap()
        );

        let custom = "# My settings\n[timeouts]\nlogin_seconds = 42\n";
        fs::write(&path, custom).unwrap();
        let (config, recovered) = Config::startup(&path).unwrap();
        assert!(!recovered);
        assert_eq!(config.timeouts.login_seconds, 42);
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn config_defaults_overrides_and_validation() {
        let path = std::env::temp_dir().join(format!("pumpkinessauth-{}.toml", std::process::id()));
        Config::load(&path).unwrap();
        let defaults = Config::load(&path).unwrap();
        assert!(!defaults.two_factor.enabled && !defaults.two_factor.allow_enrollment);
        assert!(!defaults.administration.ignore_native_ops);
        assert!(!defaults.administration.ignore_security_permissions);
        for enabled in [true, false] {
            fs::write(
                &path,
                format!("[administration]\nuse_native_ops = {enabled}"),
            )
            .unwrap();
            assert_eq!(
                Config::load(&path)
                    .unwrap()
                    .administration
                    .ignore_native_ops,
                !enabled
            );
        }
        fs::write(
            &path,
            "[administration]\nuse_native_ops = true\nignore_native_ops = false",
        )
        .unwrap();
        assert!(Config::load(&path).is_err());
        for paused in [true, false] {
            fs::write(&path, format!("[two_factor]\npaused = {paused}\n")).unwrap();
            assert_eq!(Config::load(&path).unwrap().two_factor.enabled, !paused);
        }
        fs::write(&path, "[two_factor]\npaused = true\nenabled = true").unwrap();
        assert!(Config::load(&path).is_err());
        assert_eq!(defaults.timeouts.login_seconds, 60);
        assert_eq!(defaults.cooldowns.register_seconds, 2);
        assert!(!defaults.sessions.allow_operators);
        assert!(defaults.protection.empty_inventory);
        fs::remove_file(&path).unwrap();
        let legacy = path.with_extension("yml");
        fs::write(
            &legacy,
            "password:\n  min_length: 4\nsessions:\n  reconnect_seconds: 90\n",
        )
        .unwrap();
        Config::load(&path).unwrap();
        let migrated = Config::load(&path).unwrap();
        assert_eq!(migrated.password.min_length, 4);
        assert_eq!(migrated.sessions.reconnect_seconds, 90);
        fs::remove_file(legacy).unwrap();
        let input = fs::read_to_string(&path).unwrap();
        assert!(!migrated.two_factor.allow_enrollment);
        assert_eq!(input.matches("allow_operators = false").count(), 2);
        for field in ["[failed_logins]", "[protection]"] {
            assert_eq!(input.matches(field).count(), 1);
        }
        assert!(input.contains("game_mode = \"adventure\"  # adventure, survival or off"));
        assert!(input.contains("game_mode = \"adventure\""));
        assert!(input.contains("logged_in = 0"));
        assert!(input.contains("[login_effects]\naction_bar = true"));
        assert!(input.contains("at_spawn = true  # Wait at spawn until login"));
        Config::load(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
        for input in [
            "protection = {game_mode = 'creative'}",
            "ip_limits = {logged_in = -1}",
            "protection = {vision = 'invalid'}",
            "failed_logins = {limit = -1}",
            "names = {min_length = 0}",
            "names = {min_length = 18, max_length = 16}",
            "password = {min_length = 0}",
            "password = {min_length = 12, max_length = 8}",
            "timeouts = {login_seconds = -1}",
            "cooldowns = {typo = 5}",
        ] {
            fs::write(&path, input).unwrap();
            assert!(Config::load(&path).is_err());
        }
        fs::write(&path, "password = {min_length = 4, max_length = 5, require_uppercase = true, require_lowercase = true, require_digit = true, require_symbol = true}").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.cooldowns.login_seconds, 5);
        assert!(config.names.block_case_variants);
        for invalid in ["A1!", "Aa123!", "aa1!", "AA1!", "Aa!!", "Aa12"] {
            assert!(config.password.check(invalid).is_err());
        }
        assert!(config.password.check("Äa1!").is_ok());
        fs::remove_file(path).unwrap();
    }
}
