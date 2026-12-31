<p align="center">
  <img src="assets/pumpkinessauth.svg" width="649" alt="PumpkinEssAuth">
</p>

<p align="center">
  Player logins and optional two-factor authentication for <a href="https://github.com/Pumpkin-MC/Pumpkin">Pumpkin</a> servers.
</p>

<p align="center">
  <a href="https://github.com/tomkow2014/pumpkiness-auth/releases">Download</a> ·
  <a href="COMMANDS.md">Commands &amp; permissions</a> ·
  <a href="CONFIGURATION.md">Configuration</a> ·
  <a href="AUTH_API.md">Authentication API</a>
</p>

<details>
  <summary>Preview</summary>

  <p align="center">
    <img src="assets/register.gif" alt="A new player runs /register, fills in the Create your account form and is signed in.">
  </p>
  <p align="center">
    <img src="assets/login.gif" alt="After signing out, a player runs /login and signs back in through the Welcome back form.">
  </p>
  <p align="center">
    <img src="assets/two_factor.gif" alt="A signed-in player runs /pea 2fa enable, confirms their password and opens the QR code map in Connect your authenticator.">
  </p>
</details>

## Install

PumpkinEssAuth works on its own. It saves accounts on your server, so you don’t need PumpkinEss or a separate database.

1. Download **`pumpkin_ess_auth.zip`** from [GitHub Releases](https://github.com/tomkow2014/pumpkiness-auth/releases) and extract `pumpkin_ess_auth.wasm`. This build is for Pumpkin `0.3.1+26.4.1-26.70`.
2. Drop it into your server’s `plugins/` folder.
3. If you’re running a standalone Java server in offline mode, set `online_mode = false` under `[networking.java]` in `pumpkin.toml`.
4. Start Pumpkin, approve `fs.write.data` and run `/pea version` to check that Auth loaded.

**Already have players?** In offline mode, whoever registers a name first gets it. Give your staff and regulars a chance to register before you open the server to everyone. You can also [import accounts from AuthMe](COMMANDS.md#importing-authme-accounts).

Use a unique password and a protected connection. Clients, proxies and other plugins can log password commands. See [limitations](CONFIGURATION.md#limits) before opening your server.

## Getting started

On Java 26.4.1, type `/register` to open the signup form. Next time you join, use `/login`. If you’d rather stick to chat, these commands work on any client.

| To… | Try |
| --- | --- |
| Register | `/register <password> <confirm>` |
| Sign in | `/login <password>` or `/l <password>` |
| Sign out | `/logout` |
| Change your password | `/changepassword <old> <new>` |
| Check your 2FA settings | `/2fa` |
| See all your commands | `/pea help` |

By default, passwords need to be 10–100 characters long with no spaces.

## Configuration

Edit `plugins/data/pumpkinessauth/config.toml`, then run `/pea reload` as an operator.

- To turn on [2FA](COMMANDS.md#two-factor-authentication), set `enabled` and `allow_enrollment` to `true` under `[two_factor]`.
- By default, players have [two minutes to rejoin](CONFIGURATION.md#reconnect-sessions) without signing in again. If your proxy hides player IPs, set `reconnect_seconds = 0` under both `[sessions]` and `[two_factor.sessions]`.
- If you also use PumpkinEss, [link the two plugins](CONFIGURATION.md#plugin-integration) so players get their welcome message and economy account after they sign in.

Before you upgrade, stop the server and back up your player data and `plugins/data/pumpkinessauth/`. If you use 2FA, keep a separate backup of your master key.

If you’re removing Auth, [restore players’ inventories and positions](CONFIGURATION.md#disconnect-and-recovery) first.

## Build from source

```sh
rustup toolchain install 1.100.1 --profile minimal --target wasm32-wasip3
cargo +1.100.1 build --locked --release --target wasm32-wasip3
```

You’ll find the plugin at `target/wasm32-wasip3/release/pumpkin_ess_auth.wasm`. Run `python3 tools/package.py` to build a ZIP alongside it with the source, license and notices.

## License

[GNU GPL version 3 only](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.txt)

[Testing guide](TESTING.md) · [Release checklist](RELEASE.md)

**Unofficial Minecraft plugin.** PumpkinEssAuth is not affiliated with or endorsed by PumpkinMC, Mojang or Microsoft.
