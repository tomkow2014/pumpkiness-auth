"""Exercise the /pea command tree and live configuration reload on Java 26.4."""

import tempfile
import shutil
from pathlib import Path

from disconnect import PROJECT, Client, connect, expect, start


class CommandClient(Client):
    def play(self, kind, data, events):
        if kind == 17:
            self.commands = data
        super().play(kind, data, events)


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    config = directory / "config.toml"
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Register with")
        for literal in ("pea", "help", "reload"):
            assert bytes([len(literal)]) + literal.encode() in bot.commands
        bot.command("pea")
        expect(events, "/pea help")
        bot.command("pea reload")
        expect(events, "have permission")
        bot.command("pea register test-only-123 test-only-123")
        expect(events, "Registered and signed in")
        bot.command("pea help")
        expect(events, "/pea help")
        bot.command("pea reload")
        expect(events, "have permission")
        config.write_text("password = {min_length = 18}\n")
        console("pea reload")
        expect(logs, "configuration reloaded")
        bot.command("pea changepassword test-only-123 short")
        expect(events, "18 to 100")
        console("op Tester")
        expect(logs, "operator")
        bot.command("pea help")
        expect(events, "/pea forceunregister")
        expect(events, "/pea reload")
        bot.command("pea forceunregister Tester")
        expect(events, "Remove operator status")
        bot.command("forcelogout Tester")
        bot.command("pea info Tester")
        expect(events, "Status: Authenticated")
        bot.command("pea stats")
        expect(events, "Authenticated players: 1")
        config.write_text("password = {min_length = 0}\n")
        bot.command("pea reload")
        expect(events, "Could not reload")
        bot.command("changepassword test-only-123 short")
        expect(events, "18 to 100")
        config.write_text("password = {min_length = 4}\n")
        bot.command("pea reload")
        expect(events, "configuration reloaded")
        bot.command("pea logout")
        expect(events, "Signed out.")
        bot.command("pea l test-only-123")
        expect(events, "Signed in.")
        bot.command("pea reload")
        expect(events, "configuration reloaded")


if __name__ == "__main__":
    import disconnect
    disconnect.Client = CommandClient
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Help, permissions, live reload and prefixed authentication passed")
