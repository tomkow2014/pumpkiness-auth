"""Pass the path to a 0.12.10 WASM build to exercise an actual server upgrade."""
import json
import shutil
import sys
import tempfile
import time
from pathlib import Path

import disconnect
from disconnect import PROJECT, connect, expect, snapshot, start
from two_factor import Client, code


def run(root, old):
    data = root / "plugins/data/pumpkinessauth"
    data.mkdir(parents=True)
    plugin = root / "plugins/pumpkin_ess_auth.wasm"
    shutil.copy(old, plugin)
    (data / "config.toml").write_text("[two_factor]\nenabled=true\nallow_enrollment=true\n")
    with start(root) as (port, _, _), connect(port) as (bot, events):
        expect(events, "Register with")
        bot.command("register test-only-123 test-only-123")
        expect(events, "Registered and signed in")
        bot.command("pea 2fa enable test-only-123")
        expect(events, "/pea 2fa confirm")
        bot.command("pea 2fa confirm " + code(bot.secret, int(time.time()) // 30))
        expect(events, "Copy all codes")
        recovery = bot.codes[0]
    legacy = data / "accounts-v1.json"
    original = legacy.read_bytes()
    locks = {"name:Sam": int(time.time() + 600) * 1000}
    for file in ("lockouts-v1.json", "two-factor-lockouts.json"):
        (data / file).write_text(json.dumps(locks))
    shutil.copy(PROJECT / "target/wasm32-wasip3/release" / plugin.name, plugin)
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Sign in with")
        export = snapshot(data, console, logs)
        assert export["accounts"] == json.loads(original)
        assert export["lockouts"] == export["factor_lockouts"] == locks
        assert next((data / "backups").glob("*-migration.json"))
        bot.command("login test-only-123")
        expect(events, "authenticator code")
        bot.command("pea 2fa recover " + recovery)
        expect(events, "Signed in.")
    assert legacy.read_bytes() == original


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp), Path(sys.argv[1]))
    print("Legacy password, enrolled factor, recovery code and lockouts migrated successfully")
