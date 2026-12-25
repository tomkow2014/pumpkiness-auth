//! Locale catalogs are built before swapping the live snapshot. Host calls never
//! run under the catalog lock, including calls made from inside the state lock.
use crate::config::Config;
use pumpkin_plugin_api::{Player, common::RgbColor};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
    sync::{LazyLock, RwLock},
};
use toml::Value;

const SOURCE: &str = include_str!("../locales/en_US.toml");
type Entries = BTreeMap<String, String>;
pub type Colors = Entries;
pub fn colors() -> Colors {
    [
        ("primary", "#AAAAAA"),
        ("highlight", "#D8C092"),
        ("success", "#97C19E"),
        ("error", "#D98B8B"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect()
}
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Name(pub String);
impl Default for Name {
    fn default() -> Self {
        Self("en_US".into())
    }
}
fn rgb(hex: &str) -> Option<RgbColor> {
    let digits = hex.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(digits, 16).ok()?;
    Some(RgbColor {
        r: (n >> 16) as u8,
        g: (n >> 8) as u8,
        b: n as u8,
    })
}

fn push_hex(out: &mut String, hex: &str) {
    out.push_str("§x");
    for c in hex[1..].chars() {
        out.push('§');
        out.push(c);
    }
}

// Compile trusted template styling before substituting any player-provided text.
fn style(input: &str, colors: &Colors) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(ch) = rest.chars().next() {
        rest = &rest[ch.len_utf8()..];
        if ch == '<'
            && let Some((tag, tail)) = rest.split_once('>')
        {
            if let Some(hex) = colors.get(tag) {
                push_hex(&mut out, hex);
                rest = tail;
                continue;
            }
            let code = match tag {
                "bold" => Some('l'),
                "italic" => Some('o'),
                "underline" => Some('n'),
                "strikethrough" => Some('m'),
                "reset" => Some('r'),
                "obfuscated" => Some('k'),
                _ => None,
            };
            if let Some(code) = code {
                out.push('§');
                out.push(code);
                rest = tail;
                continue;
            }
        }
        if ch == '&' {
            if let Some(hex) = rest.get(..7).filter(|s| rgb(s).is_some()) {
                push_hex(&mut out, hex);
                rest = &rest[7..];
                continue;
            }
            if let Some(code) = rest.chars().next().map(|c| c.to_ascii_lowercase()) {
                match code {
                    '&' => out.push('&'),
                    '0'..='9' | 'a'..='f' | 'k'..='o' | 'r' => {
                        out.push('§');
                        out.push(code);
                    }
                    _ => {
                        out.push('&');
                        continue;
                    }
                }
                rest = &rest[1..];
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn substitute(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        if let Some((key, tail)) = after.split_once('}')
            && let Some((_, value)) = args.iter().find(|(name, _)| *name == key)
        {
            out.push_str(value);
            rest = tail;
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn flatten(v: &Value, prefix: &str, out: &mut Entries) -> io::Result<()> {
    match v {
        Value::Table(t) => {
            for (k, v) in t {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(v, &key, out)?;
            }
        }
        Value::String(s) => {
            out.insert(prefix.into(), s.clone());
        }
        _ => return Err(io::Error::other(format!("Expected text at {prefix}"))),
    }
    Ok(())
}

fn placeholders(s: &str) -> BTreeSet<&str> {
    s.split('{')
        .skip(1)
        .filter_map(|v| v.split_once('}').map(|p| p.0))
        .collect()
}

struct English {
    tree: Value,
    messages: Entries,
    keys: Entries,
    patterns: Vec<String>,
}
static EN: LazyLock<English> = LazyLock::new(|| {
    let tree = toml::from_str(SOURCE).unwrap();
    let mut messages = Entries::new();
    flatten(&tree, "", &mut messages).unwrap();
    let keys = messages
        .iter()
        .filter(|(k, _)| !k.starts_with("arguments.") && !k.starts_with("audit.events."))
        .map(|(k, v)| (v.clone(), k.clone()))
        .collect();
    let mut patterns: Vec<_> = messages
        .iter()
        .filter(|(key, s)| !key.starts_with("audit.") && s.contains('{'))
        .map(|(k, _)| k.clone())
        .collect();
    patterns.sort_by_key(|k| std::cmp::Reverse(messages[k].len()));
    English {
        tree,
        messages,
        keys,
        patterns,
    }
});

fn normalized(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}
pub fn validate(c: &Config) -> io::Result<()> {
    let n = &c.locale.0;
    if n.is_empty()
        || n.len() > 48
        || !n
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(io::Error::other("Expected a locale name like en_US"));
    }
    for (name, color) in &c.colors {
        if rgb(color).is_none() {
            return Err(io::Error::other(format!("colors.{name} must be #RRGGBB")));
        }
    }
    Ok(())
}

fn merge(v: &mut Value, base: &Value) -> io::Result<bool> {
    let Some(src) = base.as_table() else {
        return Ok(false);
    };
    let dst = v
        .as_table_mut()
        .ok_or_else(|| io::Error::other("Locale section must be a table"))?;
    let mut changed = false;
    for (key, value) in src {
        if let Some(item) = dst.get_mut(key) {
            changed |= merge(item, value)?;
        } else {
            dst.insert(key.clone(), value.clone());
            changed = true;
        }
    }
    Ok(changed)
}

fn write(path: &Path, data: &str) -> io::Result<()> {
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)
}
fn file(path: &Path, complete: bool) -> io::Result<Entries> {
    if !path.try_exists()? {
        write(path, SOURCE)?;
    }
    let source = fs::read_to_string(path)?;
    let mut tree: Value = toml::from_str(&source).map_err(io::Error::other)?;
    let mut entries = Entries::new();
    flatten(&tree, "", &mut entries)?;
    for (key, value) in &entries {
        let Some(template) = EN.messages.get(key) else {
            crate::log_warning(&format!("Unknown locale key {key} in {}", path.display()));
            continue;
        };
        if placeholders(template) != placeholders(value)
            || value.matches('{').count() != value.matches('}').count()
        {
            return Err(io::Error::other(format!(
                "Invalid placeholders in {key}. Expected {:?}",
                placeholders(template)
            )));
        }
    }
    if complete && merge(&mut tree, &EN.tree)? {
        let data = toml::to_string_pretty(&tree).map_err(io::Error::other)?;
        write(&path.with_extension("toml.bak"), &source)?;
        write(path, &data)?;
    }
    Ok(entries)
}

#[derive(Default)]
pub struct Catalog {
    server: Entries,
    clients: BTreeMap<String, Entries>,
    colors: Colors,
}
static ACTIVE: LazyLock<RwLock<Catalog>> = LazyLock::new(|| {
    RwLock::new(Catalog {
        colors: colors(),
        ..Default::default()
    })
});

fn legacy_key(key: &str) -> &str {
    match key {
        "login_prompt" => "login.prompt",
        "register_prompt" => "registration.prompt",
        "signed_in" => "login.success",
        "registered" => "registration.success",
        "restored" => "login.restored",
        "signed_out" => "login.signed_out",
        "password_changed" => "password.changed",
        "no_permission" => "commands.no_permission",
        "timeout" => "login.timeout",
        "captcha_timeout" => "captcha.timeout",
        "factor_prompt" => "two_factor.verify",
        "enroll_prompt" => "two_factor.enroll",
        "factor_enabled" => "two_factor.enabled",
        "factor_disabled" => "two_factor.disabled",
        "welcome" => "login.welcome",
        "welcome_back" => "login.welcome_back",
        "scan_bar" => "bossbar.scan",
        "login_bar" => "bossbar.login",
        "register_bar" => "bossbar.register",
        "captcha_bar" => "bossbar.captcha",
        "factor_bar" => "bossbar.factor",
        "enroll_bar" => "bossbar.enroll",
        _ => EN.keys.get(key).map_or(key, String::as_str),
    }
}

fn overlay(dst: &mut Entries, old: &Entries) {
    for (k, v) in old {
        let value = if matches!(k.as_str(), "welcome" | "welcome_back") {
            format!("{v}{{player}}!")
        } else {
            v.clone()
        };
        dst.insert(legacy_key(k).to_string(), value);
    }
}

impl Catalog {
    pub fn load(dir: &Path, c: &Config) -> io::Result<Self> {
        validate(c)?;
        let folder = dir.join("locales");
        fs::create_dir_all(&folder)?;
        let mut colors = colors();
        colors.extend(c.colors.clone());
        let name = &c.locale.0;
        let active = folder.join(format!("{name}.toml"));
        if name != "en_US" && !folder.join("en_US.toml").exists() {
            write(&folder.join("en_US.toml"), SOURCE)?;
        }
        let read = |path: &Path, full| {
            file(path, full).map_err(|e| io::Error::other(format!("{}: {e}", path.display())))
        };
        let mut server = read(&active, true)?;
        // Legacy tables remain editable and override file defaults without
        // rewriting administrators' config or losing exact-text keys.
        overlay(&mut server, &c.messages);
        let mut clients = BTreeMap::new();
        if c.use_client_locale {
            for entry in fs::read_dir(&folder)? {
                let path = entry?.path();
                if path.extension().and_then(|v| v.to_str()) != Some("toml") || path == active {
                    continue;
                }
                let code = normalized(&path.file_stem().unwrap().to_string_lossy());
                if code == normalized(name)
                    || clients.insert(code.clone(), read(&path, false)?).is_some()
                {
                    return Err(io::Error::other(format!("Duplicate locale {code}")));
                }
            }
        }
        for (code, old) in &c.languages {
            overlay(clients.entry(normalized(code)).or_default(), old);
        }
        Ok(Self {
            server,
            clients,
            colors,
        })
    }
    pub fn activate(self) {
        *ACTIVE.write().unwrap() = self;
    }
    pub fn startup(dir: &Path, c: &Config) {
        match Self::load(dir, c) {
            Ok(next) => next.activate(),
            Err(e) => {
                crate::log_error(&format!(
                    "Cannot load locales: {e}. Using built-in English."
                ));
                Self {
                    colors: colors(),
                    ..Default::default()
                }
                .activate();
            }
        }
    }
    fn get<'a>(&'a self, lang: &str, key: &str) -> Option<&'a str> {
        let short = lang.split('_').next().unwrap_or_default();
        self.clients
            .get(lang)
            .and_then(|m| m.get(key))
            .or_else(|| self.clients.get(short).and_then(|m| m.get(key)))
            .or_else(|| self.server.get(key))
            .or_else(|| EN.messages.get(key))
            .map(String::as_str)
    }

    fn syntax(&self, lang: &str, text: &str) -> String {
        let mut s = text.to_owned();
        for arg in [
            "password", "confirm", "old", "new", "player", "code", "address", "seconds", "page",
        ] {
            let key = format!("arguments.{arg}");
            let value = self.get(lang, &key).unwrap_or(arg);
            if arg != value {
                s = s.replace(&format!("<{arg}>"), &format!("<{value}>"));
                if arg != "confirm" {
                    s = s.replace(&format!("[{arg}]"), &format!("[{value}]"));
                }
            }
        }
        s
    }

    fn render(&self, lang: &str, key: &str, args: &[(&str, &str)]) -> String {
        let template = self.get(lang, key).unwrap_or(key);
        let styled = style(template, &self.colors);
        let formatted = if styled.contains(" <") && styled.contains('/') {
            self.syntax(lang, &styled)
        } else {
            styled
        };
        substitute(&formatted, args)
    }
    // Authentication logic returns English results, including results shared
    // by console and players. Resolve them at delivery for each recipient.
    fn line(&self, lang: &str, text: &str) -> String {
        if let Some(key) = EN.keys.get(text) {
            return self.render(lang, key, &[]);
        }
        if let Some(custom) = self.get(lang, text) {
            return style(custom, &self.colors);
        }
        if let Some((syntax, description)) = text.split_once(" — ")
            && syntax.starts_with('/')
        {
            let syntax = self
                .syntax(lang, syntax)
                .replace(" (alias /l)", &self.render(lang, "commands.alias", &[]));
            return format!("{syntax} — {}", self.line(lang, description));
        }
        if let Some((name, value)) = text.split_once(": ")
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            && EN.keys.get(value).is_some_and(|k| k.starts_with("admin."))
        {
            return format!("{name}: {}", self.line(lang, value));
        }
        for key in &EN.patterns {
            let template = &EN.messages[key];
            if let Some(mut args) = capture(template, text) {
                let mut localized = Vec::new();
                for (k, v) in &args {
                    if (*k == "source"
                        || (*k == "value" && !matches!(key.as_str(), "info.player" | "info.uuid")))
                        && EN.keys.get(*v).is_some_and(|s| s.starts_with("values."))
                        || (key == "antibot.attack_mode" && v.starts_with("active ("))
                    {
                        localized.push((*k, self.line(lang, v)));
                    } else if *k == "syntax" {
                        localized.push((*k, self.syntax(lang, v)));
                    }
                }
                for (k, v) in &localized {
                    if let Some(pair) = args.iter_mut().find(|(n, _)| n == k) {
                        pair.1 = v;
                    }
                }
                return self.render(lang, key, &args);
            }
        }
        text.into()
    }
}

// Match the fixed parts of a known template once, without recursively
// interpreting placeholders, tags or formatting codes inside values.
fn capture<'a>(mut template: &'a str, mut text: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let mut args = Vec::new();
    while let Some((prefix, tail)) = template.split_once('{') {
        text = text.strip_prefix(prefix)?;
        let (key, tail) = tail.split_once('}')?;
        let delimiter = tail.split('{').next()?;
        let end = if tail.contains('{') {
            text.find(delimiter)?
        } else {
            text.strip_suffix(delimiter)?.len()
        };
        args.push((key, &text[..end]));
        text = &text[end..];
        template = tail;
    }
    (text == template).then_some(args)
}

pub fn language(player: &Player) -> String {
    if ACTIVE.read().unwrap().clients.is_empty() {
        return String::new();
    }
    normalized(&player.get_locale())
}
pub fn translate(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    ACTIVE.read().unwrap().render(lang, key, args)
}
pub fn line(lang: &str, text: &str) -> String {
    ACTIVE.read().unwrap().line(lang, text)
}
pub fn player(p: &Player, text: &str) -> String {
    line(&language(p), text)
}
pub fn render(p: &Player, key: &str, args: &[(&str, &str)]) -> String {
    let lang = language(p);
    ACTIVE.read().unwrap().render(&lang, legacy_key(key), args)
}
pub fn hex(name: &str) -> String {
    ACTIVE.read().unwrap().colors[name].clone()
}
pub fn color(name: &str) -> (u8, u8, u8) {
    let c = rgb(&ACTIVE.read().unwrap().colors[name]).unwrap();
    (c.r, c.g, c.b)
}

// Migrate known 0.16 overrides only into new files. Never replace a locale
// an admin has already edited. Unknown or conflicting entries keep using
// the legacy overlay instead of being discarded.
pub fn migrate(path: &Path, c: &Config) -> io::Result<bool> {
    let dir = path.with_file_name("locales");
    if dir.exists() || (c.languages.is_empty() && c.messages.is_empty()) {
        return Ok(false);
    }
    let source = fs::read_to_string(path)?;
    let mut doc = source
        .parse::<toml_edit::DocumentMut>()
        .map_err(io::Error::other)?;
    let mut files: BTreeMap<String, Entries> = BTreeMap::new();
    overlay(files.entry(c.locale.0.clone()).or_default(), &c.messages);
    for (lang, old) in &c.languages {
        if lang.is_empty()
            || !lang
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Ok(false);
        }
        let name = normalized(lang);
        let name = if name == normalized(&c.locale.0) {
            // A client-only override cannot share the server fallback file.
            return Ok(false);
        } else if let Some((l, r)) = name.split_once('_') {
            format!("{l}_{}", r.to_ascii_uppercase())
        } else {
            name
        };
        let dst = files.entry(name).or_default();
        let mut extra = Entries::new();
        overlay(&mut extra, old);
        if extra.keys().any(|k| dst.contains_key(k)) {
            return Ok(false);
        }
        dst.extend(extra);
    }
    let mut outputs = Vec::new();
    for (code, entries) in files {
        let mut data = Value::Table(Default::default());
        for (key, value) in entries {
            let Some(template) = EN.messages.get(&key) else {
                return Ok(false);
            };
            if placeholders(template) != placeholders(&value) {
                return Ok(false);
            }
            let mut node = &mut data;
            for k in key.split('.') {
                node = node
                    .as_table_mut()
                    .unwrap()
                    .entry(k)
                    .or_insert(Value::Table(Default::default()));
            }
            *node = Value::String(value);
        }
        if code == c.locale.0 {
            merge(&mut data, &EN.tree)?;
        }
        outputs.push((
            dir.join(format!("{code}.toml")),
            toml::to_string_pretty(&data).map_err(io::Error::other)?,
        ));
    }
    doc.remove("messages");
    doc.remove("languages");
    doc["locale"] = toml_edit::value(&c.locale.0);
    if !doc.contains_key("use_client_locale") {
        doc["use_client_locale"] = toml_edit::value(!c.languages.is_empty());
    }
    let updated = doc.to_string();
    let _: Config = toml::from_str(&updated).map_err(io::Error::other)?;
    write(&path.with_extension("toml.bak"), &source)?;
    fs::create_dir_all(&dir)?;
    for (path, text) in outputs {
        write(&path, &text)?;
    }
    write(path, &updated)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("auth-{label}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[test]
    fn catalog_is_complete_and_default_results_round_trip() {
        let c = Catalog {
            colors: colors(),
            ..Default::default()
        };
        for (key, template) in &EN.messages {
            if key.starts_with("arguments.") || key.starts_with("audit.") {
                continue;
            }
            assert_eq!(EN.keys[template], *key);
            let mut sample = template.clone();
            for name in placeholders(template) {
                sample = sample.replace(&format!("{{{name}}}"), "123");
            }
            assert_eq!(c.line("", &sample), sample, "{key}");
        }
        assert!(EN.messages.len() > 245);
    }

    #[test]
    fn migration_preserves_config_and_translates_only_visible_fields() {
        let dir = temp("migration-locale");
        let path = dir.join("config.toml");
        let original = "# admin note\n[registration]\nenabled=false\n[messages]\nwelcome='Hello '\nregistered='Ready'\n[languages.fr_ca]\nlogin_prompt='Prompt'\n";
        fs::write(&path, original).unwrap();
        let (cfg, _) = Config::startup(&path).unwrap();
        assert!(cfg.messages.is_empty() && cfg.languages.is_empty() && cfg.use_client_locale);
        assert!(
            !cfg.registration.enabled
                && fs::read_to_string(&path).unwrap().contains("# admin note")
        );
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
            original
        );
        let c = Catalog::load(&dir, &cfg).unwrap();
        assert_eq!(c.line("fr_ca", crate::state::LOGIN), "Prompt");
        assert_eq!(c.line("fr_ca", "Registered and signed in."), "Ready");
        assert_eq!(
            c.render("", "login.welcome", &[("player", "Alex")]),
            "Hello Alex!"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn regional_override_does_not_become_the_server_default() {
        let dir = temp("regional-locale");
        let path = dir.join("config.toml");
        fs::write(&path, "[languages.en_us]\nlogin_prompt='Regional'\n").unwrap();
        let (cfg, _) = Config::startup(&path).unwrap();
        let c = Catalog::load(&dir, &cfg).unwrap();
        assert_eq!(c.line("en_us", crate::state::LOGIN), "Regional");
        assert_eq!(c.line("fr_ca", crate::state::LOGIN), crate::state::LOGIN);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dynamic_fields_colors_and_fallback() {
        let mut c = Catalog {
            colors: colors(),
            ..Default::default()
        };
        for (key, text) in [
            ("login.incorrect_password", "{attempts} left"),
            ("commands.usage", "Syntax {syntax}"),
            ("arguments.password", "secret"),
            ("info.status", "State {value}"),
            ("values.authenticated", "OK"),
            ("values.state_manual", "staff"),
            ("antibot.active", "{seconds}s ({source})"),
            ("antibot.attack_mode", "Mode {value}"),
            ("backup.info", "{count} at {date} / {size} / {id}"),
            ("login.welcome", "<success>{player}<reset>"),
        ] {
            c.server.insert(key.into(), text.into());
        }
        assert_eq!(
            c.line(
                "",
                "Login failed. Check your name and password. Attempts remaining: 2."
            ),
            "2 left"
        );
        assert_eq!(
            c.line("", "Usage: /login <password>"),
            "Syntax /login <secret>"
        );
        assert_eq!(c.line("", "Status: Authenticated"), "State OK");
        assert_eq!(
            c.line("", "Attack mode: active (manual, 42s remaining)"),
            "Mode 42s (staff)"
        );
        assert_eq!(
            c.line(
                "",
                "123-manual • today • 100 bytes • Accounts: 7 • Integrity verified."
            ),
            "7 at today / 100 / 123-manual"
        );
        assert_eq!(
            c.render("", "login.welcome", &[("player", "&a{player}<error>")]),
            "§x§9§7§C§1§9§E&a{player}<error>§r"
        );
        assert_eq!(
            style("&#112233&lBold&&", &c.colors),
            "§x§1§1§2§2§3§3§lBold&"
        );
    }

    #[test]
    fn invalid_locale_files_and_paths_are_rejected() {
        let dir = temp("bad-locale");
        let mut cfg = Config::default();
        cfg.locale.0 = "../outside".into();
        assert!(Catalog::load(&dir, &cfg).is_err());
        cfg.locale.0 = "en_US".into();
        let folder = dir.join("locales");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("en_US.toml");
        for body in [
            "[login",
            "[login]\nretry='Later'",
            "[login]\nretry='{wrong}'",
            "[login]\nprompt=12",
        ] {
            fs::write(&path, body).unwrap();
            assert!(Catalog::load(&dir, &cfg).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), body);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
