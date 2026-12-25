use crate::{Gate, state::audit::Event};
use pumpkin_plugin_api::{
    Context, Player, Server,
    command::{
        Arg, ArgumentType, Command, CommandError, CommandNode, CommandSender, CommandSuggestion,
        CommandSuggestions, ConsumedArgs, StringType, SuggestionRequest,
    },
    commands::{CommandHandler, CommandSuggestionHandler},
    permission::{Permission, PermissionDefault, PermissionLevel},
    uuid,
};
use std::time::Instant;

const VERSION: &str = concat!("PumpkinEssAuth v", env!("CARGO_PKG_VERSION"));
const COMMANDS: &[(&str, &str, &str)] = &[
    ("2fa", "Verify a login code or omit it for status", "code"),
    (
        "reset2fa",
        "Reset an authenticator with confirmation",
        "player",
    ),
    ("require2fa", "Require authenticator enrollment", "player"),
    (
        "unrequire2fa",
        "Remove an individual enrollment requirement",
        "player",
    ),
    (
        "captcha",
        "Show or answer the verification challenge",
        "code",
    ),
    ("login", "Sign in to your account", "password"),
    ("register", "Register a local account", "password confirm"),
    ("unregister", "Delete your own account", "password"),
    ("info", "Inspect an account", "player"),
    ("backup", "Create or inspect authentication backups", ""),
    ("antibot", "Manage automatic protection and attack mode", ""),
    ("history", "Show account history", "player"),
    ("audit", "Show security and administrative events", ""),
    ("stats", "Show authentication statistics", ""),
    ("unlock", "Clear account penalties", "player"),
    ("unlockip", "Clear address penalties", "address"),
    ("forceunregister", "Delete an account", "player"),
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

const FACTOR_COMMANDS: &[(&str, &str)] = &[
    ("enable", "password"),
    ("confirm", "code"),
    ("recover", "code"),
    ("status", ""),
    ("cancel", ""),
    ("disable", "password code"),
    ("regenerate", "password code"),
];

pub fn factor_usage(prefixed: bool, args: &[&str]) -> Option<String> {
    let sub = *args.first()?;
    if let Some(&(_, params)) = FACTOR_COMMANDS.iter().find(|&&(name, _)| name == sub) {
        if prefixed && args.len() == 1 + params.split_whitespace().count() {
            return None;
        }
        let mut usage = format!("Usage: /pea 2fa {sub}");
        for arg in params.split_whitespace() {
            usage.push_str(&format!(" <{arg}>"));
        }
        return Some(usage);
    }
    if prefixed && !sub.bytes().all(|b| b.is_ascii_digit()) {
        return Some("Usage: /pea 2fa status".into());
    }
    (prefixed || args.len() != 1 || sub.len() != 6 || !sub.bytes().all(|b| b.is_ascii_digit()))
        .then(|| "Usage: /2fa <code>".into())
}

const RELOAD: &str = "Reload the configuration";
const RELOADED: &str = "PumpkinEssAuth configuration reloaded.";

fn help_lines() -> impl Iterator<Item = (&'static str, String)> {
    COMMANDS
        .iter()
        .map(|&(verb, description, args)| {
            let mut usage = if privileged(verb) {
                format!("/pea {verb}")
            } else {
                format!("/{verb}")
            };
            for arg in args.split_whitespace() {
                if verb == "captcha" {
                    usage.push_str(" [code]");
                } else {
                    usage.push_str(&format!(" <{arg}>"));
                }
            }
            if matches!(verb, "changepassword" | "unregister") {
                usage.push_str(" [2fa-code]");
            }
            if verb == "audit" {
                usage.push_str(" [player] [page]");
            }
            if verb == "history" {
                usage.push_str(" [page]");
            }
            if verb == "login" {
                usage.push_str(" (alias /l)");
            }
            (verb, format!("{usage} — {description}"))
        })
        .chain([
            (
                "antibot",
                "/pea antibot <enable|disable> — Toggle automatic protection".into(),
            ),
            (
                "antibot",
                "/pea antibot attack start [seconds] — Start attack mode".into(),
            ),
            (
                "antibot",
                "/pea antibot attack stop — End attack mode".into(),
            ),
            (
                "antibot",
                "/pea antibot unblock <ip> — Clear a connection block".into(),
            ),
            ("2fa", "/pea 2fa — Manage your authenticator".into()),
            (
                "dialog",
                "/pea dialog — Open the authentication screen".into(),
            ),
            ("version", "/pea version — Show plugin version".into()),
            ("help", "/pea help — Show this help".into()),
            ("reload", format!("/pea reload — {RELOAD}")),
        ])
}

pub fn privileged(verb: &str) -> bool {
    matches!(
        verb,
        "reset2fa"
            | "require2fa"
            | "unrequire2fa"
            | "reload"
            | "info"
            | "backup"
            | "antibot"
            | "stats"
            | "history"
            | "audit"
            | "unlock"
            | "unlockip"
    ) || verb.starts_with("force")
}

pub async fn manage(gate: &Gate, player: &Player, verb: &str, extra: bool) {
    if verb == "version" {
        gate.tell(
            player,
            if extra {
                "Usage: /pea version"
            } else {
                VERSION
            },
            extra,
        );
    } else if verb == "reload" && extra {
        gate.tell(player, "Usage: /pea reload", true);
    } else if verb != "reload" && (verb != "help" || extra) {
        gate.tell(player, "Usage: /pea help", true);
    } else if verb == "help" {
        gate.tell(player, "PumpkinEssAuth", false);
        for (name, line) in help_lines() {
            if name == "unregister"
                && !gate
                    .0
                    .lock()
                    .unwrap()
                    .config
                    .administration
                    .allow_unregister
            {
                continue;
            }
            if !privileged(name)
                || (!gate.locked(player) && player.has_permission(permission(name)).await)
            {
                gate.tell(player, &line, false);
            }
        }
    } else if gate.locked(player)
        || !player.has_permission(permission("reload")).await
        || gate.locked(player)
    {
        gate.tell(
            player,
            "You must be signed in and have permission to do that.",
            true,
        );
    } else {
        let result = gate.0.lock().unwrap().reload_by(&player.get_name());
        match result {
            Ok(()) => gate.tell(player, RELOADED, false),
            Err(e) => gate.tell(player, &format!("Could not reload config.toml. {e}"), true),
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
    actor: Option<&Player>,
    verb: &str,
    input: &str,
) -> Result<String, String> {
    let now = Instant::now();
    let staff = actor.map(|p| p.get_name()).unwrap_or_default();
    let by = Some(staff.as_str());
    if matches!(verb, "audit" | "history") {
        let lang = actor.map(crate::locale::language).unwrap_or_default();
        return gate
            .0
            .lock()
            .unwrap()
            .history(verb == "audit", input, &lang);
    }
    if verb == "antibot" {
        let mut state = gate.0.lock().unwrap();
        let reply = state.antibot(input, now)?;
        let words = input.split_whitespace().collect::<Vec<_>>();
        let event = match words.as_slice() {
            ["attack", "start", ..] => Event::StartAttack,
            ["attack", "stop"] => Event::StopAttack,
            ["enable"] => Event::EnableShield,
            ["disable"] => Event::DisableShield,
            ["unblock", ip] => {
                state.record(Event::Unblock, None, by, ip.parse().ok());
                return Ok(reply);
            }
            _ => return Ok(reply),
        };
        state.record(event, None, by, None);
        return Ok(reply);
    }
    if verb == "backup" {
        let mut state = gate.0.lock().unwrap();
        let reply = state.backup(actor.is_none(), input, now)?;
        match input.split_whitespace().collect::<Vec<_>>().as_slice() {
            [] => state.record(Event::Backup, None, by, None),
            ["restore", _, "confirm"] => state.record(Event::Restore, None, by, None),
            _ => {}
        }
        return Ok(reply);
    }
    if verb == "stats" {
        if !input.trim().is_empty() {
            return Err("Usage: /pea stats".into());
        }
        return Ok(gate.0.lock().unwrap().stats(now));
    }
    let mut words = input.split_whitespace();
    let usage = || {
        let mut line = format!("Usage: /pea {verb}");
        if let Some((_, _, args)) = COMMANDS.iter().find(|(name, _, _)| *name == verb) {
            for arg in args.split_whitespace() {
                line.push_str(&format!(" <{arg}>"));
            }
        }
        if matches!(verb, "reset2fa" | "forceunregister") {
            line.push_str(" [confirm]");
        }
        line
    };
    let name = words.next().ok_or_else(usage)?;
    let args = words.collect::<Vec<_>>();
    let valid = match verb {
        "forcechangepassword" | "forceregister" => args.len() == 1,
        "reset2fa" | "forceunregister" => matches!(args.as_slice(), [] | ["confirm"]),
        _ => args.is_empty(),
    };
    if !valid {
        return Err(usage());
    }
    if verb == "unlockip" {
        let mut state = gate.0.lock().unwrap();
        let reply = state.unlock(name, true)?;
        state.record(Event::UnlockIp, None, by, name.parse().ok());
        return Ok(reply);
    }
    let target = server
        .get_all_players()
        .into_iter()
        .find(|p| p.get_name() == name);
    let online = target
        .as_ref()
        .map(|p| (p.as_entity().get_id(), uuid::to_string(p.get_id())));
    if actor.is_some() && !matches!(verb, "info" | "forcelogout") {
        gate.check_protected(server, name, target.as_ref()).await?;
    }
    if verb == "unlock" {
        let mut state = gate.0.lock().unwrap();
        let reply = state.unlock(name, false)?;
        state.record(Event::Unlock, Some(name), by, None);
        return Ok(reply);
    }
    if let Some(player) = &target {
        gate.refresh_access(server, player).await;
    }
    if matches!(verb, "reset2fa" | "require2fa" | "unrequire2fa") {
        let ops = server.get_op_manager().list_ops();
        let actor_id = actor.map(|p| p.as_entity().get_id());
        {
            let mut state = gate.0.lock().unwrap();
            if verb == "reset2fa"
                && actor.is_some()
                && !state.config.administration.ignore_native_ops
                && state
                    .config
                    .two_factor
                    .administration
                    .operator_reset_console_only
                && ops.iter().any(|op| {
                    op.name.eq_ignore_ascii_case(name)
                        || state.account_uuid(name) == Some(uuid::to_string(op.uuid).as_str())
                })
            {
                return Err("Only the console can reset an operator's 2FA.".into());
            }
            if !state.manage_factor(actor_id, verb, name, &args, now)? {
                return Ok(format!(
                    "Confirm within 30s with /pea reset2fa {name} confirm."
                ));
            }
            state.record(
                match verb {
                    "reset2fa" => Event::ResetFactor,
                    "require2fa" => Event::RequireFactor,
                    _ => Event::UnrequireFactor,
                },
                Some(name),
                by,
                None,
            );
            if let Some((id, _)) = online {
                state.join(id, name, now);
            }
        }
        if let Some(player) = target {
            gate.protect(&player).await;
            gate.tell(
                &player,
                "2FA policy changed. Sign in again with /login <password>.",
                false,
            );
        }
        return Ok(format!("{name}: 2FA settings updated."));
    }
    if verb == "info" {
        let (mut text, shared) = gate
            .0
            .lock()
            .unwrap()
            .info(name, online.map(|v| v.0), now)?;
        if let Some(player) = actor {
            let history = player.has_permission(permission("history")).await
                && gate.0.lock().unwrap().config.audit.enabled;
            if gate.locked(player) {
                return Ok(String::new());
            }
            gate.tell(player, &text, false);
            crate::feedback::shared_accounts(player, &shared);
            if history {
                let button = crate::feedback::component(
                    &crate::locale::player(player, "[History]"),
                    "highlight",
                )
                .click_run_command(&format!("/pea history {name}"));
                player.send_system_message(button, false);
            }
            return Ok(String::new());
        }
        if !shared.is_empty() {
            text.push_str(&format!(
                "\nRegistration IP shared with: {}",
                shared.join(", ")
            ));
        }
        return Ok(text);
    }
    if verb == "forceunregister" {
        if let Some(player) = actor
            && !player
                .has_permission(permission("forceunregister2fa"))
                .await
            && gate.0.lock().unwrap().enrolled(name)
        {
            return Err("Additional permission required to remove a 2FA account.".into());
        }
        return unregister(
            gate,
            server,
            actor.map(|p| p.as_entity().get_id()),
            name,
            target.as_ref(),
            Removal::Admin(&staff),
            args.first().copied().unwrap_or(""),
        )
        .await;
    }
    let id = online.as_ref().map(|p| p.0);
    let actor_id = actor.map(|p| p.as_entity().get_id());
    let message = {
        let mut state = gate.0.lock().unwrap();
        let action = state.begin_admin(actor_id, verb, name, online, &args, Instant::now())?;
        let (mut state, result) = action.resolve(gate, state);
        let msg = result?;
        let event = match verb {
            "forceregister" => Event::ForceRegister,
            "forcechangepassword" => Event::ResetPassword,
            "forcelogin" if id.is_some_and(|id| !state.signed_in(id)) => {
                if let Some(challenge) = id.and_then(|id| state.factors.pending.get_mut(&id)) {
                    challenge.actor = Some(staff.clone());
                }
                Event::ForceChallenge
            }
            "forcelogin" => Event::ForceLogin,
            _ => Event::ForceLogout,
        };
        state.record(event, Some(name), by, None);
        msg
    };
    if let Some(player) = target {
        if gate.locked(&player) {
            gate.protect(&player).await;
        } else if !gate.restore(server, &player, false).await {
            return Err("Player data could not be restored.".into());
        }
        gate.tell(&player, message, false);
    }
    Ok(format!("{name}: {message}"))
}

pub enum Removal<'a> {
    Admin(&'a str),
    Player { prefixed: bool },
}

pub async fn unregister(
    gate: &Gate,
    server: &Server,
    actor: Option<u32>,
    name: &str,
    target: Option<&Player>,
    removal: Removal<'_>,
    input: &str,
) -> Result<String, String> {
    if matches!(removal, Removal::Player { .. }) {
        gate.check_protected(server, name, target).await?;
    }
    let ops = server.get_op_manager().list_ops();
    let id = target.map(|p| p.as_entity().get_id());
    let live_uuid = target.map(|p| uuid::to_string(p.get_id()));
    {
        let mut state = gate.0.lock().unwrap();
        let bound = state.account_uuid(name);
        if !state.config.administration.ignore_native_ops
            && ops.iter().any(|op| {
                let uuid = uuid::to_string(op.uuid);
                op.name.eq_ignore_ascii_case(name)
                    || bound == Some(uuid.as_str())
                    || live_uuid.as_deref() == Some(uuid.as_str())
            })
        {
            return Err("Remove operator status before deleting this account.".into());
        }
        let step = state.begin_unregister(
            actor,
            name,
            matches!(removal, Removal::Admin(_)),
            input,
            Instant::now(),
        )?;
        let (mut state, removed) = step.resolve(gate, state);
        if !removed? {
            let command = match removal {
                Removal::Admin(_) => format!("/pea forceunregister {name} confirm"),
                Removal::Player { prefixed: true } => "/pea unregister confirm".into(),
                Removal::Player { prefixed: false } => "/unregister confirm".into(),
            };
            return Ok(format!(
                "Anyone could claim {name} and access their player data. Confirm within 30s with {command}."
            ));
        }
        match removal {
            Removal::Admin(staff) => {
                state.record(Event::ForceDelete, Some(name), Some(staff), None)
            }
            Removal::Player { .. } => {
                if let Some(id) = id {
                    state.personal(Event::Deleted, name, id)
                }
            }
        }
        if let Some(id) = id {
            state.disconnect(id);
        }
    }
    if let Some(player) = target {
        crate::kick(player, "Account deleted. Your name is now available.").await;
    }
    Ok(format!("{name}: Account deleted."))
}

// Player commands are consumed before dispatch and logging. Never allow a
// nested command or a command block to invoke an administrator operation.
struct Handler {
    gate: Gate,
    verb: &'static str,
    argument: &'static str,
}

impl CommandSuggestionHandler for Handler {
    async fn suggest(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        let mut result = CommandSuggestions {
            start: request.start,
            length: request.remaining.len() as u32,
            values: Vec::new(),
        };
        // Tab requests arrive before normal command preprocessing.
        if !sender.is_console() {
            let Some(player) = sender.as_player() else {
                return result;
            };
            if self.gate.locked(&player)
                || !player.has_permission(permission("pea")).await
                || !player.has_permission(permission(self.verb)).await
                || self.gate.locked(&player)
            {
                return result;
            }
        }
        if matches!(self.verb, "backup" | "antibot") {
            // Pumpkin applies suggestions to the last word of a greedy argument.
            let (choices, prefix) = if self.verb == "antibot" {
                let (action, prefix) = request
                    .remaining
                    .rsplit_once(' ')
                    .unwrap_or(("", &request.remaining));
                let choices = match action {
                    "" => vec![
                        "attack".into(),
                        "enable".into(),
                        "disable".into(),
                        "unblock".into(),
                    ],
                    "attack" => vec!["start".into(), "stop".into()],
                    "unblock" => self.gate.0.lock().unwrap().blocked_ips(Instant::now()),
                    _ => return result,
                };
                (choices, prefix)
            } else {
                match request.remaining.split_once(' ') {
                    Some((verb @ ("info" | "restore"), prefix))
                        if verb == "info" || sender.is_console() =>
                    {
                        (self.gate.0.lock().unwrap().backup_ids(), prefix)
                    }
                    Some(_) => return result,
                    None => (
                        ["list", "info", "restore"]
                            .into_iter()
                            .filter(|v| *v != "restore" || sender.is_console())
                            .map(String::from)
                            .collect(),
                        request.remaining.as_str(),
                    ),
                }
            };
            result.start += (request.remaining.len() - prefix.len()) as u32;
            result.length = prefix.len() as u32;
            result.values = choices
                .into_iter()
                .filter(|v| v.starts_with(prefix))
                .map(|value| CommandSuggestion {
                    value,
                    tooltip: None,
                })
                .collect();
            return result;
        }
        let online = if matches!(self.verb, "forceregister" | "forcelogin" | "forcelogout") {
            server
                .get_all_players()
                .into_iter()
                .map(|player| (player.as_entity().get_id(), player.get_name()))
                .collect()
        } else {
            Vec::new()
        };
        let names = self.gate.0.lock().unwrap().suggestions(
            self.verb,
            &request.remaining,
            &online,
            Instant::now(),
        );
        result.values = names
            .into_iter()
            .map(|value| CommandSuggestion {
                value,
                tooltip: None,
            })
            .collect();
        result
    }
}

impl CommandHandler for Handler {
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        let notice = |s: &str| crate::feedback::message(s, false);
        if sender.is_console() && self.verb == "version" {
            sender.send_system_message(notice(VERSION));
            return Ok(1);
        }
        if sender.is_console() && self.verb == "import" {
            let input = match args.get_value("source") {
                Arg::Simple(v) | Arg::Msg(v) => v,
                _ => String::new(),
            };
            let result = self
                .gate
                .0
                .lock()
                .unwrap()
                .import_authme(&input, Instant::now());
            return match result {
                Ok(msg) => {
                    sender.send_system_message(notice(&msg));
                    Ok(1)
                }
                Err(msg) => {
                    sender.send_error(crate::feedback::message(&msg, true));
                    Ok(0)
                }
            };
        }
        if sender.is_console() && self.verb == "help" {
            sender.send_system_message(notice(
                "/pea import authme <file.csv> [confirm] — Import password accounts",
            ));
            for (_, line) in help_lines() {
                sender.send_system_message(crate::feedback::message(&line, false));
            }
            return Ok(1);
        }
        if sender.is_console() && self.verb == "reload" {
            let result = self.gate.0.lock().unwrap().reload_by("");
            return match result {
                Ok(()) => {
                    sender.send_system_message(notice(RELOADED));
                    Ok(1)
                }
                Err(e) => {
                    sender.send_error(notice(&format!("Could not reload config.toml. {e}")));
                    Ok(0)
                }
            };
        }
        if !sender.is_console() || !privileged(self.verb) {
            sender.send_system_message(notice("Use this command directly in game."));
            return Ok(0);
        }
        let input = self
            .argument
            .split_whitespace()
            .filter_map(|arg| match args.get_value(arg) {
                Arg::Simple(text) | Arg::Msg(text) => Some(text),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        match admin(&self.gate, &server, None, self.verb, &input).await {
            Ok(message) => {
                for line in message.lines() {
                    sender.send_system_message(crate::feedback::message(line, false));
                }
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
    for (node, description) in crate::security::NODES {
        context.register_permission(&Permission {
            node: node.into(),
            description: description.into(),
            default: PermissionDefault::Deny,
            children: vec![],
        })?;
    }
    let handler = |verb, argument| Handler {
        gate: gate.clone(),
        verb,
        argument,
    };
    let mut root = Command::new(&["pea".into()], "PumpkinEssAuth commands")
        .execute(handler("help", ""))
        .then(CommandNode::literal("version").execute(handler("version", "")))
        .then(
            CommandNode::literal("import").then(
                CommandNode::argument("source", &ArgumentType::String(StringType::Greedy))
                    .execute(handler("import", "source")),
            ),
        )
        .then(CommandNode::literal("dialog").execute(handler("dialog", "")))
        .then(CommandNode::literal("help").execute(handler("help", "")))
        .then(CommandNode::literal("reload").execute(handler("reload", "")));
    for (name, description, argument) in COMMANDS.iter().copied().chain([
        ("pea", "Use PumpkinEssAuth commands", ""),
        (
            "forceunregister2fa",
            "Delete an account protected by 2FA",
            "",
        ),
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
        if matches!(name, "pea" | "reload" | "forceunregister2fa") {
            continue;
        }
        if matches!(name, "backup" | "antibot" | "audit" | "history") {
            let tail = CommandNode::argument("action", &ArgumentType::String(StringType::Greedy))
                .execute(handler(name, "action"));
            root = root.then(
                CommandNode::literal(name)
                    .execute(handler(name, ""))
                    .then(tail.suggest(handler(name, "action"))),
            );
            continue;
        }
        if name == "2fa" {
            let standalone = Command::new(&["2fa".into()], description).execute(handler(name, ""));
            let mut nested = CommandNode::literal(name).execute(handler(name, ""));
            for &(sub, params) in FACTOR_COMMANDS {
                let mut literal = CommandNode::literal(sub);
                if params.is_empty() {
                    nested = nested.then(literal.execute(handler(name, "")));
                    continue;
                }
                let mut child = None;
                for arg in params.split_whitespace().rev() {
                    let part =
                        CommandNode::argument(arg, &ArgumentType::String(StringType::SingleWord));
                    child = Some(if let Some(last) = child {
                        part.then(last)
                    } else {
                        part.execute(handler(name, params))
                    });
                }
                literal = literal.then(child.unwrap());
                nested = nested.then(literal);
            }
            let code = CommandNode::argument("code", &ArgumentType::String(StringType::SingleWord))
                .execute(handler(name, "code"));
            root = root.then(nested);
            context
                .register_command(standalone.then(code), permission)
                .await;
            continue;
        }
        let mut names: Vec<String> = vec![name.into()];
        if name == "login" {
            names.push("l".into());
        }
        let arguments = || {
            let (first, last) = argument
                .split_once(' ')
                .map_or((None, argument), |(a, b)| (Some(a), b));
            let mut tail = CommandNode::argument(last, &ArgumentType::String(StringType::Greedy))
                .execute(handler(name, argument));
            if matches!(last, "player" | "address") {
                tail = tail.suggest(handler(name, argument));
            }
            match first {
                Some(first) => {
                    let head =
                        CommandNode::argument(first, &ArgumentType::String(StringType::SingleWord));
                    if first == "player" {
                        head.suggest(handler(name, argument)).then(tail)
                    } else {
                        head.then(tail)
                    }
                }
                None => tail,
            }
        };
        for alias in &names {
            let mut node = CommandNode::literal(alias);
            if name == "captcha" {
                node = node.execute(handler(name, ""));
            }
            root = root.then(if argument.is_empty() {
                node.execute(handler(name, argument))
            } else {
                node.then(arguments())
            });
        }
        if privileged(name) {
            continue;
        }
        let mut command = Command::new(&names, description);
        if name == "captcha" {
            command = command.execute(handler(name, ""));
        }
        let command = if argument.is_empty() {
            command.execute(handler(name, argument))
        } else {
            command.then(arguments())
        };
        context.register_command(command, permission).await;
    }
    context.register_command(root, permission("pea")).await;
    Ok(())
}

#[test]
fn factor_usage_is_specific_and_management_requires_pea() {
    for &(name, params) in FACTOR_COMMANDS {
        let mut args = vec![name];
        args.extend(params.split_whitespace());
        assert_eq!(factor_usage(true, &args), None);
        let expected = factor_usage(false, &args).unwrap();
        assert!(expected.starts_with(&format!("Usage: /pea 2fa {name}")));
        assert!(!expected.contains(','));
        args.push("extra");
        assert_eq!(
            factor_usage(true, &args).as_deref(),
            Some(expected.as_str())
        );
    }
    assert_eq!(factor_usage(false, &["012345"]), None);
    assert_eq!(factor_usage(false, &[]), None);
    assert_eq!(
        factor_usage(false, &["12345"]).as_deref(),
        Some("Usage: /2fa <code>")
    );
}
