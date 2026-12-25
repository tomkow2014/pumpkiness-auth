"""Check the Java command tree, server suggestions, and clickable account names."""
import json
import shutil
import tempfile
import time
from pathlib import Path

import disconnect
from disconnect import PROJECT, connect, expect, mc, start
from pea import CommandClient


class LinkClient(CommandClient):
    def play(self, kind, data, events):
        if kind == 125 and mc.component(data).startswith("Registration IP shared with:"):
            self.shared = data
        super().play(kind, data, events)


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    (directory / "config.toml").write_text("administration = {show_ips = true}\n")
    (directory / "lockouts-v1.json").write_text(json.dumps(
        {"ip:192.0.2.42": int(time.time() + 300) * 1000}
    ))
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Register with")
        for literal in ("pea", "help", "reload", "register", "login", "logout",
                        "changepassword", "unregister", "stats", "unlock", "unlockip",
                        "info", "forceregister", "forcelogin", "forcelogout",
                        "forcechangepassword", "forceunregister", "2fa", "enable", "disable",
                        "recover", "regenerate", "cancel", "status", "reset2fa", "require2fa", "unrequire2fa"):
            assert mc.string(literal) in bot.commands, literal
        bot.command("register test-only-123 test-only-123")
        expect(events, "Registered and signed in")
        console("op Tester")
        expect(logs, "operator")

        def suggest(verb, prefix, names):
            command = f"/pea {verb} "
            bot.send(15, mc.varint(42) + mc.string(command + prefix))
            expect(events, (42, len(command), len(prefix), sorted(names)))
            print("Verified", verb, flush=True)

        with connect(port, "Sam") as (_, other):
            expect(other, "Register with")
            suggest("antibot", "a", ["attack"])
            suggest("antibot attack", "st", ["start", "stop"])
            suggest("backup", "i", ["info"])
            console("pea backup")
            expect(logs, "Backup created")
            backup = next((directory / "backups").glob("*-manual.json"))
            suggest("backup info", backup.stem[:-3], [backup.stem])
            suggest("forceregister", "s", ["Sam"])
            console("pea forceregister Sam test-only-456")
            expect(other, "Account registered")
            suggest("forcelogin", "s", ["Sam"])
            suggest("forcelogout", "t", ["Tester"])
            suggest("unlockip", "192", ["192.0.2.42"])
            for verb in ("info", "history", "audit", "forcechangepassword", "forceunregister", "unlock",
                         "reset2fa", "require2fa", "unrequire2fa"):
                suggest(verb, "s", ["Sam"])
            bot.command("pea info Tester")
            expect(events, "Registration IP shared with: Sam")
            assert b"run_command" in bot.shared and b"/pea info Sam" in bot.shared
            bot.command("pea info Sam")
            expect(events, "Registration IP shared with: Tester")
            assert b"/pea info Tester" in bot.shared


if __name__ == "__main__":
    disconnect.Client = LinkClient
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Player and address suggestions and clickable shared accounts passed")
