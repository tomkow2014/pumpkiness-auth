# PumpkinEssAuth

Local password registration and login for Pumpkin `0.3.0+26.4-26.70`.
Runs independently of PumpkinEss and needs no external account service.

## Plugin integration

The [read-only IPC API](AUTH_API.md) supports UUID queries, authenticated
player snapshots and event subscriptions. Only PumpkinEss is allowed by
default. Enable its integration separately in PumpkinEss under
`[integrations.auth]`. Auth works independently.

## Play

| Command | What happens |
| --- | --- |
| `/pea` or `/pea help` | List commands, including permitted admin commands once signed in. |
| `/pea version` | Show the loaded PumpkinEssAuth version, even before login. |
| `/captcha [code]` | Show the current challenge again or submit its four digits. |
| `/register <password> <confirm>` | Repeat the same new password twice to claim your name and sign in. |
| `/login <password>` or `/l <password>` | Sign in when prompted or after logging out. |
| `/logout` | Stay connected and return to the login prompt with a fresh deadline. |
| `/changepassword <old> <new>` | Verify your current password and save a new one while signed in. |
| `/unregister <password>` | If enabled, request account deletion. Confirm with `/unregister confirm` within 30 seconds. |

The commands above also accept the `/pea` prefix, including `/pea login <password>`
and `/pea l <password>`. The prefix uses `pumpkinessauth:command.pea`,
allowed by default.

By default, use a unique password with at least 10 characters, up to 100 characters,
without whitespace. Wait five seconds after a failed password check.
Use the same name and capitalization each time. By default, names are reserved
case-insensitively and the server-provided UUID must match.

Use Tab to complete the command name. Registration shows separate
`<password>` and `<confirm>` arguments. When using `/pea unregister`,
confirm with `/pea unregister confirm`. The plugin does not suggest password values. It consumes credentials before normal command dispatch.
Until login, it cancels other commands and listens for movement, chat,
block changes, interactions, item drops and inventory events to cancel them.

## Java authentication dialogs

On Java 26.4, run `/register`, `/login` (or `/l`), `/changepassword` or
`/pea 2fa enable` without arguments to open the corresponding form. When
login requires a second factor, `/2fa` opens the verification or enrollment
screen. After sign-in it shows your status. Use `/pea dialog` to reopen the
current login or setup step. Dialogs use the same permission as `/pea`.
Commands with arguments remain available on every client.

The password change form asks for your current password, the new password
twice and, when required, a fresh authenticator code.

**Passwords are visible while typing.** Avoid using the form while sharing
your screen. Dialog submissions use private custom actions and never need
a chat command containing the password. Other trusted server plugins can
observe packets and events. Keep packet logging off for sensitive data.

To enroll after signing in, use `/2fa` and click **[Set up authenticator]**.
Confirm your password, then choose **Show QR map** with an empty offhand.
The server generates the QR code locally and sends the preview only to you.
The bossbar counts down the 30-second preview. When it ends, the verification
screen reopens if setup is still active. Use `/pea dialog` to finish scanning
early. Creative inventory updates that would place a filled map are blocked
during the preview. You can also copy the setup key or link.

After verification, chat confirms that 2FA is enabled. Use **Copy all codes** before closing the
recovery screen. The codes appear once, outside chat. Command-based setup
continues to offer the chat copy buttons. Protect your clipboard and avoid
sharing screenshots of the map or codes.

## Two-factor authentication

**Off by default.** Set both `enabled` and `allow_enrollment` to `true` in
`[two_factor]` to let players enroll. Run `/pea reload` after changes.

- With `enabled = true` and `allow_enrollment = false`, enrolled players still
  need their second factor, but new players cannot enroll.
- With `enabled = false`, passwords alone suffice for login and sensitive
  commands. Enrollment and all requirements are disabled. Stored factors,
  recovery codes and policies remain intact. Keep the master key available.
- Disabling 2FA returns pending challenges to password login. Changing 2FA
  settings invalidates reconnect tickets. Re-enabling takes effect at the
  next login and leaves signed-in players connected.

When upgrading from 0.12.1, rename `paused` to `enabled` and invert
its value (for example, `paused = false` becomes `enabled = true`). Old
`paused` configs still load. From 0.12.0, move the old enrollment switch to
`allow_enrollment` and set `enabled = true` to keep enforcing existing factors.

### Player commands

Use `/2fa` for status or login codes and `/pea 2fa` for management and recovery.
Keep the setup key, setup link and recovery
codes private. Anyone with the setup secret can generate the same codes.
Use an encrypted connection and avoid recording chat or command history.

1. Sign in, then run `/pea 2fa enable <password>`. Copy the setup key into an
   authenticator app, or import the setup link in an app that accepts
   `otpauth://` URIs. The plugin generates both locally.
2. Enter `/pea 2fa confirm <code>` with the six digits from your app. A setup
   expires after five minutes by default. Use `/pea 2fa cancel` to discard it.
3. Save the eight recovery codes somewhere safe outside Minecraft. Click each
   code to copy it, or use **Copy all codes**. They are displayed only once.
4. At the next password login, use `/2fa <code>`. If you just used the same
   code for setup, wait for a fresh one. The countdown, inventory protection,
   permission restrictions and command gate remain active until verification.

| Command | Effect |
| --- | --- |
| `/2fa` or `/pea 2fa status` | Show the next step or the current status and remaining recovery count. |
| `/pea 2fa recover <recovery-code>` | Use a single recovery code after the password. This leaves 2FA enabled. |
| `/pea 2fa regenerate <password> <code>` | Replace all recovery codes using a fresh authenticator code. |
| `/pea 2fa disable <password> <code>` | Remove optional 2FA using a fresh authenticator code. |
| `/changepassword <old> <new> <code>` | Change an enrolled account's password. |
| `/unregister <password> <code>` | Request self-deletion when permitted. The existing confirmation still applies. |

Use a fresh authenticator code for each sensitive operation. Recovery codes
work only at login. If you lose your device, contact staff for a reset.

### Policy and recovery

The following commands are console or level-4 by default, with individual
`pumpkinessauth:command.<verb>` permissions.

| Command | Effect |
| --- | --- |
| `/pea require2fa <player>` | Require enrollment at login. New enrollment must be enabled. |
| `/pea unrequire2fa <player>` | Remove only the individual requirement. Existing factors and global policies remain. |
| `/pea reset2fa <player>` | Request a reset. Repeat with `confirm` within 30 seconds to erase the factor and all recovery codes. |

Verify account ownership before resetting. Operator resets are console-only
by default. A reset preserves the password and enrollment requirement, so
keep enrollment available for players who need to enroll again. A policy
change or reset signs the target out. Global policies apply at the next
login. Remove requirements before closing enrollment to avoid locking out
unenrolled players. Required accounts remain restricted during enrollment.

`/pea forcelogin` skips only the password. Password resets preserve 2FA.
`/pea unlock` clears both account penalties. Deleting an enrolled account
requires `pumpkinessauth:command.forceunregister2fa` in addition to the usual
permission. `/pea info` and `/pea stats` include 2FA status and activity.
No admin command reveals setup secrets or recovery codes.

### Storage and backups

The plugin uses six-digit TOTP (HMAC-SHA1, 30-second steps, one adjacent
step either way). Keep the server clock synchronized. The last accepted
step and recovery code consumption are saved before unlocking the player.
Three failed attempts block 2FA verification for 60 seconds by default.
Account lockouts persist in `auth.redb`.

Each account has a random 20-byte secret encrypted using XChaCha20-Poly1305.
Only SHA-256 hashes of the random 120-bit recovery codes are stored.
Keep the matching **master.key** separate from account exports. The
32-byte key is generated on first setup. Keep a separate private backup.
Anyone with the database and key can recover the authenticator secrets.
Before the first enrollment you may instead provide a stable 32-byte key
as unpadded uppercase Base32 in the plugin's `PUMPKINESSAUTH_MASTER_KEY`
environment variable. This takes precedence over the file. Never switch keys
once accounts are enrolled. If decryption fails at startup the plugin
refuses connections until the correct data and key are restored. Do not
downgrade to a pre-2FA build with enrolled accounts.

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

## Security permissions

Grant these nodes to the player or group being protected. All three default
to denied. Admin command permissions control who can run a command.

| Permission | Effect |
| --- | --- |
| `pumpkinessauth:security.require2fa` | Require enrollment at login when 2FA is enabled. Keep enrollment open for players who still need to set up a factor. |
| `pumpkinessauth:security.disablesessions` | Require a fresh login on every connection, including for enrolled players. |
| `pumpkinessauth:security.protected` | Reserve forced registration, forced login, admin password resets, account unlock, deletion and administrative 2FA changes for console. Blocks self-unregistration. Info and forced logout remain available to authorized staff. |

For example, use `/pep group staff grant pumpkinessauth:security.require2fa`.
Wildcard grants can also activate these restrictions. Removing an individual
requirement with `/pea unrequire2fa` leaves group and permission rules intact.
For offline protection, install the matching PumpkinEssPerms build. It checks
current rules for the UUID bound to the account. Online checks use Pumpkin.

If a wildcard such as `*` gives staff unwanted restrictions, set
`administration.ignore_security_permissions = true` to ignore all three nodes
for everyone, including explicit and group grants. Command permissions still
apply. For a single group, deny `pumpkinessauth:security.*` in that group
instead of disabling these checks server-wide.

By default, native OP protections apply alongside these grants. Set
`administration.ignore_native_ops = true` to ignore OP status for enrollment,
both reconnect policies, console-only OP factor resets and the OP deletion
block. This leaves command permissions, temporary suspension of OP powers
before login, global settings and individual account requirements intact.
Grant the desired security nodes before ignoring OP status.

## Administration

All administrator commands require the `/pea` prefix in game and `pea` in
the console. Update any scripts that used the old top-level force commands.
Use the server console or a signed-in player with the corresponding permission.
Each command defaults to operator level 4. Use the exact player name.
Console history and external logging tools may retain typed passwords.

| Command | Permission | Effect |
| --- | --- | --- |
| `/pea info <player>` | `pumpkinessauth:command.info` | Show account metadata, state, penalties, reconnect time and names sharing a recorded registration IP. |
| `/pea history <player> [page]` | `pumpkinessauth:command.history` | View an account’s authentication and security events. |
| `/pea audit [page]` | `pumpkinessauth:command.audit` | View administrative actions and security events across the server. |
| `/pea audit <player> [page]` | `pumpkinessauth:command.audit` | Filter the audit by actor or affected account. |
| `/pea stats` | `pumpkinessauth:command.stats` | Show current accounts, players, reconnect tickets, lockouts and activity since startup. |
| `/pea unlock <player>` | `pumpkinessauth:command.unlock` | Clear account failures, lockout and retry timer. The player still needs a password. |
| `/pea unlockip <address>` | `pumpkinessauth:command.unlockip` | Clear only the IPv4 or IPv6 address's failures and lockout. |
| `/pea forceunregister <player>` | `pumpkinessauth:command.forceunregister` | Request account deletion. Repeat with `confirm` appended within 30 seconds. |
| `/pea reload` | `pumpkinessauth:command.reload` | Reload configuration and locales without disconnecting players. |
| `/pea forceregister <player> <password>` | `pumpkinessauth:command.forceregister` | Create an account without signing it in. Existing accounts are protected. |
| `/pea forcelogin <player>` | `pumpkinessauth:command.forcelogin` | Sign an online player into a registered account without a password. |
| `/pea forcelogout <player>` | `pumpkinessauth:command.forcelogout` | Return the player to the login prompt or revoke an offline reconnect session. |
| `/pea forcechangepassword <player> <new>` | `pumpkinessauth:command.forcechangepassword` | Reset the password and sign the player out if online. |

Registration and resets also work offline. An account created offline binds
to the UUID on its first successful login, including a forced login. Verify
the player's identity before using `/pea forcelogin`.

Tab suggests targets according to the command and your permission. Registration
and login commands suggest eligible online players. Forced logout also includes
offline players with reconnect tickets. Account commands include offline names.
`/pea unlockip` suggests addresses with active penalties or failed attempts
only when `administration.show_ips` is enabled. Passwords have no suggestions.

### Connection protection and attack mode

The console and signed-in staff with `pumpkinessauth:command.antibot`
(OP level 4 by default) can use these commands.

| Command | Effect |
| --- | --- |
| `/pea antibot` | Show automatic protection, attack mode, trigger, remaining time, recent connections, blocked IPs, rejections since startup, registration policy and pending CAPTCHAs. |
| `/pea antibot enable` | Save automatic protection as enabled and start watching for spikes. |
| `/pea antibot disable` | Save automatic protection as disabled. An active timer keeps running and the response shows how to stop it. |
| `/pea antibot attack start [seconds]` | Start attack mode manually, even with automatic protection disabled. Defaults to `duration_seconds`. |
| `/pea antibot attack stop` | End attack mode immediately. If automatic protection is enabled, a new spike can start it again. |
| `/pea antibot unblock <ip>` | Clear a temporary connection block. Use `/pea unlockip` for failed passwords. Address suggestions require `administration.show_ips`. |

Pumpkin reports login attempts before world entry. The independent per-IP
limiter allows the configured number in a rolling window and blocks the next
attempt. Blocked retries neither prolong the block nor count toward a spike.
The limiter applies to registered players and reconnects too.

Automatic protection counts attempts across addresses, including attempts
rejected by the waiting limit or registration policy. Each fresh group of
`activation_threshold` attempts inside the window starts attack mode or
extends it to at least `duration_seconds` from that spike. This can extend
a manual timer too. Staff notifications cover starts and ends.

With `restrict_registration`, new names cannot join during attack mode and
players already waiting cannot register. Existing accounts can still sign in.
Staff can use `/pea forceregister`. With the restriction off, attack mode
can still require CAPTCHA if configured. Restarting clears timers, counters and temporary
blocks. Reloading keeps the current timer and clears per-IP history only
if the connection limits change.

Times in these two sections and manual timers accept 1–86400 seconds.
The limiter tracks up to 4096 IPs with 1–256 attempts each. When full it
rejects new addresses until entries expire. The global window tracks up
to 65536 attempts, also the maximum activation threshold.

### CAPTCHA

Choose `mode` under `[antibot.captcha]`. The default is `"off"`. Use
`"attack"` for connections arriving during automatic or manual attack mode,
or `"always"` for every connection that needs registration or password login.
Restored sessions skip the challenge. Players already connected when a spike
begins keep their current authentication step.

With `restrict_registration = true`, attack mode rejects new names before
they reach CAPTCHA. To let new players register after verification during
a spike, set `restrict_registration = false` and `mode = "attack"`.

Java 26.4 opens the verification dialog automatically. The same four digits
appear as a block pattern in chat. Use `/captcha 0123` or `/pea captcha 0123`
to answer, including any leading zeros. Use `/captcha` to show it again.
An incorrect four-digit answer replaces the challenge without extending
the timer. Each connection gets 1–10 attempts and 1–600 seconds. After a
correct answer, the normal password or registration timer starts. A dialog
submission also opens the next form. All regular password and 2FA checks
still apply.

Ending attack mode leaves issued challenges in place. Reloading with
`mode = "off"` releases pending challenges to the normal login step.
The block pattern is a lightweight check against simple automated clients.
Keep connection and password rate limits in place.

### Importing AuthMe accounts

Use the main server console while the server is empty. Put a UTF-8 CSV
(up to 4 MiB) directly in `plugins/data/pumpkinessauth/`. Export only the
exact player name and password hash. A header is optional for two columns
in that order. With a header, the importer prefers `realname`, then
`nickname`, then `username`, and looks for `hash` or `password`.

1. Run `pea import authme accounts.csv` to validate the entire file.
2. Check the count and run `pea import authme accounts.csv confirm` within
   60 seconds. The plugin verifies the file contents again, creates a
   backup, then inserts all accounts in one transaction.
3. Verify login and securely remove the CSV from the server. Treat the
   source file and any backups as sensitive.

Names must use ASCII letters, digits or underscores and meet configured
length limits. Existing or duplicate names, including case variants, cancel
the import. Supported formats are [AuthMe salted SHA-256](https://github.com/AuthMe/AuthMeReloaded/blob/master/samples/website_integration/Sha256.php)
(`$SHA$salt$digest`) and bcrypt (`$2a$`, `$2b$`, `$2y$`, cost 4–14,
passwords up to 72 bytes). Reset unsupported passwords before migrating.
The first successful password login replaces the imported hash with scrypt.
Imported accounts bind to a UUID on first login. Avoid forcing login for an
unverified identity. UUIDs, 2FA, sessions, IPs and player data are not imported.
Plan for authenticator reenrollment before opening access.

### Account privacy and deletion

`/pea info` completes matching registered names, including offline accounts,
for authorized users. The registration and last login IP fields show `Hidden`
by default for players and console. Click a name under “Registration IP shared with”
to open that account’s `/pea info` report.
`administration.show_ips = true` enables address display and records IPs on
new online registrations and successful password logins. Disabling it hides
saved addresses. Registration limits can independently record registration
addresses. Shared names are based only on recorded registration addresses.
A shared address can represent a household or proxy. Missing historical data
appears as unknown. Times use UTC. Forced logins and reconnects do not
update the last password login.

Self-service deletion requires `administration.allow_unregister = true`,
the `pumpkinessauth:command.unregister` permission (allowed by default),
a signed-in account and the current password. Both deletion flows refuse
operator accounts by default. Confirmation belongs to the initiating player connection
or console. Disconnecting, logging out, changing the password or reloading
the configuration invalidates the request.

**Deleting an account releases the name.** It revokes reconnect access,
disconnects the player and frees the registration slot. Minecraft data,
permissions, inventories and balances remain. Anyone claiming that offline
identity may inherit them. Use `/pea forcechangepassword` for account recovery.

### Audit log

With audit logging enabled, staff with the history permission can click
**[History]** in `/pea info`. Both commands default to OP level 4 and show
seven events per page, newest first, with UTC timestamps. Use the exact
player name. For an all-numeric name, include the page, e.g. `/pea audit 123 1`.
History follows the name across account deletion and re-registration.

History includes registration, successful and failed authentication, logout,
session restoration, account deletion and changes to passwords and 2FA.
The server audit omits routine registrations, sign-ins, restored sessions
and sign-outs. It includes lockouts, failed attempts, recovery code use,
staff actions, configuration reloads, manual backups, scheduled restores,
AuthMe imports and automatic attack mode activation. Forced login with
2FA records the password bypass separately from the completed sign-in.

Auth stores these events separately in `audit.redb`. Restoring an account
backup leaves this history intact. Protect the file alongside the account
database. Auth records event types and names without command text, passwords,
setup keys or recovery codes. By default it omits IPs. To save addresses
for authentication events and IP management commands, enable `audit.record_ips`.
Displaying saved addresses also requires `administration.show_ips`.

Auth keeps up to 10,000 events for 30 days by default. It caches retained
events in memory for faster queries, so increasing `max_entries` also
increases potential memory use and startup time. The oldest records
expire when either limit is reached. Reducing either limit on reload can
delete history immediately. Disabling logging stops new entries and hides
history while existing records continue to expire. If the log is unavailable,
Auth reports the error in the server log and keeps authentication running.

## Build and install

```sh
rustup toolchain install 1.100.1 --profile minimal --target wasm32-wasip3
cargo +1.100.1 build --locked --release --target wasm32-wasip3
cargo test --locked --release
```

1. Copy `target/wasm32-wasip3/release/pumpkin_ess_auth.wasm` to `plugins/`.
2. For a standalone offline Java server, set `online_mode = false` in the
   existing `[networking.java]` section of `pumpkin.toml`. Keep access private
   during setup. Approve `fs.write.data` when loading the plugin.
3. Verify `Loaded pumpkinessauth (0.18.2)` and test the login gate before
   allowing players in. Have trusted players claim existing names first,
   especially staff. Anyone who connects first can claim an unregistered name.

## Local database and backups

PumpkinEssAuth 0.13 stores accounts, encrypted 2FA records and active lockouts
in `plugins/data/pumpkinessauth/auth.redb`. It uses embedded redb transactions.
Account changes update individual records. Passwords retain their random
16-byte salts and scrypt hashes (N = 32768, r = 8, p = 3). Use one server per
data folder. Stop the server before moving the database.

On upgrade, check that `accounts-v1.json` is present. Auth imports it and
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

## Configure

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
outstanding reconnect tickets. Omitted settings use these defaults.

```toml
locale = "en_US"
use_client_locale = false

[colors]
primary = "#AAAAAA"
highlight = "#D8C092"
success = "#97C19E"
error = "#D98B8B"

[administration]
ignore_native_ops = false  # Ignore server OP status for 2FA requirements, 2FA resets, reconnects and account deletion
ignore_security_permissions = false  # Ignore all pumpkinessauth:security.* grants, including those from *
show_ips = false
allow_unregister = false  # Allow players to delete their login account. Minecraft player data stays intact.

[api]
enabled = true
allowed_plugins = ["pumpkiness"]  # Exact plugin names allowed to read authentication status and events

[login_effects]
action_bar = true
particles = true
sound = true

[registration]
enabled = true  # Allow players to register. Staff can still use /pea forceregister.

[ip_limits]
registrations = 0
registration_window_hours = 0  # Count registrations within this many hours (0 = all time)
logged_in = 0  # Players signed in at once per IP (0 = unlimited)
unauthenticated = 0  # Players waiting to register or sign in per IP (0 = unlimited)

[connection_limits]
enabled = false  # Limit connection attempts per IP independently of attack mode
connections_per_ip = 5  # Allowed attempts within the window before a temporary block
window_seconds = 10
block_seconds = 60

[antibot]
enabled = false  # Enable automatic protection. Disabling it lets active attack mode run until its timer expires.
activation_threshold = 20  # Connections within the window that trigger attack mode
window_seconds = 10
duration_seconds = 120  # Seconds attack mode lasts after the last spike
restrict_registration = true  # Only registered accounts may join during attack mode
notify_staff = true  # Notify staff when attack mode starts or ends

[antibot.captcha]
mode = "off"  # "off", "attack" during attack mode, or "always" before registration and login. Restored sessions skip CAPTCHA.
timeout_seconds = 45
attempts = 3  # Wrong answers before disconnect. Retrying does not reset the timer.

[sessions]
allow_operators = false
reconnect_seconds = 120

[failed_logins]
limit = 3
ip_limit = 10
hashes_per_second = 6
cooldown_seconds = 60

[protection]
game_mode = "adventure"
at_spawn = true  # Wait at spawn until login, then return to the saved location
empty_inventory = true
invulnerable = true
vision = "blindness"

[names]
min_length = 3
max_length = 16
block_case_variants = true

[password]
min_length = 10
max_length = 100
require_uppercase = false
require_lowercase = false
require_digit = false
require_symbol = false
block_common_passwords = true
blocked = []

[timeouts]
boss_bar = true
register_seconds = 120
login_seconds = 60

[cooldowns]
register_seconds = 2
login_seconds = 5

[backups]
enabled = true  # Create automatic backups when account or lockout data changes
interval_hours = 24
keep = 7  # Number to keep per type (automatic and manual)
backup_before_migration = true

[audit]
enabled = true  # Record authentication and administrative events in audit.redb
retention_days = 30
max_entries = 10000
record_ips = false  # Save IP addresses with events. Viewing them also requires administration.show_ips

[two_factor]
enabled = false  # Enable enrollment and enforcement. Disabling does not delete stored factors.
allow_enrollment = false  # Allow new enrollments. Existing factors remain enforced unless 2fa is disabled.
issuer = "PumpkinEssAuth"  # Server name shown in the authenticator app
require_all = false  # Require every account to enroll at login
require_operators = false  # Require operators to enroll even when require_all is false
allow_recovery_codes = true
recovery_code_count = 8
setup_timeout_seconds = 300
login_timeout_seconds = 60

[two_factor.failed_attempts]
limit = 3
cooldown_seconds = 60

[two_factor.sessions]
reconnect_seconds = 120
allow_operators = false  # Allow operators to skip login on reconnect
allow_recovery_login = false  # Allow reconnects without signing in after using a recovery code

[two_factor.administration]
operator_reset_console_only = true  # Only the server console can reset an operator’s 2FA
```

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
the original coordinates, rotation, dimension, game mode and inventory in the player's
NBT under `pumpkinessauth`. Pumpkin saves the ordinary position at the surface
above that dimension’s spawn and the inventory empty. This also happens when
a reconnect session is available. Disconnecting again before signing in
preserves the original return point and items. The existing `at_spawn` and
`empty_inventory` switches control both disconnect and login behavior.

**Back up player data before upgrading.** Keep the plugin installed for
restoration. Removing it while players are staged leaves their items and
return points in custom data until the plugin is available again. Avoid
plugins that strip custom entity data. To retire the plugin, disable
`at_spawn` and `empty_inventory`, set `game_mode` to `off` and let staged
players sign in and disconnect before removing it.

If a crash skips the leave event, the last save may still contain the
original position and inventory. Java 26.4 on Pumpkin 0.3.0 also stages
players when commands are published, before the initial chunk center and
position are chosen. Bedrock sends its initial position before the join
hook, so it depends on a successful previous disconnect save. This also
matters on the first connection after upgrading.

**Java location privacy.** Java's initial Play Login packet can include
the last death location before the password prompt. PumpkinEssAuth alone
cannot remove that field. Players also learn their current dimension.
Waiting at spawn protects the logout position, which is a separate value.
The plugin runs independently and requires no proxy.

### Disconnect regression test

After building, run `python3 -B tests/disconnect.py` from the auth directory
in this workspace. It uses the shared Java bot and a temporary loopback
server. It inspects saved player NBT before reconnecting, restarts the
server and checks password and session restoration.

Run `python3 -B tests/migration.py /path/to/0.12.10.wasm` to test upgrading a disposable enrolled account.

Run `python3 -B tests/integration.py` with a sibling PumpkinEss release build to exercise both plugins together.

Run `cargo test --release audit_query_benchmark -- --ignored --nocapture` for a native benchmark of 10,000 synthetic audit events.

Run `cargo test --release password_lock_benchmark -- --ignored --nocapture`
to sample state lock availability during native registration and password changes.

Run `python3 -B tests/hashing.py` for overlapping registration, password changes and sign-ins on two Java connections. The reported times include the server and network.

Run `python3 -B tests/audit.py` to check audit permissions, persistence, filtering and privacy.

Run `python3 -B tests/backups.py` for rotation, restore confirmation, corruption handling and offline recovery.

Run `python3 -B tests/permissions.py` with a sibling PumpkinEssPerms release build to verify security grants and offline protection.

Run `python3 -B tests/security.py` to exercise password rules, persisted
lockouts and missing-database refusal on a disposable Java server.

Run `python3 -B tests/release16.py` for migration, recovery and registration
limits. From plugin-dev, run `python3 auth/tests/release16_demo.py artifacts/FRESH`
with an unused directory to record a two-client demonstration.

Run `python3 -B tests/captcha.py` for challenge admission, Java dialog and
chat prompts, restored sessions, timeout and configuration reloads.

Run `python3 -B tests/antibot.py` on Linux for shared IPs, separate loopback
addresses, session restoration, temporary blocks, attack controls and reloads.

Run `python3 -B tests/administration.py` for countdown packets, locale selection,
admin commands, deletion and restart. `tests/pea.py` checks permissions and aliases.

Run `python3 -B tests/two_factor.py` to test enrollment, code verification,
recovery, replay protection and administrative reset on a disposable server.

Run `uv run --with zxing-cpp --with pillow python -B tests/dialogs.py` to
exercise the Java dialog packets, decode the QR image independently and
verify preview cleanup, stale submissions, cancellation and recovery.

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
- Tested with Java 26.4 on a disposable offline server. Bedrock and proxy
  identity forwarding remain untested.
