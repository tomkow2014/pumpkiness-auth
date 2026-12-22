"""Exercise v0.11 commands and countdown packets on a private Java server."""
import json
import shutil
import tempfile
from pathlib import Path
from uuid import UUID

import disconnect
from disconnect import PROJECT, connect, expect, start
from security import disconnected


class Client(disconnect.Client):
    def play(self, kind, data, events):
        if data.startswith(UUID("8b622a5f-ce30-4b51-9db3-bd63bea4a681").bytes):
            if data[16] == 0:
                assert data[-3:] == bytes([6, 0, 0]) and b"#B7BABE" in data
            if data[16] == 4:
                assert data[17:] == bytes([2, 0]), data.hex()
            events.put(f"bar {data[16]}")
        super().play(kind, data, events)


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = directory / "config.toml"
    config.write_text("""
[timeouts]
register_seconds = 16
[ip_limits]
registrations = 4
[languages.en]
register_prompt = "Please create an account."
[messages]
registered = "Account ready."
""")
    accounts = directory / "accounts-v1.json"
    with start(root) as (port, console, logs):
        with connect(port) as (bot, events):
            expect(events, "bar 0")
            expect(events, "Please create an account.")
            expect(events, "bar 2")
            expect(events, "bar 4")
            bot.command("register test-only-123 test-only-123")
            expect(events, "bar 1")
            expect(events, "Account ready.")
            bot.command("pea stats")
            expect(events, "have permission")
            bot.command("unregister test-only-123")
            expect(events, "disabled")
            console("pea stats")
            expect(logs, "Authenticated players: 1")
            console("pea info Tester")
            expect(logs, "Other accounts on this registration IP: None")
            console("pea unlock Tester")
            expect(logs, "Account unlocked")
            console("pea unlockip 127.0.0.1")
            expect(logs, "Address unlocked")
            console("pea forceregister Alex test-only-456")
            expect(logs, "Account registered")
            console("pea forceunregister Alex")
            expect(logs, "Confirm within 30s")
            assert "Alex" in json.loads(accounts.read_text())
            console("pea forceunregister Alex confirm")
            expect(logs, "Account deleted")
            assert "Alex" not in json.loads(accounts.read_text())
            config.write_text("[administration]\nallow_unregister = true\nshow_ips = true\n")
            console("pea reload")
            expect(logs, "configuration reloaded")
            console("pea info Tester")
            expect(logs, "Registration IP: 127.0.0.1")
            bot.command("pea unregister")
            expect(events, "Use /pea unregister <password>")
            bot.command("pea unregister test-only-123")
            expect(events, "/pea unregister confirm")
            bot.command("pea unregister confirm")
            disconnected(events, "Account deleted")
    assert json.loads(accounts.read_text()) == {}
    with start(root) as (port, _, _), connect(port) as (_, events):
        expect(events, "Register with")


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Admin commands, countdown, locale, self-deletion and empty database restart passed")
