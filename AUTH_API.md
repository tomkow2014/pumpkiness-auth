# PumpkinEssAuth API v1

Use Pumpkin IPC to read authentication state without opening the database.
PumpkinEssAuth 0.14 or later must be loaded. No dependency on PumpkinEss is required.

## Access

In `plugins/data/pumpkinessauth/config.toml`, add your plugin's exact,
case-sensitive metadata name to the allowlist and run `/pea reload`.

```toml
[api]
enabled = true
allowed_plugins = ["pumpkiness", "example"]
```

Only `pumpkiness` is allowed by default. Pumpkin supplies the sender name.
Grant access only to trusted plugins. All allowed plugins can see online UUIDs,
registration status, factor enrollment and authentication events for other players.
No operation exposes passwords, IP addresses, factor secrets or recovery codes.

## Calls from Rust

Send a UTF-8 JSON object of at most 2,048 bytes to `pumpkinessauth`.
Responses use `{"version":1,"result":...}`. This example uses
`pumpkin-plugin-api` and `serde_json`.

```rust
use serde_json::{Value, json};

async fn auth(query: Value) -> Result<Value, String> {
    let bytes = pumpkin_plugin_api::host::ipc::send_ipc_message(
        "pumpkinessauth".into(), query.to_string().into_bytes()
    ).await.map_err(|_| "ipc_unavailable".to_owned())??;
    let reply: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if reply["version"] != 1 { return Err("unsupported_version".into()); }
    reply.get("result").cloned().ok_or_else(|| "invalid_reply".into())
}

async fn ready(player: &pumpkin_plugin_api::Player) -> Result<bool, String> {
    let uuid = pumpkin_plugin_api::uuid::to_string(player.get_id());
    let state = auth(json!({"version":1,"op":"status","uuid":uuid})).await?;
    Ok(state["authenticated"] == true && state["entity"] == player.as_entity().get_id())
}
```

Match both identifiers before acting on an asynchronous result. A reconnect can
reuse a UUID. For privileged actions, treat an error as unavailable and check
again before acting. Release plugin locks before calling IPC.

| Operation | Additional request fields | Result |
| --- | --- | --- |
| `capabilities` | None | `operations` array and `history` capacity |
| `status` | `uuid` as a hyphenated string | Current connection and UUID-bound account details |
| `online` | None | `authenticated` object mapping lowercase UUIDs to current entity IDs |
| `subscribe` | None | `epoch` string and current numeric `cursor` |
| `events` | `epoch`, `after` | `epoch`, updated `cursor` and ordered `events` array |

Example status result for an authenticated player

```json
{"uuid":"12345678-1234-1234-1234-0123456789ab","entity":42,"state":"authenticated","authenticated":true,"registered":true,"has_2fa":true,"method":"password"}
```

`state` is `offline`, `registration`, `login`, `verifying`, `enrollment`,
`two_factor`, `restoring` or `authenticated`. Only the last is ready for play.
`method` is `registration`, `password`, `session` or `forced` after successful
restoration, otherwise null. The method describes the initial sign-in path,
including when a second factor followed. Offline players have a null entity.
`has_2fa` reports stored enrollment even with enforcement disabled.
A name-only account has no UUID to query until bound.

## Event subscriptions

Each consumer tracks its own cursor. Subscribe before taking an initial
`online` snapshot. Poll from a scheduled task and advance only after processing
the whole batch. Deduplicate by epoch and sequence when retrying.

```rust
let mut cursor = auth(json!({"version":1,"op":"subscribe"})).await?;
// On each scheduled poll, use the previous reply's epoch and cursor.
let batch = auth(json!({
    "version":1, "op":"events",
    "epoch":cursor["epoch"], "after":cursor["cursor"]
})).await?;
for event in batch["events"].as_array().ok_or("invalid_reply")? {
    // Process event["event"], event["uuid"] and event["sequence"].
}
cursor = batch;
```

Events are `registered`, `authenticated`, `logged_out`, `authentication_failed`,
`password_changed` and `unregistered`. Each contains a sequence number,
event name and nullable UUID, entity and method. Account events may lack a
connection or UUID. Registration can precede mandatory enrollment. A logout
includes leaving a signed-in session. Failed password logins and rejected
factor codes produce failure events.

The feed retains the latest 256 events in memory. On `resync_required`
(restart, API settings change, stale cursor or overflow), subscribe again
and rebuild current state. This feed is unsuitable for permanent auditing.
Other errors include `denied`, `invalid_request`, `invalid_uuid`, `missing_uuid`,
`missing_cursor`, `unknown_operation`, `unsupported_version` and `unavailable`.
