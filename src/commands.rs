use crate::{Gate, tell};
use pumpkin_plugin_api::{
    Context, Player, Server,
    command::{
        Arg, ArgumentType, Command, CommandError, CommandNode, CommandSender, ConsumedArgs,
        StringType,
    },
    commands::CommandHandler,
    permission::{Permission, PermissionDefault, PermissionLevel},
    text::TextComponent,
    uuid,
};
use std::time::Instant;

const COMMANDS: &[(&str, &str, &str)] = &[
    ("login", "Sign in to your account", "password"),
    ("register", "Register a local account", "password confirm"),
    ("logout", "Sign out of your account", ""),
    ("changepassword", "Change your password", "old new"),
    (
        "forceregister",
        "Register an account for a player",
        "player password",
    ),
    ("forcelogin", "Sign a player in", "player"),
    ("forcelogout", "Sign a player out", "player"),
    (
        "forcechangepassword",
        "Reset a player's password",
        "player password",
    ),
];

const RELOAD: &str = "Reload the configuration";
const RELOADED: &str = "PumpkinEssAuth configuration reloaded.";

fn help_lines() -> impl Iterator<Item = (&'static str, String)> {
    COMMANDS
        .iter()
        .map(|&(verb, description, args)| {
            let mut usage = format!("/{verb}");
            for arg in args.split_whitespace() {
                usage.push_str(&format!(" <{arg}>"));
            }
            if verb == "login" {
                usage.push_str(" (alias /l)");
            }
            (verb, format!("{usage} — {description}"))
        })
        .chain([
            ("help", "/pea help — Show this help".into()),
            ("reload", format!("/pea reload — {RELOAD}")),
        ])
}

fn privileged(verb: &str) -> bool {
    verb == "reload" || verb.starts_with("force")
}

pub async fn manage(gate: &Gate, player: &Player, verb: &str, extra: bool) {
    if !matches!(verb, "help" | "reload") || extra {
        tell(player, "Use /pea help.", true);
    } else if verb == "help" {
        tell(player, "PumpkinEssAuth", false);
        for (name, line) in help_lines() {
            if !privileged(name)
                || (!gate.locked(player) && player.has_permission(permission(name)).await)
            {
                tell(player, &line, false);
            }
        }
    } else if gate.locked(player)
        || !player.has_permission(permission("reload")).await
        || gate.locked(player)
    {
        tell(
            player,
            "You must be signed in and have permission to do that.",
            true,
        );
    } else {
        let result = gate.0.lock().unwrap().reload();
        match result {
            Ok(()) => tell(player, RELOADED, false),
            Err(e) => tell(player, &format!("Could not reload config.toml. {e}"), true),
        }
    }
}

pub fn recognized(verb: &str) -> bool {
    verb == "l" || COMMANDS.iter().any(|(name, _, _)| *name == verb)
}

pub fn permission(verb: &str) -> String {
    format!("pumpkinessauth:command.{verb}")
}

pub async fn admin(
    gate: &Gate,
    server: &Server,
    verb: &str,
    input: &str,
) -> Result<String, String> {
    let mut words = input.split_whitespace();
    let name = words.next().ok_or("Specify the exact player name.")?;
    let args = words.collect::<Vec<_>>();
    let target = server
        .get_all_players()
        .into_iter()
        .find(|p| p.get_name() == name);
    let online = target
        .as_ref()
        .map(|p| (p.as_entity().get_id(), uuid::to_string(p.get_id())));
    let message = gate
        .0
        .lock()
        .unwrap()
        .admin(verb, name, online, &args, Instant::now())?;
    if let Some(player) = target {
        if gate.locked(&player) {
            gate.protect(&player).await;
        } else if !gate.restore(server, &player, false).await {
            return Err("Player data could not be restored.".into());
        }
        tell(&player, message, false);
    }
    Ok(format!("{name}: {message}"))
}

// Player commands are consumed before dispatch and logging. Never allow a
// nested command or a command block to invoke an administrator operation.
struct Handler {
    gate: Gate,
    verb: &'static str,
    argument: &'static str,
}

impl CommandHandler for Handler {
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        if sender.is_console() && self.verb == "help" {
            for (_, line) in help_lines() {
                sender.send_system_message(crate::feedback::message(&line, false));
            }
            return Ok(1);
        }
        if sender.is_console() && self.verb == "reload" {
            let result = self.gate.0.lock().unwrap().reload();
            return match result {
                Ok(()) => {
                    sender.send_system_message(TextComponent::text(RELOADED));
                    Ok(1)
                }
                Err(e) => {
                    sender.send_error(TextComponent::text(&format!(
                        "Could not reload config.toml. {e}"
                    )));
                    Ok(0)
                }
            };
        }
        if !sender.is_console() || !self.verb.starts_with("force") {
            sender.send_system_message(TextComponent::text("Use this command directly in game."));
            return Ok(0);
        }
        let input = match args.get_value(self.argument) {
            Arg::Simple(text) | Arg::Msg(text) => text,
            _ => String::new(),
        };
        match admin(&self.gate, &server, self.verb, &input).await {
            Ok(message) => {
                sender.send_system_message(crate::feedback::message(&message, false));
                Ok(1)
            }
            Err(message) => {
                sender.send_error(crate::feedback::message(&message, true));
                Ok(0)
            }
        }
    }
}

pub async fn register(context: &Context, gate: &Gate) -> Result<(), String> {
    let handler = |verb, argument| Handler {
        gate: gate.clone(),
        verb,
        argument,
    };
    let mut root = Command::new(&["pea".into()], "PumpkinEssAuth commands")
        .execute(handler("help", ""))
        .then(CommandNode::literal("help").execute(handler("help", "")))
        .then(CommandNode::literal("reload").execute(handler("reload", "")));
    for (name, description, argument) in COMMANDS.iter().copied().chain([
        ("pea", "Use PumpkinEssAuth commands", ""),
        ("reload", RELOAD, ""),
    ]) {
        let permission = permission(name);
        context.register_permission(&Permission {
            node: permission.clone(),
            description: description.into(),
            default: if privileged(name) {
                PermissionDefault::Op(PermissionLevel::Four)
            } else {
                PermissionDefault::Allow
            },
            children: vec![],
        })?;
        if matches!(name, "pea" | "reload") {
            continue;
        }
        let mut names: Vec<String> = vec![name.into()];
        if name == "login" {
            names.push("l".into());
        }
        let greedy = || {
            CommandNode::argument(argument, &ArgumentType::String(StringType::Greedy))
                .execute(handler(name, argument))
        };
        for alias in &names {
            let node = CommandNode::literal(alias);
            root = root.then(if argument.is_empty() {
                node.execute(handler(name, argument))
            } else {
                node.then(greedy())
            });
        }
        let command = Command::new(&names, description);
        let command = if argument.is_empty() {
            command.execute(handler(name, argument))
        } else {
            command.then(greedy())
        };
        context.register_command(command, permission).await;
    }
    context.register_command(root, permission("pea")).await;
    Ok(())
}
