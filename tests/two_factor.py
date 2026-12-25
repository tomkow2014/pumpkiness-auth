"""Verify authenticator interoperability and the login gate with a disposable account."""
import base64
import hashlib
import hmac
import json
import re
import shutil
import tempfile
import time
from pathlib import Path

import disconnect
from disconnect import snapshot, PROJECT, connect, expect, start, mc


class Client(disconnect.Client):
    def play(self, kind, data, events):
        if kind == 125:
            text = mc.component(data)
            if "Copy setup key" in text:
                assert b"copy_to_clipboard" in data
                self.secret = re.search(rb"secret=([A-Z2-7]{32})", data)[1]
                self.codes = []
            if re.fullmatch(r"[A-Z2-7]{6}(-[A-Z2-7]{6}){3}", text):
                self.codes.append(text)
                return
            if "Copy all codes" in text:
                assert len(self.codes) == 8
                assert all(c.encode() in data for c in self.codes)
        super().play(kind, data, events)


def code(key, step):
    digest = hmac.new(base64.b32decode(key), step.to_bytes(8, "big"), hashlib.sha1).digest()
    index = digest[-1] & 15
    number = int.from_bytes(digest[index:index+4], "big") & 0x7fffffff
    return f"{number % 1000000:06}"


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = directory / "config.toml"
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        generated = config.read_text()
        assert generated.index("[cooldowns]") < generated.index("[two_factor]")
        defaults = generated.split("[two_factor]\n", 1)[1]
        assert defaults.startswith("enabled = false  #")
        plain = {line.split()[0] for line in defaults.splitlines() if " = " in line and "  #" not in line}
        assert plain == {"allow_recovery_codes", "recovery_code_count", "setup_timeout_seconds",
                         "login_timeout_seconds", "limit", "cooldown_seconds", "reconnect_seconds"}
        expect(events, "Register with")
        bot.command("register test-only-123 test-only-123")
        expect(events, "Registered and signed in")
        bot.command("2fa enable test-only-123")
        expect(events, "Usage: /pea 2fa enable <password>")
        bot.command("pea 2fa disable test-only-123")
        expect(events, "Usage: /pea 2fa disable <password> <code>")
        bot.command("pea 2fa enable test-only-123")
        expect(events, "2FA is disabled")
        assert not (directory / "master.key").exists()
        config.write_text("[two_factor]\nenabled = true\nallow_enrollment = true\n")
        console("pea reload")
        expect(logs, "configuration reloaded")
        console("pea require2fa Tester")
        expect(events, "Sign in again")
        bot.command("login test-only-123")
        expect(events, "2FA required")
        bot.command("pea 2fa enable test-only-123")
        expect(events, "/pea 2fa confirm")
        key = bot.secret
        step = int(time.time()) // 30
        bot.command("pea 2fa confirm " + code(key, step))
        expect(events, "Copy all codes")
        recovery = bot.codes[0]
        export = json.dumps(snapshot(directory, console, logs))
        assert key not in export.encode() and recovery not in export
        bot.command("logout")
        expect(events, "Signed out")
        bot.command("login test-only-123")
        expect(events, "authenticator code")
        bot.command("2fa " + code(key, step))
        expect(events, "already used")
        bot.command("2fa " + code(key, step+1))
        expect(events, "Signed in.")
        bot.command("changepassword test-only-123 test-only-456")
        expect(events, "six-digit")
        assert len(snapshot(directory, console, logs)["accounts"]["Tester"]["factor"]["recovery"]) == 8
    config.write_text("[two_factor]\nenabled = true\nallow_enrollment = false\n")
    with start(root) as (port, console, logs):
        with connect(port) as (bot, events):
            expect(events, "Sign in with")
            console("pea forcelogin Tester")
            expect(events, "authenticator code")
            bot.command("2fa " + code(key, step+1))
            expect(events, "already used")
            bot.command("2fa recover " + recovery)
            expect(events, "Usage: /pea 2fa recover <code>")
            bot.command("pea 2fa recover")
            expect(events, "Usage: /pea 2fa recover <code>")
            bot.command("2fa abc")
            expect(events, "Usage: /2fa <code>")
            bot.command("pea 2fa recover " + recovery)
            expect(events, "Signed in.")
            bot.command("2fa")
            expect(events, "7/8")
            console("pea history Tester")
            expect(logs, "Recovery code used")
            expect(logs, "Forced login · by Console")
            expect(logs, "Failed 2FA attempt")
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Sign in with")
        bot.command("login test-only-123")
        expect(events, "authenticator code")
        original = snapshot(directory, console, logs)["accounts"]["Tester"]["factor"]
        config.write_text("[two_factor]\nenabled = false\nallow_enrollment = true\nrequire_all = true\n")
        console("pea reload")
        expect(logs, "configuration reloaded")
        bot.command("2fa")
        expect(events, "Sign in with")
        bot.command("login test-only-123")
        expect(events, "Signed in.")
        bot.command("pea 2fa status")
        expect(events, "Disabled on server (enrolled)")
        bot.command("pea 2fa enable test-only-123")
        expect(events, "2FA is disabled")
        assert snapshot(directory, console, logs)["accounts"]["Tester"]["factor"] == original
        config.write_text("[two_factor]\nenabled = true\nallow_enrollment = false\n")
        console("pea reload")
        expect(logs, "configuration reloaded")
        bot.command("logout")
        expect(events, "Signed out")
        bot.command("login test-only-123")
        expect(events, "authenticator code")
        bot.command("pea 2fa recover " + recovery)
        expect(events, "already used")
        console("pea reset2fa Tester")
        expect(logs, "confirm")
        console("pea reset2fa Tester confirm")
        expect(events, "Sign in again")
        assert "factor" not in snapshot(directory, console, logs)["accounts"]["Tester"]


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Enrollment, authenticator, replay, recovery, forced login and reset passed")
