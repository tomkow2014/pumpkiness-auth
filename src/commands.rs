use crate::{Gate, tell};
use pumpkin_plugin_api::{
    Context, Server,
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
        } else if !gate.restore(&player, false).await {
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
    for &(name, description, argument) in COMMANDS {
        let permission = permission(name);
        context.register_permission(&Permission {
            node: permission.clone(),
            description: description.into(),
            default: if name.starts_with("force") {
                PermissionDefault::Op(PermissionLevel::Four)
            } else {
                PermissionDefault::Allow
            },
            children: vec![],
        })?;
        let mut names = vec![name.into()];
        if name == "login" {
            names.push("l".into());
        }
        let handler = Handler {
            gate: gate.clone(),
            verb: name,
            argument,
        };
        let command = Command::new(&names, description);
        // Greedy accepts punctuation without a password suggestion provider.
        let command = if argument.is_empty() {
            command.execute(handler)
        } else {
            command.then(
                CommandNode::argument(argument, &ArgumentType::String(StringType::Greedy))
                    .execute(handler),
            )
        };
        context.register_command(command, permission).await;
    }
    Ok(())
}
