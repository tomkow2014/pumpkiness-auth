use crate::{
    Gate,
    config::{Vision, WaitingMode},
};
use pumpkin_plugin_api::{
    ItemStack, Player, Server,
    common::{GameMode, NbtTag, NbtTree, Position},
    events::{EventHandler, EventRef, PlayerCommandSendEvent},
    host::status_effect::{StatusEffectInstance, StatusEffectType},
    permission::PermissionLevel,
};
use serde::{Deserialize, Serialize};

const NS: &str = "pumpkinessauth";

#[derive(Serialize, Deserialize)]
struct ReturnPoint {
    position: Position,
    yaw: f32,
    pitch: f32,
    dimension: String,
    // Pre-0.3.1 saves only identified the dimension.
    #[serde(default)]
    world: Option<String>,
}

impl ReturnPoint {
    fn matches(&self, world: &str, dimension: &str) -> bool {
        self.dimension == dimension && self.world.as_deref().is_none_or(|name| name == world)
    }

    async fn restore(&self, server: &Server, player: &Player) -> bool {
        let current = player.get_world();
        let yaw = Some(self.yaw);
        let pitch = Some(self.pitch);
        if self.matches(&current.get_id(), &current.get_dimension()) {
            player.teleport(self.position, yaw, pitch, current).await;
        } else {
            let mut worlds = server
                .get_all_worlds()
                .into_iter()
                .filter(|w| self.matches(&w.get_id(), &w.get_dimension()));
            // A legacy dimension can have more than one candidate.
            let Some(world) = worlds.next() else {
                return false;
            };
            if worlds.next().is_some() {
                return false;
            }
            player
                .teleport_world(world, self.position, yaw, pitch)
                .await;
        }
        // Both host calls return unit, even if another plugin cancelled the move.
        let actual = player.get_world();
        self.matches(&actual.get_id(), &actual.get_dimension())
            && player.get_position() == self.position
    }
}

// Reserve every saved slot before relocating any items received while locked.
// A failed preflight leaves both the inventory and all saved stacks untouched.
fn plan_moves(saved: &[bool; 41], occupied: &[bool; 41]) -> Option<Vec<(u8, u8)>> {
    let mut free = (0..36).filter(|&i| !saved[i] && !occupied[i]);
    (0..41)
        .filter(|&i| saved[i] && occupied[i])
        .map(|i| Some((i as u8, free.next()? as u8)))
        .collect()
}

// Persist the mode with the player, including Essentials flight privileges.
#[derive(Serialize, Deserialize)]
struct OriginalMode {
    mode: u8,
    flying: bool,
    allow_flying: bool,
    invulnerable: bool,
}

impl OriginalMode {
    fn capture(player: &Player) -> Self {
        let abilities = player.get_abilities();
        Self {
            mode: player.get_gamemode() as u8,
            flying: abilities.flying,
            allow_flying: abilities.allow_flying,
            invulnerable: player.as_entity().is_invulnerable(),
        }
    }

    async fn restore(self, player: &Player) -> bool {
        let mode = match self.mode {
            0 => GameMode::Survival,
            1 => GameMode::Creative,
            2 => GameMode::Adventure,
            3 => GameMode::Spectator,
            _ => return false,
        };
        if player.get_gamemode() != mode && !player.set_gamemode(mode).await {
            return false;
        }
        let mut abilities = player.get_abilities();
        abilities.allow_flying = self.allow_flying;
        abilities.flying = self.flying;
        player.set_abilities(abilities);
        player.as_entity().set_invulnerable(self.invulnerable);
        true
    }
}

fn mark(tag: NbtTag) -> NbtTree {
    NbtTree {
        root: 0,
        tags: vec![tag],
    }
}

// On Pumpkin Java, command publication follows the play login packet
// and precedes selection of the first chunk center and teleport destination.
impl EventHandler<PlayerCommandSendEvent> for Gate {
    async fn handle(&self, _: Server, handle: EventRef<'_, PlayerCommandSendEvent>) {
        let Ok(event) = handle.get() else { return };
        let player = &event.player;
        if self.locked(player) && player.as_java().is_some() {
            self.stage(player, Stage::EarlyJoin).await;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    EarlyJoin,
    Locked,
    Disconnect,
}

impl Gate {
    pub async fn stage_disconnect(&self, player: &Player) {
        // Save the waiting mode, location and inventory. Apply temporary effects and
        // damage protection when a connected player actually needs them.
        self.stage(player, Stage::Disconnect).await;
    }

    async fn stage(&self, player: &Player, stage: Stage) {
        // Never edit ops.json. Permission changes can trigger command publication again.
        if stage != Stage::Disconnect && player.get_permission_level() != PermissionLevel::Zero {
            player.set_permission_level(PermissionLevel::Zero).await;
        }
        let config = self.0.lock().unwrap().config.protection;
        let entity = player.as_entity();
        let waiting = match config.game_mode {
            WaitingMode::Adventure => Some(GameMode::Adventure),
            WaitingMode::Survival => Some(GameMode::Survival),
            WaitingMode::Off => None,
        };
        if let Some(mode) = waiting
            && player.get_gamemode() != mode
        {
            if !entity.has_custom_data(NS, "mode") {
                let original = OriginalMode::capture(player);
                let json = serde_json::to_string(&original)
                    .expect("mode contains only flags and an integer");
                entity.set_custom_data(NS, "mode", &mark(NbtTag::StringTag(json)));
            }
            if !player.set_gamemode(mode).await && stage != Stage::Disconnect {
                crate::kick(player, "Unable to enter the login game mode.").await;
                return;
            }
        }
        if stage != Stage::Disconnect && config.invulnerable && !entity.is_invulnerable() {
            entity.set_custom_data(NS, "protected", &mark(NbtTag::Byte(1)));
            entity.set_invulnerable(true);
        }
        let position = player.get_position();
        // Pumpkin constructs a first-time player here and chooses their safe
        // spawn later. Never save this placeholder as a return destination.
        if config.at_spawn {
            let world = player.get_world();
            let placeholder = stage == Stage::EarlyJoin && position == (0., 100., 0.);
            if !placeholder && !entity.has_custom_data(NS, "return") {
                let point = ReturnPoint {
                    position,
                    yaw: player.get_yaw(),
                    pitch: player.get_pitch(),
                    dimension: world.get_dimension(),
                    world: Some(world.get_id()),
                };
                let Ok(json) = serde_json::to_string(&point) else {
                    return;
                };
                entity.set_custom_data(NS, "return", &mark(NbtTag::StringTag(json)));
            }
            let spawn = world.get_spawn_location();
            let x = spawn.pos.x;
            let z = spawn.pos.z;
            if !world.is_chunk_loaded(x >> 4, z >> 4) {
                world.load_chunk(x >> 4, z >> 4, true).await;
            }
            let top = world.get_top_block_y(x, z);
            let y = if top > world.get_min_y() {
                top + 1
            } else {
                spawn.pos.y
            };
            let dest = (spawn.pos.x as f64 + 0.5, y as f64, spawn.pos.z as f64 + 0.5);
            if position != dest {
                player
                    .teleport(dest, Some(spawn.yaw), Some(spawn.pitch), world)
                    .await;
            }
        }
        if config.empty_inventory && !entity.has_custom_data(NS, "stored") {
            let mut items = Vec::new();
            for slot in 0..=40 {
                if let Some(stack) = player.get_inventory_item(slot) {
                    // Validate the round trip before changing any inventory slot.
                    let Some(tree) = stack
                        .to_nbt()
                        .await
                        .ok()
                        .flatten()
                        .filter(|tree| ItemStack::from_nbt(tree).is_some())
                    else {
                        if stage == Stage::Disconnect {
                            eprintln!(
                                "PumpkinEssAuth could not stage slot {slot}. Inventory left intact."
                            );
                        } else {
                            crate::kick(player, "Cannot protect inventory. Please contact staff.")
                                .await;
                        }
                        return;
                    };
                    items.push((slot, tree));
                }
            }
            // Save in the same player NBT as the inventory so an intervening
            // server save or disconnect carries the original items with it.
            for (slot, tree) in &items {
                entity.set_custom_data(NS, &format!("slot{slot}"), tree);
            }
            entity.set_custom_data(NS, "stored", &mark(NbtTag::Byte(1)));
            if !items.is_empty() {
                // clear_main triggers a full screen sync, so empty equipment first.
                let inventory = player.get_inventory();
                inventory.clear_armor().await;
                inventory.set_off_hand(None).await;
                inventory.clear_main().await;
            }
        }
    }

    pub async fn protect(&self, player: &Player) {
        self.stage(player, Stage::Locked).await;
        self.update_bar(player, std::time::Instant::now());
        let vision = self.0.lock().unwrap().config.protection.vision;
        let effect_type = match vision {
            Vision::Blindness => StatusEffectType::Blindness,
            Vision::Darkness => StatusEffectType::Darkness,
            Vision::Off => return,
        };
        if !player.has_effect(effect_type) {
            player.as_entity().set_custom_data(
                NS,
                "vision",
                &mark(NbtTag::Byte(if matches!(vision, Vision::Blindness) {
                    1
                } else {
                    2
                })),
            );
            player
                .add_effect(StatusEffectInstance {
                    effect_type,
                    duration: 20 * 60 * 60,
                    amplifier: 0,
                    ambient: true,
                    show_particles: false,
                    show_icon: false,
                })
                .await;
        }
    }

    pub async fn restore(&self, server: &Server, player: &Player, registered: bool) -> bool {
        let entity = player.as_entity();
        if let Some(tree) = entity.get_custom_data(NS, "mode") {
            let restored = if let Some(NbtTag::StringTag(json)) = tree.tags.get(tree.root as usize)
                && let Ok(original) = serde_json::from_str::<OriginalMode>(json)
            {
                original.restore(player).await
            } else {
                false
            };
            if !restored {
                crate::kick(player, "Unable to restore game mode. Please contact staff.").await;
                return false;
            }
            entity.remove_custom_data(NS, "mode");
            entity.remove_custom_data(NS, "protected");
        }
        if let Some(tree) = entity.get_custom_data(NS, "return") {
            if let Some(NbtTag::StringTag(json)) = tree.tags.get(tree.root as usize)
                && let Ok(point) = serde_json::from_str::<ReturnPoint>(json)
                && point.restore(server, player).await
            {
                entity.remove_custom_data(NS, "return");
            } else {
                crate::kick(player, "Player data could not be restored.").await;
                return false;
            }
        }
        if entity.has_custom_data(NS, "stored") {
            let mut saved = [false; 41];
            let mut items = Vec::new();
            for slot in 0..=40u8 {
                let key = format!("slot{slot}");
                if let Some(tree) = entity.get_custom_data(NS, &key) {
                    let Some(stack) = ItemStack::from_nbt(&tree) else {
                        crate::kick(player, "Cannot restore inventory. Please contact staff.")
                            .await;
                        return false;
                    };
                    saved[slot as usize] = true;
                    items.push((slot, stack));
                }
            }
            let occupied = std::array::from_fn(|i| player.get_inventory_item(i as u8).is_some());
            let Some(moves) = plan_moves(&saved, &occupied) else {
                crate::kick(player, "Inventory conflict. Please contact staff.").await;
                return false;
            };
            for (slot, stack) in items {
                if let Some((_, free)) = moves.iter().find(|(from, _)| *from == slot) {
                    player
                        .set_inventory_item(*free, player.get_inventory_item(slot))
                        .await;
                }
                player.set_inventory_item(slot, Some(stack)).await;
                entity.remove_custom_data(NS, &format!("slot{slot}"));
            }
            entity.remove_custom_data(NS, "stored");
        }
        if let Some(tree) = entity.get_custom_data(NS, "vision") {
            player.remove_effect(if matches!(tree.tags.first(), Some(NbtTag::Byte(1))) {
                StatusEffectType::Blindness
            } else {
                StatusEffectType::Darkness
            });
            entity.remove_custom_data(NS, "vision");
        }
        if entity.has_custom_data(NS, "protected") {
            entity.set_invulnerable(false);
            entity.remove_custom_data(NS, "protected");
        }
        // Re-read the authoritative level so a deop during login takes effect.
        let level = server
            .get_op_manager()
            .get_permission_level(player.get_id());
        if !self.locked(player) && player.get_permission_level() != level {
            player.set_permission_level(level).await;
        }
        self.update_bar(player, std::time::Instant::now());
        let effects = self.0.lock().unwrap().config.login_effects;
        self.0.lock().unwrap().ready(player.as_entity().get_id());
        effects.play(player, registered);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_points_preserve_world_and_read_legacy_saves() {
        let mut point: ReturnPoint = serde_json::from_str(
            r#"{"position":[1,64,2],"yaw":45,"pitch":0,"dimension":"minecraft:the_nether"}"#,
        )
        .unwrap();
        assert!(point.matches("world", "minecraft:the_nether"));
        assert!(!point.matches("world", "minecraft:overworld"));
        point.world = Some("second".into());
        let point: ReturnPoint =
            serde_json::from_str(&serde_json::to_string(&point).unwrap()).unwrap();
        assert!(point.matches("second", "minecraft:the_nether"));
        assert!(!point.matches("world", "minecraft:the_nether"));
    }

    #[test]
    fn conflicts_reserve_main_slots_and_never_use_equipment_as_spillover() {
        let mut saved = [false; 41];
        let mut occupied = [false; 41];
        for i in [0, 1, 39, 40] {
            saved[i] = true;
        }
        for i in [0, 2, 39, 40] {
            occupied[i] = true;
        }
        assert_eq!(
            plan_moves(&saved, &occupied),
            Some(vec![(0, 3), (39, 4), (40, 5)])
        );
        occupied[5..36].fill(true);
        assert_eq!(plan_moves(&saved, &occupied), None);
    }
}
