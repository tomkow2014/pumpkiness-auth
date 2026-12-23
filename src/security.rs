use crate::{Gate, state::two_factor::Access};
use pumpkin_plugin_api::{Player, Server, host::ipc, uuid};

const REQUIRE: &str = "pumpkinessauth:security.require2fa";
const DISABLE_SESSIONS: &str = "pumpkinessauth:security.disablesessions";
const PROTECTED: &str = "pumpkinessauth:security.protected";

pub const NODES: [(&str, &str); 3] = [
    (
        REQUIRE,
        "Require authenticator enrollment when 2FA is enabled",
    ),
    (DISABLE_SESSIONS, "Require fresh login on every connection"),
    (
        PROTECTED,
        "Restrict sensitive account administration and deletion to console",
    ),
];

impl Gate {
    fn ignore_security_permissions(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .config
            .administration
            .ignore_security_permissions
    }

    // Always evaluate grants before consuming a reconnect ticket. Permission
    // callbacks may re-enter the host, so never hold State across these calls.
    pub async fn refresh_access(&self, server: &Server, player: &Player) {
        let id = player.as_entity().get_id();
        let check = !self.ignore_security_permissions();
        let access = Access {
            op: server.get_op_manager().is_op(player.get_id()),
            require_2fa: check && player.has_permission(REQUIRE.into()).await,
            disable_sessions: check && player.has_permission(DISABLE_SESSIONS.into()).await,
        };
        self.0.lock().unwrap().factors.access.insert(id, access);
    }

    pub async fn check_protected(
        &self,
        server: &Server,
        name: &str,
        target: Option<&Player>,
    ) -> Result<(), String> {
        if self.ignore_security_permissions() {
            return Ok(());
        }
        const DENIED: &str = "Only the console can make this change to a protected account.";
        if let Some(player) = target
            && player.has_permission(PROTECTED.into()).await
        {
            return Err(DENIED.into());
        }
        // A player with the same name may have a different UUID. Check the
        // bound identity too, using the permission plugin's live group rules.
        let bound = self.0.lock().unwrap().account_uuid(name).map(str::to_owned);
        let Some(id) = bound else { return Ok(()) };
        if target.is_some_and(|p| uuid::to_string(p.get_id()) == id) {
            return Ok(());
        }
        if !server
            .get_all_permissions()
            .iter()
            .any(|p| p.node == "pumpkinessperms:command.perms")
        {
            return Ok(());
        }
        let query = format!("protected:{id}");
        match ipc::send_ipc_message("pumpkinessperms".into(), query.into_bytes()).await {
            Ok(Ok(answer)) if answer == [0] => Ok(()),
            Ok(Ok(answer)) if answer == [1] => Err(DENIED.into()),
            _ => Err("Cannot check offline account protection. Use the console.".into()),
        }
    }
}
