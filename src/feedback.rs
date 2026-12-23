use crate::config::LoginEffects;
use pumpkin_plugin_api::{
    Player,
    common::{NamedColor, RgbColor},
    host::sounds::{Sound, SoundCategory},
    particles::Particle,
    text::TextComponent,
};

// PumpkinEss highlight, success and error accents.
const GOLD: (u8, u8, u8) = (216, 192, 146);
const GREEN: (u8, u8, u8) = (151, 193, 158);
const RED: (u8, u8, u8) = (217, 139, 139);

fn accent(text: &str, (r, g, b): (u8, u8, u8)) -> TextComponent {
    TextComponent::text(text).color_rgb(RgbColor { r, g, b })
}

fn gray(text: &str) -> TextComponent {
    TextComponent::text(text).color_named(NamedColor::Gray)
}

pub fn message(text: &str, error: bool) -> TextComponent {
    if !error && matches!(text, "Since startup" | "PumpkinEssAuth") {
        return accent(text, GOLD);
    }
    let plain = |s: &str| {
        if error { accent(s, RED) } else { gray(s) }
    };
    if let Some(syntax) = text.strip_prefix("Usage: ") {
        return gray("Usage: ").add_child(accent(syntax, GOLD));
    }
    if let Some((syntax, description)) = text.split_once(" — ")
        && syntax.starts_with('/')
    {
        return accent(syntax, GOLD).add_child(gray(&format!(" — {description}")));
    }
    let mut out = plain("");
    let mut rest = text;
    if !error {
        let status = [
            "Registered and signed in.",
            "Signed in.",
            "Signed out.",
            "Password changed.",
            "Account deleted.",
            "2FA enabled.",
            "2FA disabled.",
            "2FA settings updated.",
            "Setup cancelled.",
            "Recovery codes regenerated.",
            "Account unlocked.",
            "Address unlocked.",
            "Account registered.",
            "Password reset.",
            "Welcome back!",
            "Reconnect session revoked.",
            "PumpkinEssAuth configuration reloaded.",
            "Signed in by an administrator.",
            "Signed out by an administrator.",
        ];
        // Account details and statistics use the same label/value order as /whois.
        if let Some((label, value)) = text.split_once(": ") {
            if !status.iter().any(|prefix| value.starts_with(prefix)) && !value.contains(" /") {
                return gray(&format!("{label}: ")).add_child(accent(value, GOLD));
            }
            out = accent(label, GOLD).add_child(gray(": "));
            rest = value;
        }
        if let Some(label) = status.into_iter().find(|label| rest.starts_with(label)) {
            out = out.add_child(accent(label, GREEN));
            rest = &rest[label.len()..];
        }
    }
    // Only format usage strings produced by the server, never command input.
    while let Some((prefix, usage)) = rest.split_once('/') {
        out = out.add_child(plain(prefix));
        rest = &rest[prefix.len()..];
        let mut end = 1 + usage.bytes().take_while(u8::is_ascii_alphanumeric).count();
        if let Some(subcommand) = rest.strip_prefix("/pea ") {
            end += 1 + subcommand
                .bytes()
                .take_while(u8::is_ascii_alphanumeric)
                .count();
        }
        if let Some(sub) = rest.strip_prefix("/pea 2fa ") {
            end += 1 + sub.bytes().take_while(u8::is_ascii_alphanumeric).count();
        }
        while rest[end..].starts_with(" <")
            && let Some(close) = rest[end..].find('>')
        {
            end += close + 1;
        }
        if let Some((command, _)) = rest.split_once(" confirm.")
            && !command.contains('.')
        {
            end = command.len() + " confirm".len();
        }
        out = out.add_child(accent(&rest[..end], GOLD));
        rest = &rest[end..];
    }
    if rest.is_empty() {
        out
    } else {
        out.add_child(plain(rest))
    }
}

pub fn shared_accounts(player: &Player, names: &[String]) {
    for chunk in names.chunks(8) {
        let mut line = gray("Registration IP shared with: ");
        for (index, name) in chunk.iter().enumerate() {
            if index > 0 {
                line = line.add_child(gray(", "));
            }
            line =
                line.add_child(accent(name, GOLD).click_run_command(&format!("/pea info {name}")));
        }
        player.send_system_message(line, false);
    }
}

impl crate::Gate {
    pub fn translate(&self, player: &Player, key: &str, default: &str) -> String {
        let locale = player.get_locale();
        self.0
            .lock()
            .unwrap()
            .config
            .translated(&locale, key, default)
    }

    pub fn tell(&self, player: &Player, text: &str, error: bool) {
        for line in text.lines() {
            let key = match line {
                crate::state::two_factor::VERIFY => "factor_prompt",
                crate::state::two_factor::ENROLL => "enroll_prompt",
                "2FA enabled." => "factor_enabled",
                "2FA disabled." => "factor_disabled",
                crate::state::LOGIN => "login_prompt",
                crate::state::REGISTER => "register_prompt",
                "Registered and signed in." => "registered",
                "Signed in. Welcome back!" => "signed_in",
                "Welcome back! Your session was restored." => "restored",
                "Signed out. Use /login <password>." => "signed_out",
                "Password changed." => "password_changed",
                "You must be signed in and have permission to do that." => "no_permission",
                _ => line,
            };
            let translated = self.translate(player, key, line);
            let mut component = message(&translated, error);
            if matches!(
                key,
                "login_prompt" | "register_prompt" | "factor_prompt" | "enroll_prompt"
            ) && crate::dialogs::supported(player)
            {
                component =
                    component.add_child(accent(" [Open]", GOLD).click_run_command("/pea dialog"));
            }
            player.send_system_message(component, false);
        }
    }
}

impl LoginEffects {
    pub fn play(self, gate: &crate::Gate, player: &Player, registered: bool) {
        // Keep effects private and let the client fade them without delaying play.
        if self.action_bar {
            let greeting = if registered {
                gate.translate(player, "welcome", "Welcome, ")
            } else {
                gate.translate(player, "welcome_back", "Welcome back, ")
            };
            player.show_actionbar(
                gray(&greeting)
                    .add_child(accent(&player.get_name(), GOLD))
                    .add_child(gray("!")),
            );
        }
        if self.particles {
            let (x, y, z) = player.get_position();
            player.spawn_particles(
                Particle::EndRod,
                (x, y + 1.1, z),
                16,
                (0.65, 0.35, 0.65),
                0.035,
            );
        }
        if self.sound {
            player.play_sound(
                Sound::BlockAmethystBlockChime,
                SoundCategory::Players,
                0.45,
                1.15,
            );
        }
    }
}

// The native fill palette has no gray. Use its neutral white texture and
// interpolate the RGB title from soft gray to PumpkinEss red over five seconds.
const WHITE_BAR: u8 = 6;
const RED_BAR: u8 = 2;
const WARNING: u64 = 10;
fn title_color(left: f32) -> (u8, u8, u8) {
    let t = ((15.0 - left) / 5.0).clamp(0.0, 1.0);
    let blend = |from: f32, to: u8| (from + (to as f32 - from) * t).round() as u8;
    (blend(183., RED.0), blend(186., RED.1), blend(190., RED.2))
}

impl crate::Gate {
    pub fn update_bar(&self, player: &Player, now: std::time::Instant) {
        let entity = player.as_entity().get_id();
        let update = {
            let mut state = self.0.lock().unwrap();
            if let Some((login, left, health)) = state.countdown(entity, now) {
                let seconds = left.as_secs_f64().ceil() as u64;
                let previous = state.bars.insert(entity, seconds);
                Some((previous, login, left.as_secs_f32(), seconds, health))
            } else if state.bars.remove(&entity).is_some() {
                None
            } else {
                return;
            }
        };
        let id = pumpkin_plugin_api::uuid::parse("8b622a5f-ce30-4b51-9db3-bd63bea4a681").unwrap();
        let Some((previous, login, left, seconds, health)) = update else {
            player.send_bossbar_raw(id, 1, None, 0., WHITE_BAR, 0, 0);
            return;
        };
        let urgent = seconds <= WARNING;
        let color = if urgent { RED_BAR } else { WHITE_BAR };
        if previous != Some(seconds) || (10.0..15.0).contains(&left) {
            let (key, default) = if let Some(prompt) = self.0.lock().unwrap().factor_prompt(entity)
            {
                if prompt == crate::state::two_factor::ENROLL {
                    ("enroll_bar", "Set up 2FA • {seconds}s")
                } else {
                    ("factor_bar", "Two-factor authentication • {seconds}s")
                }
            } else if login {
                ("login_bar", "Sign in • {seconds}s")
            } else {
                ("register_bar", "Register • {seconds}s")
            };
            let title = self
                .translate(player, key, default)
                .replace("{seconds}", &seconds.to_string());
            player.send_bossbar_raw(
                id,
                if previous.is_none() { 0 } else { 3 },
                Some(accent(&title, title_color(left))),
                health,
                color,
                0,
                0,
            );
        }
        if let Some(old) = previous {
            if (old <= WARNING) != urgent {
                player.send_bossbar_raw(id, 4, None, health, color, 0, 0);
            }
            player.send_bossbar_raw(id, 2, None, health, color, 0, 0);
        }
    }
}

impl crate::Gate {
    pub fn factor_reply(&self, player: &Player, reply: crate::state::two_factor::Reply) {
        use crate::state::two_factor::Reply;
        let copy = |label: &str, value: &str| accent(label, GOLD).click_copy_to_clipboard(value);
        match reply {
            Reply::Message(msg) => {
                self.tell(player, &msg, false);
                let offer = {
                    let state = self.0.lock().unwrap();
                    state.config.two_factor.enabled
                        && state.config.two_factor.allow_enrollment
                        && state.signed_in(player.as_entity().get_id())
                        && !state.enrolled(&player.get_name())
                };
                if offer && crate::dialogs::supported(player) {
                    player.send_system_message(
                        accent("[Set up authenticator]", GOLD).click_run_command("/pea dialog"),
                        false,
                    );
                }
            }
            Reply::Setup(key, uri) => {
                self.tell(
                    player,
                    "Add this account to your authenticator. Keep the setup key private.",
                    false,
                );
                player.send_system_message(
                    copy("[Copy setup key]", &key)
                        .add_child(gray("  "))
                        .add_child(copy("[Copy setup link]", &uri)),
                    false,
                );
                if crate::dialogs::supported(player) {
                    player.send_system_message(
                        accent("[Open QR setup]", GOLD).click_run_command("/pea dialog"),
                        false,
                    );
                }
                let (issuer, seconds) = {
                    let state = self.0.lock().unwrap();
                    (
                        state.config.two_factor.issuer.clone(),
                        state.config.two_factor.setup_timeout_seconds,
                    )
                };
                self.tell(
                    player,
                    &format!(
                        "{issuer} • {}\nVerify with /pea 2fa confirm <code> within {seconds}s.",
                        player.get_name()
                    ),
                    false,
                );
            }
            Reply::Codes(codes, replaced) => {
                self.tell(
                    player,
                    if replaced {
                        "Recovery codes regenerated. Previous codes are invalid."
                    } else {
                        "2FA enabled."
                    },
                    false,
                );
                if !codes.is_empty() {
                    self.tell(
                        player,
                        "Keep these single-use recovery codes safe. They will not be shown again.",
                        false,
                    );
                    for code in &codes {
                        player.send_system_message(copy(code, code), false);
                    }
                    player.send_system_message(copy("[Copy all codes]", &codes.join("\n")), false);
                }
            }
        }
    }
}
