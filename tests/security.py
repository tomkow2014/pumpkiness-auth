"""Run against a temporary offline Java server, including two restarts."""
import json
import shutil
import tempfile
from pathlib import Path

from disconnect import PROJECT, connect, expect, start


def disconnected(events, message):
    try:
        expect(events, "unexpected successful authentication")
    except RuntimeError as error:
        assert message in str(error), error
    else:
        raise AssertionError("Expected a disconnect")


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    (directory / "config.toml").write_text(
        "cooldowns = {register_seconds = 0}\npassword = {min_length = 4}\nfailed_logins = {limit = 1, ip_limit = 1, cooldown_seconds = 120}\n"
    )
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Register with")
        bot.command("register tEsTeR tEsTeR")
        expect(events, "player name")
        bot.command("register password123 password123")
        expect(events, "password is blocked")
        console("pea forceregister Tester test-only-123")
        expect(events, "Account registered")
        bot.command("login incorrect")
        disconnected(events, "Too many failed logins")
    locks = json.loads((directory / "lockouts-v1.json").read_text())
    assert "name:Tester" in locks and "ip:127.0.0.1" in locks, locks
    with start(root) as (port, _, _), connect(port) as (bot, events):
        expect(events, "Sign in with")
        bot.command("login test-only-123")
        expect(events, "Try again")
    accounts = directory / "accounts-v1.json"
    accounts.rename(directory / "backup.json")
    with start(root) as (port, _, _), connect(port) as (_, events):
        disconnected(events, "Authentication unavailable")
    assert not accounts.exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Password policy, persisted account/IP lockouts and database loss passed")
