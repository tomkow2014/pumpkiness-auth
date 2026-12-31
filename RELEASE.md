# PumpkinEssAuth 0.18.3 release checklist

Target stock Pumpkin `0.3.1+26.4.1-26.70`. Use GitHub tag `v0.18.3` and mark the release as a prerelease.

## Before sharing the Wasm

- [ ] Run `cargo fmt --check` and `cargo test --locked --release`. Build with `python3 tools/package.py` from the release commit.
- [ ] On a disposable server, follow the [install instructions](README.md#install). Register, sign out and sign in with a Java client.
- [ ] Run the [integration tests](TESTING.md) for disconnects, password lockouts, 2FA, backups and PumpkinEss integration.
- [ ] Extract `pumpkin_ess_auth.zip`. Check the Wasm, GPL license, third-party and Rust notices. Run `python3 tools/package.py` inside the extracted `source/` directory.
- [ ] Make the source repository public before sharing download links. Attach the ZIP to the GitHub prerelease. Link the matching ZIP alongside any separate Wasm download.

## GitHub release notes

### PumpkinEssAuth 0.18.3 · Early Access

PumpkinEssAuth adds local accounts to Pumpkin servers. Players can register and sign in through Java dialogs or commands. Server owners can enable authenticator apps and recovery codes, import AuthMe accounts and manage backups with `/pea`. PumpkinEss integration is optional.

This build restores login positions across worlds and checks for inventory conflicts before returning saved items.

Download **pumpkin_ess_auth.zip**, extract **pumpkin_ess_auth.wasm** into `plugins/`, start Pumpkin and approve `fs.write.data`. Check `/pea version`. Built for Pumpkin `0.3.1+26.4.1-26.70`.

Back up player data and the Auth data folder before upgrading. Keep a separate copy of `master.key` if you use 2FA. Reserve staff names before opening an offline server. Use unique passwords over a protected connection. Bedrock and proxy identity forwarding remain unverified.

[Installation](https://github.com/tomkow2014/pumpkiness-auth#install) · [Commands](https://github.com/tomkow2014/pumpkiness-auth/blob/v0.18.3/COMMANDS.md) · [Limits](https://github.com/tomkow2014/pumpkiness-auth/blob/v0.18.3/CONFIGURATION.md#limits)

## Before submitting to PumpkinMarket

- [ ] Confirm the Auth listing ID, monitored support email or Discord, [icon](assets/icon.png), category and public links. Use genuine gameplay previews.
- [ ] Confirm the version `0.18.3`, Early Access track, `pumpkin_ess_auth.wasm` and release notes before uploading.
- [ ] Review the [guidelines](https://market.pumpkinmc.org/guidelines), [developer agreement](https://market.pumpkinmc.org/developer-terms) and [terms](https://market.pumpkinmc.org/terms).

## PumpkinMarket description

Give players local accounts on your Pumpkin server. Use `/register` and `/login` to open Java forms, or enter the commands in chat. Add optional two-factor authentication, import AuthMe accounts and manage backups without a separate database. Works independently or alongside PumpkinEss.

**Early Access** for Pumpkin `0.3.1+26.4.1-26.70`. Tested on Java. Bedrock and proxy identity forwarding remain unverified. In offline mode, reserve staff names first. Use unique passwords and a protected connection. If players share an untrusted IP, disable the two-minute reconnect window in both session sections.

Auth needs `fs.write.data` to store configuration, accounts, password hashes, lockouts, audit history and backups locally. Records can contain IP addresses. Protect the data directory and keep a separate backup of your 2FA master key.

[Setup and commands](https://github.com/tomkow2014/pumpkiness-auth) · [Matching source, license and notices](https://github.com/tomkow2014/pumpkiness-auth/releases/download/v0.18.3/pumpkin_ess_auth.zip)

**Unofficial Minecraft plugin.** PumpkinEssAuth is not affiliated with or endorsed by PumpkinMC, Mojang or Microsoft.
