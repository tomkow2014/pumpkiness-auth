# Configuration

[Installation](README.md) · [Commands and permissions](COMMANDS.md) · [Two-factor authentication](COMMANDS.md#two-factor-authentication) · [CAPTCHA](COMMANDS.md#captcha)

## Settings

The plugin creates `plugins/data/pumpkinessauth/config.toml` on first load.
On first migration, an existing `config.yml` is imported and left untouched.
After successful validation, Auth saves the effective settings in
`config.last-good.toml`. If the main file is missing or invalid on startup,
Auth uses that copy, logs a warning and flags recovery in `/pea stats`.
Fix the original file and run `/pea reload`. Check security settings because
the recovery copy may predate recent edits. If both files are invalid, Auth
refuses connections. Edit the main configuration file and leave the recovery copy intact.
Run `/pea reload` after editing. Invalid or missing files leave the active
configuration unchanged. Reload keeps signed-in players, current deadlines
and pending cooldowns. Changes to waiting protections apply the next time
players enter the login screen. Changing session settings invalidates
outstanding reconnect tickets. Any settings you leave out use the values in the
[default config](config.example.toml).

- All three IP limits default to unlimited (`0`). Use the real client IP when
  forwarding connections. Families and other players behind the same public
  address share the limits.
- When registration is closed, new names are rejected before spawn.
  Players already waiting cannot register. Existing accounts can log in.
- Auth warns once per startup if multiple connected players share a
  loopback IP. Check proxy forwarding. The warning leaves limits and
  reconnect sessions unchanged.
- `registration_window_hours` limits counting to a rolling window. For
  example, with 3 registrations in 24 hours, a slot opens when the oldest
  registration reaches 24 hours. Accounts remain intact. An unknown
  registration time counts conservatively if the IP is recorded.
- `registrations` counts accounts created from each IP. When enabled, new
  accounts store their registration IP in the account database. Accounts
  with neither registration limits nor IP recording enabled, or by offline
  `/pea forceregister`, have no recorded address and do not count. Online forced registration counts.
- `logged_in` counts simultaneous authenticated players, including restored
  sessions and forced logins. Logout and disconnect free a slot immediately.
- `unauthenticated` limits incoming players waiting for registration, login
  or 2FA. Restored sessions skip the queue. Players who log out remain
  connected and count toward the limit for subsequent arrivals.
- Name limits apply to new registrations, including administrator registrations.
  With `block_case_variants` enabled, registering `steve` reserves `Steve` too.
  Disable it to allow distinct spellings with distinct UUIDs. Existing accounts
  keep working when limits change. Older lowercase records reserve every case
  variant until the original UUID signs in and the exact spelling is saved.
- Password rules apply to registration, changes and resets. Choose lengths from 1 to
  100 characters. Whitespace is prohibited. Digits are 0–9. Symbols are
  non-alphanumeric characters such as `!` or `#`. New passwords must differ
  from the player name and the [built-in common passwords](src/common-passwords.txt).
  Set `block_common_passwords = false` under `[password]` to skip only the
  built-in list. The default is `true` even when the setting is omitted.
  Add server-specific entries with `blocked = ["ExampleServer123"]`. All three
  comparisons ignore capitalization. Existing passwords still work.
- Timeouts start on join. Players who miss the deadline are disconnected.
  Failed attempts do not extend it. Successful authentication clears it.
- Cooldowns apply per name after a failed attempt, including mismatched
  registration passwords, and survive reconnects until the timer expires.
- Wrong passwords on `/login` and `/l` count per account (`limit`) and across
  accounts from the same address (`ip_limit`). Set either threshold to `0` to
  disable that counter. Requests rejected before verification do not count.
  Counters reset after five minutes of inactivity or the configured cooldown,
  whichever is longer. Successful login or a password reset clears the account
  counter only. Reconnecting preserves counts. Restarting clears partial counts.
- Reaching either threshold kicks the player and blocks password login for
  the longer of the two login cooldowns. Active penalties survive restarts in
  `auth.redb`, which can contain player names, IP addresses and expiry
  times. Expired entries are pruned. Shared IPs share a penalty. Disable the
  IP threshold when a proxy hides client addresses. Already authenticated
  players, reconnect tickets and admin force-login are unaffected.
- `hashes_per_second` limits new password work across players and administrators
  in a rolling second. Registration, normal login and admin password resets
  reserve one slot each. Password changes and imported password upgrades
  reserve two. Use at least `2` or set `0` to disable the rolling limit.
  Auth separately limits concurrent password jobs to two per plugin instance,
  including jobs still computing after a disconnect. Busy requests can be
  retried and do not count as failed password attempts.
- Set an individual timer to `0` to disable it. Unknown fields and invalid
  values prevent loading. Check the startup log before opening the server.

### Countdown and messages

The countdown uses a neutral white bar with a muted gray title. The title
fades toward red over the last 15 to 10 seconds, then the bar turns red for
the final 10 seconds. Progress updates every five ticks.
Set `timeouts.boss_bar = false` to hide the countdown. A zero timeout also
hides it. The bar clears on successful authentication.

### Localization

Auth ships only [US English](locales/en_US.toml). The first start creates
`plugins/data/pumpkinessauth/locales/en_US.toml`. Edit this file to customize
English, or copy it to another name such as `fr_FR.toml` and set
`locale = "fr_FR"` at the top of `config.toml`. Run `/pea reload` to apply changes.

By default everyone sees the server language. Set `use_client_locale = true`
to try the player's Minecraft locale first. For example, a Canadian French
client tries `fr_CA.toml`, then `fr.toml`, then the server language and
finally built-in English for each missing key. Client files can contain just
the messages you want to override. Console commands and early connection
refusals use the server language. Technical logs stay in English.

For example, edit these entries in the corresponding sections of a locale file.

```toml
[login]
welcome = "Hello, <highlight>{player}<reset>!"

[bossbar]
login = "Sign in within {seconds}s"

[dialogs.registration]
submit = "Create account"
```

Keep the named placeholders in each message. You can reorder them. Keep
command names unchanged and edit `[arguments]` for translated usage hints.
The tags `<primary>`, `<highlight>`, `<success>` and `<error>` use the
configuration palette. Use `<reset>` to reset formatting. Minecraft `&`
codes and `&#RRGGBB` colors also work.

Auth backs up the server locale to `.toml.bak` before adding missing keys.
Invalid TOML or mismatched placeholders in a loaded locale cancel the reload
and keep the active settings. At startup a locale loading error falls back
to built-in English.

On upgrade, Auth backs up `config.toml` to `config.toml.bak` before moving
compatible `[messages]` and `[languages]` overrides into new locale files.
Existing language overrides enable client selection unless explicitly configured.
If locale files already exist or an override cannot be moved safely, the old
tables remain in place and take precedence.

## Login effects

After restoring the player, PumpkinEssAuth displays a fading greeting above
the hotbar, plays a quiet amethyst chime and shows a small burst of end rod
particles. Only the signing-in player receives them. These effects also run
on registration, session restoration and forced login. Disable any of them
individually under `login_effects`. Chat feedback stays visible.

## Reconnect sessions

Enrolled accounts use `two_factor.sessions` independently of the ordinary
session settings. Operators and recovery logins must sign in again by default.
Setup, disabling 2FA, regenerating recovery codes and forced login never
issue reconnect tickets. Set `two_factor.sessions.reconnect_seconds = 0` to
require fresh credentials on every connection.

After registration or password login, a disconnect starts a two-minute
window. Rejoin with the same exact name, UUID and IP address to resume.
Repeated reconnects keep the original deadline. Expiry affects the next
reconnect and does not interrupt play. Operators need to sign in by default. Enable
`sessions.allow_operators` to let them resume under the same rules.

Sessions stay in memory and disappear on restart. Logging out, changing
or resetting a password, or joining with a mismatched address or UUID
invalidates the session. Forced login does not create a reconnect session.

**Shared network warning.** Offline usernames and UUIDs can be reproduced.
Someone sharing your public IP could reconnect under your name during this
window. Use `/logout` before leaving a shared network. Set
`sessions.reconnect_seconds` to `0` on untrusted shared networks or if a
proxy hides the original client IP.

## Before authentication

The plugin temporarily sets the player's permission level to zero while
waiting and reads the current operator level from the server on successful
authentication. It leaves the operator list intact. Explicit permission grants
and third-party checks against the operator list are separate.

Each protection setting works independently. Players wait at the surface
above the current dimension’s spawn, with inventory, armor and offhand
temporarily stored in their player data. Set `vision` to `blindness`,
`darkness` or `off`. Invulnerability is temporary. Login, registration,
session restoration and forced login return the player to their saved
position with their items. Waiting players enter Adventure by default.
Set `game_mode` to `survival` to use Survival or `off` to keep the original
mode. Authentication restores the previous mode. Logout reapplies protection.

### Disconnect and recovery

On a normal disconnect, Pumpkin removes the player from the world and then
fires the leave event before saving. PumpkinEssAuth uses that event to store
the original coordinates, rotation, world, dimension, game mode and inventory in the player's
NBT under `pumpkinessauth`. Pumpkin saves the ordinary position at the surface
above that dimension’s spawn and the inventory empty. This also happens when
a reconnect session is available. Disconnecting again before signing in
preserves the original return point and items. The existing `at_spawn` and
`empty_inventory` switches control both disconnect and login behavior.

If a player changes dimensions while waiting, Auth returns them to the saved
world and dimension. Older records without a world name still work. If the
saved destination is unavailable or the move fails, Auth disconnects the
player and keeps the return point for a retry. Load the original world under
its saved name before the next login.

Items added to occupied saved slots while a player waits move to free main
inventory slots on login. If there is too little room, Auth disconnects the
player before restoring any stacks. Free space in the live inventory before
retrying. Leave the saved stacks in custom data intact.

**Back up player data before upgrading.** Keep the plugin installed for
restoration. Removing it while players are staged leaves their items and
return points in custom data until the plugin is available again. Avoid
plugins that strip custom entity data. To retire the plugin, disable
`at_spawn` and `empty_inventory`, set `game_mode` to `off` and let staged
players sign in and disconnect before removing it.

If a crash skips the leave event, the last save may still contain the
original position and inventory. Java 26.4.1 on Pumpkin 0.3.1 also stages
players when commands are published, before the initial chunk center and
position are chosen. Bedrock sends its initial position before the join
hook, so it depends on a successful previous disconnect save. This also
matters on the first connection after upgrading.

**Java location privacy.** Java's initial Play Login packet can include
the last death location before the password prompt. PumpkinEssAuth alone
cannot remove that field. Players also learn their current dimension.
Waiting at spawn protects the logout position, which is a separate value.
The plugin runs independently and requires no proxy.

## Local database and backups

PumpkinEssAuth stores accounts, encrypted 2FA records and active lockouts
in `plugins/data/pumpkinessauth/auth.redb`. It uses embedded redb transactions.
Account changes update individual records. Passwords retain their random
16-byte salts and scrypt hashes (N = 32768, r = 8, p = 3). Use one server per
data folder. Stop the server before moving the database.

When migrating from JSON, check that `accounts-v1.json` is present. Auth imports it and
both legacy lockout files, creates a migration backup by default, then verifies
the new database before publishing it. The original files remain untouched and
become stale. Downgrading would reuse old credentials. Keep `auth.initialized`
alongside the database. A missing database with this marker, invalid data or
a missing required key blocks connections. If the entire directory disappears,
the server may look like a new installation.

### Backup commands

The `pumpkinessauth:command.backup` permission defaults to OP level 4.

| Command | Effect |
| --- | --- |
| `/pea backup` | Write a verified manual backup and return its ID. |
| `/pea backup list` | Show IDs, UTC creation times and sizes. |
| `/pea backup info <id>` | Check the checksum and 2FA key, then show the account count. |
| `/pea backup restore <id>` | Console only. Repeat with `confirm` within 30 seconds to schedule a restore. |

On startup Auth rechecks the selected backup, saves a safety copy of the
current records and replaces accounts and penalties in one transaction.
Changes after the selected backup are rolled back, including passwords,
deleted accounts and used recovery codes. Keep the server private until
you have checked access. A failed check blocks login. Check the server log
and restore the selected file and matching key before restarting.

Automatic backups start on the first scheduled check and skip unchanged
data at subsequent intervals. Both `interval_hours` and `keep` must be positive.
Retention applies separately to manual and automatic backups. Migration,
safety and pending restore copies are exempt. Disabling automatic backups
leaves the commands and migration setting available.

The `backups/` JSON files contain sensitive account data, including password
hashes and potentially IP addresses. SHA-256 checksums detect accidental
corruption. Restrict directory access and keep private off-server copies.
Back up configuration and the 2FA key separately. Neither is in the exports.

### Offline recovery

If the database cannot open, stop Pumpkin and preserve the entire directory.
Move `auth.redb` aside if present. Place a trusted export in `backups/` with
its original filename and restore the matching 2FA key. Write the backup ID
without `.json` to `restore-from.txt` in the plugin data directory and start
Pumpkin. Auth validates the export and consumes the request before publishing
the rebuilt database. It refuses to overwrite an existing database this way.

## Plugin integration

The [read-only IPC API](AUTH_API.md) supports UUID queries, authenticated
player snapshots and event subscriptions. Only PumpkinEss is allowed by
default. Enable its integration separately in PumpkinEss under
`[integrations.auth]`. Auth works independently.

## Limits

- Connection limits apply at pre-login, after the network handshake. Other plugins can act on join before login.
  Only actions that fire supported cancellable events are covered. Test your
  plugin combination on a private server before use.
- Use a protected connection. Password commands can be visible to clients,
  proxies, packet loggers and other plugins. Never reuse a Microsoft password.
- Each scrypt operation needs about 32 MiB of working memory plus plugin
  overhead. Auth releases its shared state lock during password verification
  and hashing. It checks the connection and account again before applying
  results. Disconnects, conflicting account updates or configuration reloads
  can require a retry. Each command still computes synchronously, and Pumpkin
  may serialize WASM calls. There is no self-service password recovery.
- Tested with Java 26.4.1 on a disposable offline server. Bedrock and proxy
  identity forwarding remain untested.
