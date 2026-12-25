mod commands;
mod config;
mod dialogs;
mod factor;
mod feedback;
mod limits;
mod locale;

mod protection;
mod security;
mod state;

use pumpkin_plugin_api::{
    Context, Player, Plugin, PluginMetadata, Server,
    events::*,
    host::player::{BedrockKickOptions, JavaKickOptions},
    permissions::FS_WRITE_DATA,
    register_plugin, scheduler,
    text::TextComponent,
    uuid,
};
use state::State;
use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Instant,
};

fn log_warning(message: &str) {
    #[cfg(target_arch = "wasm32")]
    pumpkin_plugin_api::logging::log(pumpkin_plugin_api::logging::LogLevel::Warn, message);
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{message}");
}

fn log_error(message: &str) {
    #[cfg(target_arch = "wasm32")]
    pumpkin_plugin_api::logging::log(pumpkin_plugin_api::logging::LogLevel::Error, message);
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{message}");
}

struct PumpkinEssAuth(std::sync::OnceLock<Gate>);
struct Unavailable;
const OFFLINE: &str = "Authentication unavailable. Please contact staff.";

impl EventHandler<AsyncPlayerPreLoginEvent> for Unavailable {
    async fn handle(&self, _: Server, handle: EventRef<'_, AsyncPlayerPreLoginEvent>) {
        if let Ok(mut event) = handle.get() {
            event.cancelled = true;
            event.kick_message = TextComponent::text(OFFLINE);
            let _ = handle.set(event);
        }
    }
}

impl EventHandler<PlayerJoinEvent> for Unavailable {
    async fn handle(&self, _: Server, handle: EventRef<'_, PlayerJoinEvent>) {
        if let Ok(event) = handle.get() {
            kick(&event.player, OFFLINE).await;
        }
    }
}
macro_rules! restricted {
    ($apply:ident) => {
        $apply!(
            PlayerChatEvent,
            PlayerMoveEvent,
            PlayerInteractEvent,
            PlayerInteractEntityEvent,
            PlayerInteractAtEntityEvent,
            BlockPlaceEvent,
            InventoryClickEvent,
            InventoryDragEvent,
            CraftItemEvent,
            PlayerDropItemEvent,
            PlayerPickupArrowEvent,
            PlayerItemConsumeEvent,
            PlayerSwapHandsEvent,
            PlayerBucketEmptyEvent,
            PlayerBucketFillEvent,
            PlayerEditBookEvent
        );
    };
}

#[derive(Clone)]
struct Gate(Arc<Mutex<State>>);

impl Plugin for PumpkinEssAuth {
    fn new() -> Self {
        Self(Default::default())
    }
    async fn handle_ipc_message(
        &self,
        sender: String,
        message: Vec<u8>,
    ) -> Result<Vec<u8>, String> {
        self.0
            .get()
            .ok_or("unavailable")?
            .0
            .lock()
            .unwrap()
            .api(&sender, &message)
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "pumpkinessauth".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            description: env!("CARGO_PKG_DESCRIPTION").into(),
            authors: vec!["PumpkinEssAuth contributors".into()],
            dependencies: vec![],
            permissions: vec![FS_WRITE_DATA.into()],
        }
    }

    async fn on_load(&self, context: Context) -> Result<(), String> {
        let state = match State::load(context.get_data_folder().into()) {
            Ok(state) => state,
            Err(e) => {
                crate::log_error(&format!(
                    "PumpkinEssAuth is refusing connections. Cannot load data: {e}"
                ));
                context.register_event_handler::<AsyncPlayerPreLoginEvent, _>(
                    Unavailable,
                    EventPriority::Highest,
                    true,
                );
                context.register_event_handler::<PlayerJoinEvent, _>(
                    Unavailable,
                    EventPriority::Highest,
                    true,
                );
                return Ok(());
            }
        };
        let gate = Gate(Arc::new(Mutex::new(state)));
        commands::register(&context, &gate).await?;
        self.0.set(gate.clone()).map_err(|_| "Already loaded")?;
        macro_rules! listen {
            ($($event:ty),*) => {$(context.register_event_handler::<$event, _>(gate.clone(), EventPriority::Highest, true);)*}
        }
        listen!(
            AsyncPlayerPreLoginEvent,
            DialogClickActionEvent,
            InventoryCreativeEvent,
            EntityPickupItemEvent,
            PlayerCommandSendEvent,
            PlayerJoinEvent,
            PlayerCommandPreprocessEvent,
            BlockBreakEvent
        );
        // Give history plugins a chance to observe the actual logout point.
        context.register_event_handler::<PlayerLeaveEvent, _>(
            gate.clone(),
            EventPriority::Lowest,
            true,
        );
        restricted!(listen);
        let timers = gate.clone();
        scheduler::schedule_repeating_task(5, 5, move |server| {
            let gate = timers.clone();
            async move { gate.check_timeouts(server).await }
        });
        scheduler::schedule_repeating_task(20, 20, move |_| {
            let gate = gate.clone();
            async move {
                let mut state = gate.0.lock().unwrap();
                state.has_expired(Instant::now());
                state.backup_tick(Instant::now());
                state.audit_cleanup(false);
            }
        });
        Ok(())
    }
}

register_plugin!(PumpkinEssAuth);

// Pumpkin currently returns a socket address, including an ephemeral port.
fn client_ip(player: &Player) -> Option<IpAddr> {
    parse_ip(&player.get_ip())
}

fn parse_ip(address: &str) -> Option<IpAddr> {
    let ip = address
        .parse::<SocketAddr>()
        .map(|a| a.ip())
        .or_else(|_| address.parse::<IpAddr>())
        .ok()?
        .to_canonical();
    (!ip.is_unspecified() && !ip.is_multicast()).then_some(ip)
}

impl EventHandler<AsyncPlayerPreLoginEvent> for Gate {
    async fn handle(&self, _: Server, handle: EventRef<'_, AsyncPlayerPreLoginEvent>) {
        let Ok(mut event) = handle.get() else {
            return;
        };
        if event.cancelled {
            return;
        }
        let result = self.0.lock().unwrap().pre_login(
            &event.player_name,
            &event.player_uuid,
            parse_ip(&event.ip_address),
            Instant::now(),
        );
        if let Err(message) = result {
            event.cancelled = true;
            event.kick_message = feedback::component(&locale::line("", message), "error");
            let _ = handle.set(event);
        }
    }
}

impl EventHandler<PlayerJoinEvent> for Gate {
    async fn handle(&self, server: Server, handle: EventRef<'_, PlayerJoinEvent>) {
        let Ok(event) = handle.get() else { return };
        let address = client_ip(&event.player);
        self.0
            .lock()
            .unwrap()
            .set_address(event.player.as_entity().get_id(), address);
        self.refresh_access(&server, &event.player).await;
        let id = event.player.as_entity().get_id();
        let name = event.player.get_name();
        let (prompt, rejection) = {
            let mut state = self.0.lock().unwrap();
            let now = Instant::now();
            let prompt = state.connect(
                id,
                &name,
                &uuid::to_string(event.player.get_id()),
                address,
                now,
            );
            (prompt, state.join_rejection(id, &name, now))
        };
        if let Some(message) = rejection {
            kick(&event.player, message).await;
            return;
        }
        if self.locked(&event.player) {
            self.protect(&event.player).await;
        } else if !self.restore(&server, &event.player, false).await {
            return;
        }
        if !self.show_captcha(&event.player).await {
            self.tell(&event.player, prompt, false);
        }
    }
}

impl EventHandler<PlayerLeaveEvent> for Gate {
    async fn handle(&self, _: Server, handle: EventRef<'_, PlayerLeaveEvent>) {
        if let Ok(event) = handle.get() {
            self.0.lock().unwrap().leave(
                event.player.as_entity().get_id(),
                &event.player.get_name(),
                client_ip(&event.player),
                Instant::now(),
            );
            // Pumpkin removes the player from tracking before this callback
            // and snapshots their NBT after it returns. Await staging here.
            self.stage_disconnect(&event.player).await;
        }
    }
}

impl EventHandler<PlayerCommandPreprocessEvent> for Gate {
    async fn handle(&self, server: Server, handle: EventRef<'_, PlayerCommandPreprocessEvent>) {
        let Ok(mut event) = handle.get() else { return };
        let id = event.player.as_entity().get_id();
        let command = event
            .command
            .trim_start()
            .trim_start_matches('/')
            .trim_start();
        let mut words = command.split_whitespace();
        let first = words.next().unwrap_or_default();
        let prefixed = first.eq_ignore_ascii_case("pea");
        let verb = if prefixed {
            words.next().unwrap_or("help")
        } else {
            first
        }
        .to_ascii_lowercase();
        if !prefixed
            && (!commands::recognized(&verb) || commands::privileged(&verb))
            && self.0.lock().unwrap().signed_in(id)
        {
            return;
        }
        let command = if prefixed {
            command[first.len()..].trim_start()
        } else {
            command
        }
        .to_owned();
        let cancelled = event.cancelled;
        event.cancelled = true;
        event.command.clear();
        if handle.set(event).is_err() || cancelled {
            return;
        }
        let Ok(event) = handle.get() else { return };
        let player = &event.player;
        self.process(&server, player, &command, prefixed, false)
            .await;
    }
}

impl Gate {
    async fn show_captcha(&self, player: &Player) -> bool {
        let id = player.as_entity().get_id();
        let picture = self
            .0
            .lock()
            .unwrap()
            .captchas
            .get(&id)
            .map(|c| c.picture());
        let Some(picture) = picture else {
            return false;
        };
        player.send_system_message(TextComponent::text(&picture), false);
        self.tell(player, state::captcha::PROMPT, false);
        if dialogs::supported(player) && player.has_permission(commands::permission("pea")).await {
            self.open_form(player);
        }
        true
    }

    async fn captcha_command(&self, player: &Player, command: &str, prefixed: bool, dialog: bool) {
        use state::captcha::Answer;
        let id = player.as_entity().get_id();
        let usage = if prefixed {
            "Usage: /pea captcha <code>"
        } else {
            "Usage: /captcha <code>"
        };
        let mut args = command.split_whitespace().skip(1);
        let Some(code) = args.next() else {
            if !self.show_captcha(player).await {
                self.tell(player, "No CAPTCHA is pending.", true);
            }
            return;
        };
        if args.next().is_some() {
            self.tell(player, usage, true);
            return;
        }
        let result = self
            .0
            .lock()
            .unwrap()
            .answer_captcha(id, code, Instant::now());
        match result {
            Answer::Message(text) => self.tell(player, text, true),
            Answer::Invalid => {
                if dialog {
                    self.tell(player, "Enter four digits. Reopen with /captcha.", true);
                } else {
                    self.tell(player, usage, true);
                }
            }
            Answer::Disconnect(text) => kick(player, text).await,
            Answer::Retry(left) => {
                self.tell(
                    player,
                    &format!("Incorrect code. Attempts left: {left}."),
                    true,
                );
                self.show_captcha(player).await;
            }
            Answer::Passed => {
                self.render_bar(player, Instant::now(), true);
                self.tell(player, "Verification passed.", false);
                let prompt = self.0.lock().unwrap().prompt(&player.get_name());
                self.tell(player, prompt, false);
                if dialog {
                    self.open_form(player);
                }
            }
        }
    }

    async fn process(
        &self,
        server: &Server,
        player: &Player,
        command: &str,
        prefixed: bool,
        dialog: bool,
    ) {
        let id = player.as_entity().get_id();
        let verb = command
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if prefixed {
            if !player.has_permission(commands::permission("pea")).await {
                self.tell(player, "You don't have permission to use /pea.", true);
                return;
            }
            if verb == "dialog" {
                self.open_form(player);
                return;
            }
            if !commands::recognized(&verb) {
                commands::manage(
                    self,
                    player,
                    &verb,
                    command.split_whitespace().nth(1).is_some(),
                )
                .await;
                return;
            }
        }
        if verb == "captcha" {
            self.captcha_command(player, command, prefixed, dialog)
                .await;
            return;
        }
        if matches!(verb.as_str(), "login" | "l" | "register" | "2fa")
            && self.0.lock().unwrap().captchas.contains_key(&id)
        {
            if command.split_whitespace().nth(1).is_none() {
                self.show_captcha(player).await;
            } else {
                self.tell(player, state::captcha::PROMPT, true);
            }
            return;
        }
        self.refresh_access(server, player).await;
        let bare = command.split_whitespace().nth(1).is_none();
        let enable = prefixed && verb == "2fa" && command.split_whitespace().skip(1).eq(["enable"]);
        if (enable
            || bare
                && matches!(
                    verb.as_str(),
                    "login" | "l" | "register" | "changepassword" | "2fa"
                ))
            && dialogs::supported(player)
            && (prefixed || player.has_permission(commands::permission("pea")).await)
        {
            let open = {
                let state = self.0.lock().unwrap();
                if verb == "changepassword" {
                    state.signed_in(id)
                } else if enable {
                    state.signed_in(id)
                        || state.factor_prompt(id) == Some(state::two_factor::ENROLL)
                } else if verb == "2fa" {
                    state.factor_prompt(id).is_some()
                } else {
                    !state.signed_in(id)
                        && state.factor_prompt(id).is_none()
                        && state.prompt(&player.get_name())
                            == if verb == "register" {
                                state::REGISTER
                            } else {
                                state::LOGIN
                            }
                }
            };
            if open {
                if verb == "changepassword" {
                    self.password_form(player);
                } else {
                    self.open_form(player);
                }
                return;
            }
        }
        if verb == "2fa" {
            let args = command.split_whitespace().skip(1).collect::<Vec<_>>();
            let name = player.get_name();
            if let Some(usage) = commands::factor_usage(prefixed, &args) {
                self.tell(player, &usage, true);
                return;
            }
            let (pending, result) = {
                let mut state = self.0.lock().unwrap();
                let pending = state.factors.pending.get(&id).map(|c| c.registered);
                let (mut state, reply) = match state.begin_factor(id, &name, &args, Instant::now())
                {
                    Ok(step) => step.resolve(self, state),
                    Err(e) => (state, Err(e)),
                };
                if reply.is_ok() && matches!(args.first(), Some(&"enable" | &"cancel")) {
                    state.visuals.forms.remove(&id);
                }
                (pending, reply)
            };
            match result {
                Ok(reply) => {
                    if let Some(registered) = pending
                        && !self.locked(player)
                        && !self.restore(server, player, registered).await
                    {
                        return;
                    }
                    if matches!(args.first(), Some(&"enable" | &"cancel" | &"confirm")) {
                        self.end_map(player);
                    }
                    if let state::two_factor::Reply::Codes(_, replaced) = &reply {
                        self.tell(
                            player,
                            if *replaced {
                                "Recovery codes regenerated. Previous codes are invalid."
                            } else {
                                "2FA enabled."
                            },
                            false,
                        );
                    }
                    if !dialog || !self.visual_reply(player, &reply) {
                        self.factor_reply(player, reply);
                    }
                }
                Err(error) => self.tell(player, &error, true),
            }
            return;
        }
        if verb == "unregister" {
            if self.locked(player)
                || !player
                    .has_permission(commands::permission("unregister"))
                    .await
            {
                self.tell(
                    player,
                    "You must be signed in and have permission to do that.",
                    true,
                );
                return;
            }
            let input = command
                .split_once(char::is_whitespace)
                .map_or("", |(_, args)| args.trim());
            if input.is_empty() {
                let usage = if prefixed {
                    "Usage: /pea unregister <password>"
                } else {
                    "Usage: /unregister <password>"
                };
                self.tell(player, usage, true);
                return;
            };
            match commands::unregister(
                self,
                server,
                Some(id),
                &player.get_name(),
                Some(player),
                commands::Removal::Player { prefixed },
                input,
            )
            .await
            {
                Ok(message) if !self.locked(player) => self.tell(player, &message, false),
                Err(message) => self.tell(player, &message, true),
                _ => {}
            }
            return;
        }
        if prefixed && commands::recognized(&verb) && commands::privileged(&verb) {
            if self.locked(player)
                || !player.has_permission(commands::permission(&verb)).await
                || self.locked(player)
            {
                self.tell(
                    player,
                    "You must be signed in and have permission to do that.",
                    true,
                );
                return;
            }
            let input = command
                .split_once(char::is_whitespace)
                .map_or("", |(_, rest)| rest);
            match commands::admin(self, server, Some(player), &verb, input).await {
                Ok(message) => self.tell(player, &message, false),
                Err(message) => self.tell(player, &message, true),
            }
            return;
        }
        let name = player.get_name();
        let uuid = uuid::to_string(player.get_id());
        let (result, penalty) = {
            let mut state = self.0.lock().unwrap();
            let (mut state, result) = match state.begin(id, &name, uuid, command, Instant::now()) {
                Ok(action) => action.resolve(self, state),
                Err(e) => (state, Err(e)),
            };
            (result, state.kicks.remove(&id))
        };
        if let Some(seconds) = penalty {
            kick(
                player,
                &format!("Too many failed logins. Try again in {seconds}s."),
            )
            .await;
            return;
        }
        match result {
            Ok(message) => {
                if self.locked(player) && verb != "logout" {
                    self.update_bar(player, Instant::now());
                    self.tell(player, message, false);
                    if dialog {
                        self.open_form(player);
                    }
                    return;
                }
                if verb == "logout" {
                    self.protect(player).await;
                } else if verb != "changepassword"
                    && !self.restore(server, player, verb == "register").await
                {
                    return;
                }
                self.tell(player, message, false)
            }
            Err(message) => {
                if prefixed && let Some(syntax) = message.strip_prefix("Usage: /") {
                    self.tell(player, &format!("Usage: /pea {syntax}"), true);
                } else {
                    self.tell(player, &message, true);
                }
            }
        }
    }
}

impl Gate {
    async fn check_timeouts(&self, server: Server) {
        let now = Instant::now();
        let notices = self.0.lock().unwrap().notices();
        if !notices.is_empty() {
            #[cfg(target_arch = "wasm32")]
            for message in &notices {
                pumpkin_plugin_api::logging::log(
                    pumpkin_plugin_api::logging::LogLevel::Info,
                    message,
                );
            }
            for player in server.get_all_players() {
                if !self.locked(&player)
                    && player.has_permission(commands::permission("antibot")).await
                    && !self.locked(&player)
                {
                    for message in &notices {
                        self.tell(&player, message, false);
                    }
                }
            }
        }
        {
            let state = self.0.lock().unwrap();
            if state.visuals.maps.is_empty() && state.bars.is_empty() && !state.has_deadlines() {
                return;
            }
        }
        for player in server.get_all_players() {
            let id = player.as_entity().get_id();
            if !self.0.lock().unwrap().needs_timer(id) {
                continue;
            }
            self.refresh_map(&player, id, now);
            self.render_entity_bar(&player, id, now, false);
            let timeout = {
                let state = self.0.lock().unwrap();
                if !state.expired(id, now) {
                    continue;
                }
                if state.captchas.contains_key(&id) {
                    state::captcha::TIMEOUT
                } else {
                    "Authentication timed out. Please reconnect."
                }
            };
            kick(&player, timeout).await;
        }
    }

    fn locked(&self, player: &Player) -> bool {
        !self
            .0
            .lock()
            .unwrap()
            .signed_in(player.as_entity().get_id())
    }
}

macro_rules! restrict {
    ($($event:ty),*) => {$(
        impl EventHandler<$event> for Gate {
            async fn handle(&self, _: Server, handle: EventRef<'_, $event>) {
                let Ok(mut event) = handle.get() else { return };
                if !event.cancelled && self.locked(&event.player) {
                    event.cancelled = true;
                    let _ = handle.set(event);
                }
            }
        }
    )*}
}

restricted!(restrict);

impl EventHandler<InventoryCreativeEvent> for Gate {
    async fn handle(&self, _: Server, handle: EventRef<'_, InventoryCreativeEvent>) {
        let Ok(mut event) = handle.get() else { return };
        let id = event.player.as_entity().get_id();
        let blocked = {
            let state = self.0.lock().unwrap();
            !state.signed_in(id)
                || (state.visuals.maps.contains_key(&id)
                    && matches!(
                        event.item_id.as_str(),
                        "filled_map" | "minecraft:filled_map"
                    ))
        };
        if blocked && !event.cancelled {
            event.cancelled = true;
            let _ = handle.set(event);
        }
    }
}

impl EventHandler<BlockBreakEvent> for Gate {
    async fn handle(&self, _: Server, handle: EventRef<'_, BlockBreakEvent>) {
        let Ok(mut event) = handle.get() else { return };
        if event.player.as_ref().is_some_and(|p| self.locked(p)) {
            event.cancelled = true;
            let _ = handle.set(event);
        }
    }
}

async fn kick(player: &Player, message: &str) {
    if let Some(java) = player.as_java() {
        java.kick(JavaKickOptions::new(feedback::component(
            &locale::player(player, message),
            "error",
        )))
        .await;
    } else if let Some(bedrock) = player.as_bedrock() {
        bedrock
            .kick(BedrockKickOptions {
                message: locale::player(player, message),
                ..Default::default()
            })
            .await;
    }
}

impl EventHandler<EntityPickupItemEvent> for Gate {
    async fn handle(&self, server: Server, handle: EventRef<'_, EntityPickupItemEvent>) {
        let Ok(mut event) = handle.get() else { return };
        if !event.cancelled
            && server
                .get_all_players()
                .iter()
                .any(|p| p.as_entity().get_id() == event.entity_id as u32 && self.locked(p))
        {
            event.cancelled = true;
            let _ = handle.set(event);
        }
    }
}
