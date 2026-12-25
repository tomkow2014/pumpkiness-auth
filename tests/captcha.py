"""Check CAPTCHA admission and dialog packets on a disposable Java server."""
from pathlib import Path
import re
import shutil
import tempfile
from uuid import UUID

import disconnect
from disconnect import PROJECT, connect, expect, mc, start
from security import disconnected


class Client(disconnect.Client):
    def play(self, kind, data, events):
        if data.startswith(UUID("8b622a5f-ce30-4b51-9db3-bd63bea4a681").bytes):
            if data[16] == 0:
                self.bar_color = data[-3]
            elif data[16] == 4:
                self.bar_color = data[-2]
                events.put(("bar color", self.bar_color))
        if kind == 144:
            self.form = data
            events.put("captcha form" if b"/captcha" in data else "password form")
        if kind == 125 and "█" in mc.component(data):
            self.picture = mc.component(data)
        super().play(kind, data, events)

    def submit(self, code):
        ref = re.search(rb"pumpkinessauth:[0-9a-f]{16}/captcha", self.form)[0]
        answer = code.encode()
        body = b"\x0a\x08\x00\x05value" + len(answer).to_bytes(2, "big") + answer + b"\0"
        self.send(68, mc.string(ref.decode()) + mc.varint(len(body)) + body)


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = directory / "config.toml"
    config.write_text('[antibot.captcha]\nmode="attack"\ntimeout_seconds=10\n')
    with start(root) as (port, console, logs):
        def admin(command, result):
            console("pea " + command)
            expect(logs, result)

        with connect(port, "Sam") as (bot, events):
            expect(events, "Register with")
            bot.command("register test-only-456 test-only-456")
            expect(events, "Registered and signed in")
        expect(logs, "Sam left")
        admin("forceregister Alex test-only-123", "Account registered")
        admin("antibot attack start 90", "Attack mode started")
        with connect(port, "Sam") as (_, events):
            expect(events, "session was restored")
        with connect(port, "Visitor") as (_, events):
            disconnected(events, "Registration is temporarily closed")
        with connect(port, "Alex") as (bot, events):
            expect(events, "captcha form")
            assert bot.picture.encode() in bot.form
            assert len(bot.picture.splitlines()) == 7
            assert all(len(row) == 15 for row in bot.picture.splitlines())
            initial = bot.form
            bot.command("login test-only-123")
            expect(events, "Enter the four digits")
            bot.command("pea captcha")
            expect(events, "captcha form")
            assert bot.form != initial and bot.picture.encode() in initial
            bot.submit("abc")
            expect(events, "Enter four digits")
            bot.command("pea captcha bad")
            expect(events, "Usage: /pea captcha")
            admin("antibot", "CAPTCHAs pending: 1")
            admin("antibot attack stop", "Attack mode stopped")
            assert bot.bar_color == 2  # short CAPTCHA starts red
            config.write_text('[antibot.captcha]\nmode="off"\n')
            admin("reload", "configuration reloaded")
            expect(events, ("bar color", 6))  # normal login returns to white
            bot.command("login test-only-123")
            expect(events, "Signed in. Welcome back!")
        config.write_text('[antibot.captcha]\nmode="always"\ntimeout_seconds=3\n')
        admin("reload", "configuration reloaded")
        with connect(port, "Visitor") as (bot, events):
            expect(events, "captcha form")
            bot.command("pea register test-only-456 test-only-456")
            expect(events, "Enter the four digits")
            bot.command("register")
            expect(events, "captcha form")
            disconnected(events, "CAPTCHA timed out")
        expect(logs, "Visitor left")
        admin("antibot", "CAPTCHAs pending: 0")


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("CAPTCHA modes, dialog, chat, admission, restored session, reload and timeout passed")
