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

pub fn tell(player: &Player, text: &str, error: bool) {
    player.send_system_message(message(text, error), false);
}

impl LoginEffects {
    pub fn play(self, player: &Player, registered: bool) {
        // Keep effects private and let the client fade them without delaying play.
        if self.action_bar {
            let greeting = if registered {
                "Welcome, "
            } else {
                "Welcome back, "
            };
            player.show_actionbar(
                gray(greeting)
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
