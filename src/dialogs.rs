// Pumpkin 0.3.1 exposes Java 26.4 and 26.4.1 as V264. Its dialog API lacks
// named inputs, max_length and dynamic/custom submission for form values.
// Encode network NBT directly so secrets never enter a console command.
use crate::{
    Gate, factor, locale,
    state::{
        self,
        two_factor::{ENROLL, Reply, VERIFY},
    },
};
use pumpkin_plugin_api::{
    Player, Server,
    events::{DialogClickActionEvent, EventHandler, EventRef},
    host::player::JavaMinecraftVersion,
};
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Visuals {
    pub forms: HashMap<u32, Vec<String>>,
    pub maps: HashMap<u32, Instant>,
}

pub fn supported(player: &Player) -> bool {
    player
        .as_java()
        .is_some_and(|j| j.get_version() == JavaMinecraftVersion::V264)
}

fn button(label: &str, action: Value) -> Value {
    let color = match label {
        "Change password" | "Verify" | "Register" | "Sign in" | "Start setup" => {
            locale::hex("success")
        }
        "Cancel setup" => locale::hex("error"),
        _ => locale::hex("highlight"),
    };
    json!({"label":{"text":label,"color":color},"width":145,"action":action})
}

fn screen(title: &str, body: &str, actions: Vec<Value>) -> Value {
    json!({"type":"minecraft:multi_action", "title":{"text":title,"color":locale::hex("highlight")},
        "body":{"type":"minecraft:plain_message","contents":{"text":body,"color":locale::hex("primary")},"width":300},
        "columns":actions.len().min(2),"actions":actions,"exit_action":{"label":"Close"},
        "pause":false,"can_close_with_escape":true})
}

fn send(player: &Player, mut screen: Value) -> bool {
    let Some(java) = player.as_java() else {
        return false;
    };
    localize_screen(&mut screen, &locale::language(player));
    let Ok(bytes) = fastnbt::to_bytes_with_opts(&screen, fastnbt::SerOpts::network_nbt()) else {
        return false;
    };
    let mut packet = vec![0]; // inline dialog, not a registry reference
    packet.extend(bytes);
    java.send_raw_packet(144, &packet);
    true
}

fn input(key: &str, label: &str, max: u32) -> Value {
    json!({"type":"minecraft:text","key":key,"label":label,"width":296,"max_length":max})
}

impl Gate {
    pub fn open_form(&self, player: &Player) {
        self.show_form(player, false);
    }

    pub fn password_form(&self, player: &Player) {
        self.show_form(player, true);
    }

    fn show_form(&self, player: &Player, change: bool) {
        self.end_map(player);
        if !supported(player) {
            self.tell(player, "Use the chat commands on this client.", false);
            return;
        }
        let id = player.as_entity().get_id();
        let name = player.get_name();
        let Ok(nonce) = getrandom::u64() else { return };
        let token = format!("pumpkinessauth:{nonce:016x}/");
        let submit = |label, verb: &str| {
            button(
                label,
                json!({"type":"minecraft:dynamic/custom","id":format!("{token}{verb}")}),
            )
        };
        let password = || input("value", "Password", 100);
        let mut state = self.0.lock().unwrap();
        let cfg = &state.config.two_factor;
        let pending = state.factor_prompt(id);
        let picture;
        let (title, body, fields, actions) = if let Some(challenge) = state.captchas.get(&id) {
            picture = challenge.picture();
            (
                "Verification",
                picture.as_str(),
                vec![input(
                    "value",
                    &format!(
                        "Enter the four digits • Attempts left: {}",
                        challenge.remaining
                    ),
                    4,
                )],
                vec![submit("Verify", "captcha")],
            )
        } else if change {
            if !state.signed_in(id) {
                return;
            }
            let mut fields = vec![
                input("value", "Current password", 100),
                input("new", "New password", 100),
                input("repeat", "Repeat new password", 100),
            ];
            if cfg.enabled && state.enrolled(&name) {
                fields.push(input("code", "Authenticator code", 6));
            }
            (
                "Change password",
                "Choose a unique password.",
                fields,
                vec![submit("Change password", "change")],
            )
        } else if let Some(setup) = state
            .factors
            .setups
            .get(&id)
            .filter(|s| s.until > Instant::now())
        {
            let (key, uri) = factor::setup(&setup.secret, &cfg.issuer, &name);
            (
                "Connect your authenticator",
                "Scan the map or copy the key, then enter the six digits from your app.",
                vec![input("value", "Authenticator code", 6)],
                vec![
                    submit("Verify", "confirm"),
                    button(
                        "Show QR map",
                        json!({"type":"minecraft:custom","id":format!("{token}map")}),
                    ),
                    button(
                        "Copy setup key",
                        json!({"type":"minecraft:copy_to_clipboard","value":key}),
                    ),
                    button(
                        "Copy setup link",
                        json!({"type":"minecraft:copy_to_clipboard","value":uri}),
                    ),
                ],
            )
        } else if pending == Some(VERIFY) {
            let mut actions = vec![submit("Sign in", "verify")];
            if cfg.allow_recovery_codes {
                actions.push(submit("Use recovery code", "recover"));
            }
            (
                "Two-factor authentication",
                "Enter your six-digit code, or use a single-use recovery code if available.",
                vec![input("value", "Code", 32)],
                actions,
            )
        } else if state.signed_in(id) || pending == Some(ENROLL) {
            if !cfg.enabled || !cfg.allow_enrollment || state.enrolled(&name) {
                drop(state);
                self.tell(player, "No setup available. Check /2fa for status.", false);
                return;
            }
            (
                "Set up two-factor authentication",
                "Confirm your password to connect an authenticator.",
                vec![password()],
                vec![submit("Start setup", "enable")],
            )
        } else if !matches!(state.prompt(&name), state::REGISTER | state::LOGIN) {
            let prompt = state.prompt(&name);
            drop(state);
            self.tell(player, prompt, true);
            return;
        } else if state.prompt(&name) == state::REGISTER {
            (
                "Create your account",
                "Choose a unique password.",
                vec![password(), input("repeat", "Repeat password", 100)],
                vec![submit("Register", "register")],
            )
        } else {
            (
                "Welcome back",
                "Enter your password to sign in.",
                vec![password()],
                vec![submit("Sign in", "login")],
            )
        };
        // Keep only one-use action IDs, never a dialog containing setup secrets.
        let mut allowed: Vec<String> = actions
            .iter()
            .filter_map(|a| a["action"]["id"].as_str().map(str::to_owned))
            .collect();
        let cancel = allowed.contains(&format!("{token}confirm"));
        if cancel {
            allowed.push(format!("{token}cancel"));
        }
        state.visuals.forms.insert(id, allowed);
        drop(state);
        let mut dialog = screen(title, body, actions);
        dialog["inputs"] = json!(fields);
        if cancel {
            dialog["exit_action"] = button(
                "Cancel setup",
                json!({"type":"minecraft:custom","id":format!("{token}cancel")}),
            );
        }
        if !send(player, dialog) {
            self.tell(
                player,
                "Could not open the dialog. Use the chat commands.",
                true,
            );
        }
    }

    pub fn visual_reply(&self, player: &Player, reply: &Reply) -> bool {
        match reply {
            Reply::Setup(..) => {
                self.open_form(player);
                true
            }
            Reply::Codes(codes, _) if !codes.is_empty() => {
                let rows = codes.join("\n");
                send(
                    player,
                    screen(
                        "Save your recovery codes",
                        &format!("Each code works once. Save these before closing.\n\n{rows}"),
                        vec![button(
                            "Copy all codes",
                            json!({"type":"minecraft:copy_to_clipboard","value":codes.join("\n")}),
                        )],
                    ),
                )
            }
            _ => false,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Fields<'a> {
    value: &'a str,
    repeat: Option<&'a str>,
    new: Option<&'a str>,
    code: Option<&'a str>,
}

// Accept only the bounded string fields our dialogs produce. No arbitrary
// NBT trees or client-provided command names enter the command dispatcher.
fn fields(mut data: &[u8]) -> Option<Fields<'_>> {
    fn string<'a>(data: &mut &'a [u8]) -> Option<&'a str> {
        let (len, rest) = data.split_first_chunk::<2>()?;
        let (s, rest) = rest.split_at_checked(u16::from_be_bytes(*len) as usize)?;
        *data = rest;
        std::str::from_utf8(s).ok()
    }
    // Pumpkin consumes the first byte of the payload length as a presence flag.
    if data.len() > 1024 {
        return None;
    }
    if data.len() > 128 && data[0] as usize == (data.len() - 1) >> 7 {
        data = &data[1..];
    }
    data = data.strip_prefix(&[10])?;
    let (mut first, mut repeat, mut new, mut code) = (None, None, None, None);
    while let Some(rest) = data.strip_prefix(&[8]) {
        data = rest;
        let key = string(&mut data)?;
        let value = string(&mut data)?;
        if value.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        match key {
            "value" if first.is_none() => first = Some(value),
            "new" if new.is_none() => new = Some(value),
            "code" if code.is_none() => code = Some(value),
            "repeat" if repeat.is_none() => repeat = Some(value),
            _ => return None,
        }
    }
    if data != [0] {
        return None;
    }
    Some(Fields {
        value: first?,
        repeat,
        new,
        code,
    })
}

impl EventHandler<DialogClickActionEvent> for Gate {
    async fn handle(&self, server: Server, handle: EventRef<'_, DialogClickActionEvent>) {
        let Ok(mut event) = handle.get() else { return };
        if event.cancelled || !event.id.starts_with("pumpkinessauth:") {
            return;
        }
        let id = event.player.as_entity().get_id();
        let payload = event.payload.take();
        let action = event.id.clone();
        event.cancelled = true;
        if handle.set(event).is_err() {
            return;
        }
        let Ok(event) = handle.get() else { return };
        let player = &event.player;
        if !supported(player)
            || !player
                .has_permission(crate::commands::permission("pea"))
                .await
        {
            return;
        }
        {
            let mut state = self.0.lock().unwrap();
            if !state
                .visuals
                .forms
                .get(&id)
                .is_some_and(|ids| ids.contains(&action))
            {
                return;
            }
            state.visuals.forms.remove(&id);
        }
        let Some((_, verb)) = action.split_once('/') else {
            return;
        };
        if verb == "cancel" {
            self.process(&server, player, "2fa cancel", true, true)
                .await;
            return;
        }
        if verb == "map" {
            self.show_map(player);
            return;
        }
        let Some(Fields {
            value,
            repeat,
            new,
            code,
        }) = payload.as_deref().and_then(fields)
        else {
            self.tell(
                player,
                "Fill in the fields without spaces. Reopen with /pea dialog.",
                true,
            );
            return;
        };
        if verb == "change" {
            let (Some(new), Some(repeat)) = (new, repeat) else {
                return;
            };
            if new != repeat {
                self.tell(
                    player,
                    "Passwords do not match. Try /changepassword again.",
                    true,
                );
                return;
            }
            let mut command = format!("changepassword {value} {new}");
            if let Some(code) = code {
                command.push(' ');
                command.push_str(code);
            }
            self.process(&server, player, &command, true, true).await;
            return;
        }
        if new.is_some() || code.is_some() {
            return;
        }
        let command = match (verb, repeat) {
            ("register", Some(other)) => format!("register {value} {other}"),
            ("captcha", None) => format!("captcha {value}"),
            ("login", None) => format!("login {value}"),
            ("verify", None) => format!("2fa {value}"),
            ("confirm" | "enable" | "recover", None) => format!("2fa {verb} {value}"),
            _ => return,
        };
        self.process(&server, player, &command, verb != "verify", true)
            .await;
    }
}

// Protocols 778 and 779. A private high map ID, never allocated in the world.
// The client sees the preview only while its real offhand is empty.
pub const SCAN_SECONDS: u64 = 30;
const MAP_ID: [u8; 4] = [0x80, 0x80, 0x80, 1];
fn pixels(uri: &str) -> Option<Vec<u8>> {
    let qr = QrCode::encode_binary(uri.as_bytes(), QrCodeEcc::Medium).ok()?;
    let side = qr.size() as usize;
    let scale = 128 / (side + 8);
    if scale == 0 {
        return None;
    }
    let offset = (128 - side * scale) / 2;
    let mut data = vec![34; 128 * 128];
    for y in 0..side * scale {
        for x in 0..side * scale {
            if qr.get_module((x / scale) as i32, (y / scale) as i32) {
                data[(offset + y) * 128 + offset + x] = 119;
            }
        }
    }
    Some(data)
}
fn patch(data: &[u8]) -> Vec<u8> {
    let mut bytes = MAP_ID.to_vec();
    // Scale, locked, no icons, 128x128 patch at (0,0), VarInt length.
    bytes.extend([0, 1, 0, 128, 128, 0, 0, 0x80, 0x80, 1]);
    bytes.extend(data);
    bytes
}
impl Gate {
    fn show_map(&self, player: &Player) {
        let Some(java) = player.as_java() else { return };
        let id = player.as_entity().get_id();
        if player.get_inventory().get_off_hand().is_some() {
            self.tell(player, "Empty your offhand, then reopen /pea dialog.", true);
            return;
        }
        let now = Instant::now();
        let state = self.0.lock().unwrap();
        let Some(setup) = state.factors.setups.get(&id).filter(|s| s.until > now) else {
            return;
        };
        let until = setup.until.min(now + Duration::from_secs(SCAN_SECONDS));
        let (_, uri) = factor::setup(
            &setup.secret,
            &state.config.two_factor.issuer,
            &player.get_name(),
        );
        drop(state);
        let Some(data) = pixels(&uri) else {
            self.tell(player, "Use the manual setup key in /pea dialog.", true);
            return;
        };
        self.0.lock().unwrap().visuals.maps.insert(id, until);
        java.send_raw_packet(53, &patch(&data));
        // Offhand, count 1, filled_map (1262), one added component, map_id (49).
        let mut slot = vec![40, 1, 0xee, 9, 1, 0, 49];
        slot.extend(MAP_ID);
        java.send_raw_packet(111, &slot);
        self.render_bar(player, now, true);
        player.send_system_message(
            crate::feedback::formatted(
                &locale::player(
                    player,
                    "Scan the map. Setup reopens automatically, or use /pea dialog now.",
                ),
                false,
            )
            .click_run_command("/pea dialog"),
            false,
        );
    }

    pub fn refresh_map(&self, player: &Player, id: u32, now: Instant) {
        let reopen = {
            let state = self.0.lock().unwrap();
            let Some(until) = state.visuals.maps.get(&id) else {
                return;
            };
            let active = state.factors.setups.get(&id).is_some_and(|s| s.until > now)
                && !state.expired(id, now);
            if active && now < *until {
                return;
            }
            active
        };
        if self.end_map(player) && reopen {
            self.open_form(player);
        }
    }

    pub fn end_map(&self, player: &Player) -> bool {
        let id = player.as_entity().get_id();
        if self.0.lock().unwrap().visuals.maps.remove(&id).is_none() {
            return false;
        }
        if let Some(java) = player.as_java() {
            java.send_raw_packet(53, &patch(&[0; 128 * 128]));
            // The client may have moved the preview. Pumpkin's delta sync
            // cannot see a client-only item. Never erase a real stack.
            let inventory = player.get_inventory();
            inventory.sync();
            for slot in (0..36).chain([40]) {
                if player.get_inventory_item(slot).is_none() {
                    java.send_raw_packet(111, &[slot, 0]);
                }
            }
            if inventory.get_cursor_item().is_none() {
                java.send_raw_packet(99, &[0]);
            }
        }
        self.render_bar(player, Instant::now(), true);
        true
    }
}

#[test]
fn only_bounded_text_fields_are_valid() {
    let valid = b"\x0a\x08\x00\x05value\x00\x03123\x00";
    assert_eq!(
        fields(valid),
        Some(Fields {
            value: "123",
            repeat: None,
            new: None,
            code: None
        })
    );
    for n in 0..valid.len() {
        assert!(fields(&valid[..n]).is_none());
    }
    assert!(fields(b"\x0a\x08\x00\x05value\x00\x031 3\x00").is_none());
    assert!(fields(&[10; 1025]).is_none());
    assert!(fields(b"\x0a\x08\x00\x05value\x00\x011\x08\x00\x05value\x00\x012\x00").is_none());
}

// Only edit visible text components. Action IDs, clipboard data and input
// keys are protocol fields and must never be looked up in a translation.
fn localize_screen(screen: &mut Value, lang: &str) {
    fn label(field: &mut Value, lang: &str) {
        if let Some(text) = field.as_str() {
            let result = locale::line(lang, text);
            *field = if result.contains('§') {
                styled_label(&result, None)
            } else {
                Value::String(result)
            };
        } else if let Some(text) = field["text"].as_str() {
            let result = if let Some((prompt, codes)) = text.split_once("\n\n") {
                format!("{}\n\n{codes}", locale::line(lang, prompt))
            } else {
                locale::line(lang, text)
            };
            *field = styled_label(&result, field["color"].as_str());
        }
    }
    label(&mut screen["title"], lang);
    label(&mut screen["body"]["contents"], lang);
    label(&mut screen["exit_action"]["label"], lang);
    for key in ["inputs", "actions"] {
        if let Some(items) = screen.get_mut(key).and_then(Value::as_array_mut) {
            for item in items {
                label(&mut item["label"], lang);
            }
        }
    }
}

// Native dialogs need structured JSON text, including for legacy colors.
fn styled_label(s: &str, base: Option<&str>) -> Value {
    let mut root = json!({"text":""});
    if let Some(color) = base {
        root["color"] = json!(color);
    }
    if !s.contains('§') {
        root["text"] = json!(s);
        return root;
    }
    let mut parts = Vec::new();
    let mut attrs = json!({});
    let mut rest = s;
    while let Some((prefix, tail)) = rest.split_once('§') {
        if !prefix.is_empty() {
            attrs["text"] = json!(prefix);
            parts.push(attrs.clone());
        }
        let Some(code) = tail.chars().next() else {
            rest = "";
            break;
        };
        rest = &tail[code.len_utf8()..];
        if code == 'x' {
            let mut hex = String::from("#");
            for _ in 0..6 {
                if let Some(d) = rest
                    .strip_prefix('§')
                    .and_then(|v| v.chars().next())
                    .filter(char::is_ascii_hexdigit)
                {
                    hex.push(d);
                    rest = &rest[3..];
                }
            }
            if hex.len() == 7 {
                attrs = json!({"color":hex});
            }
        } else if let Some(i) = code.to_digit(16) {
            let color = [
                "black",
                "dark_blue",
                "dark_green",
                "dark_aqua",
                "dark_red",
                "dark_purple",
                "gold",
                "gray",
                "dark_gray",
                "blue",
                "green",
                "aqua",
                "red",
                "light_purple",
                "yellow",
                "white",
            ][i as usize];
            attrs = json!({"color":color});
        } else if code == 'r' {
            attrs = json!({});
        } else if let Some(i) = "klmno".find(code) {
            attrs[[
                "obfuscated",
                "bold",
                "strikethrough",
                "underlined",
                "italic",
            ][i]] = json!(true);
        }
    }
    if !rest.is_empty() {
        attrs["text"] = json!(rest);
        parts.push(attrs);
    }
    if !parts.is_empty() {
        root["extra"] = json!(parts);
    }
    root
}
