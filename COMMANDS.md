# Commands and permissions

[Installation](README.md) · [Configuration](CONFIGURATION.md) · [Backup commands](CONFIGURATION.md#backup-commands)

## Player commands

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

On Java 26.4 and 26.4.1, run `/register`, `/login` (or `/l`), `/changepassword` or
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

### Authenticator setup and login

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

Java 26.4 and 26.4.1 open the verification dialog automatically. The same four digits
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
