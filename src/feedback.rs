use crate::config::LoginEffects;
use pumpkin_plugin_api::{
    Player,
    common::{NamedColor, RgbColor},
    host::sounds::{Sound, SoundCategory},
    particles::Particle,
    text::TextComponent,
};

// PumpkinEss utility, teleport, economy, home and error accents.
const GOLD: (u8, u8, u8) = (216, 192, 146);
const TEAL: (u8, u8, u8) = (133, 199, 193);
const GREEN: (u8, u8, u8) = (151, 193, 158);
const BLUE: (u8, u8, u8) = (148, 189, 222);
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
    let (mut out, body) = match text.split_once(": ") {
        Some((name, rest)) if !error => (accent(name, BLUE).add_child(plain(": ")), rest),
        _ => (plain(""), text),
    };
    let mut rest = body;
    if !error {
        let status = [
            "Registered and signed in",
            "Signed in",
            "Password changed",
            "Account deleted",
            "Account unlocked",
            "Address unlocked",
            "Account registered",
            "Password reset",
            "Welcome back",
            "Reconnect session revoked",
        ];
        if let Some(label) = status.into_iter().find(|label| body.starts_with(label)) {
            out = out.add_child(accent(label, GREEN));
            rest = &body[label.len()..];
        }
    }
    // Only format usage strings produced by the server, never command input.
    while let Some((prefix, usage)) = rest.split_once('/') {
        out = out.add_child(plain(prefix));
        rest = &rest[prefix.len()..];
        let mut end = 1 + usage.bytes().take_while(u8::is_ascii_alphabetic).count();
        if let Some(subcommand) = rest.strip_prefix("/pea ") {
            end += 1 + subcommand
                .bytes()
                .take_while(u8::is_ascii_alphabetic)
                .count();
        }
        while rest[end..].starts_with(" <")
            && let Some(close) = rest[end..].find('>')
        {
            end += close + 1;
        }
        out = out.add_child(accent(&rest[..end], TEAL));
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
        let mut line = accent("Registration IP shared with", BLUE).add_child(gray(": "));
        for (index, name) in chunk.iter().enumerate() {
            if index > 0 {
                line = line.add_child(gray(", "));
            }
            line =
                line.add_child(accent(name, TEAL).click_run_command(&format!("/pea info {name}")));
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
            player.send_system_message(message(&translated, error), false);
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
            let (key, default) = if login {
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
