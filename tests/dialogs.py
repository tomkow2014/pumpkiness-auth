"""Run with uv run --with zxing-cpp --with pillow python -B tests/dialogs.py."""
import re
from uuid import UUID
import shutil
import tempfile
import time
from pathlib import Path

import zxingcpp
from PIL import Image
import disconnect
from disconnect import PROJECT, connect, expect, start, mc
from two_factor import code


class Client(disconnect.Client):
    def play(self, kind, data, events):
        if data.startswith(UUID("8b622a5f-ce30-4b51-9db3-bd63bea4a681").bytes):
            if data[16] == 0 and b"Scan QR code" in data:
                assert b"30s" in data and b"#B7BABE" in data
                events.put("scan started")
            if data[16] == 4 and data[17] == 2:
                events.put("scan warning")
            if data[16] == 1:
                events.put("bar removed")
        if kind == 144:
            assert data.startswith(b"\0\x0a") and b"minecraft:multi_action" in data
            assert b"Typed text is visible" not in data
            self.form = data
            events.put("form")
        elif kind == 53 and data.startswith(b"\x80\x80\x80\x01"):
            self.pixels = data[14:]
            assert len(self.pixels) == 128 * 128
            events.put("map" if any(self.pixels) else "erased")
        elif kind == 111 and data == bytes([0, 0]):
            events.put("hotbar cleared")
        elif kind == 99 and data == bytes([0]):
            events.put("cursor cleared")
        elif kind == 111 and data[0] == 40:
            events.put("empty" if data == bytes([40, 0]) else "preview")
        elif kind == 125 and self.name == "Tester":
            assert b"[Open]" not in data
            assert b"otpauth://" not in data and b"Copy all codes" not in data
        super().play(kind, data, events)

    def click(self, action, **values):
        ref = re.search(rb"pumpkinessauth:[0-9a-f]{16}/" + action.encode(), self.form)[0]
        def tag(s):
            b = s.encode()
            return len(b).to_bytes(2, "big") + b
        body = b"\x00"  # An absent custom payload is a length-prefixed TAG_End.
        if values:
            body = b"\x0a" + b"".join(b"\x08" + tag(k) + tag(v) for k,v in values.items()) + b"\0"
        self.send(68, mc.string(ref.decode()) + mc.varint(len(body)) + body)


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    (directory / "config.toml").write_text("[two_factor]\nenabled=true\nallow_enrollment=true\n")
    password = "test-only-123"
    with start(root) as (port, _, _), connect(port) as (bot, events):
        expect(events, "Register with")
        def open_form(command="pea dialog"):
            bot.command(command)
            expect(events, "form")
        open_form("register")
        bot.click("register", value=password, repeat=password)
        expect(events, "Registered and signed in")
        open_form("pea 2fa enable")
        bot.click("enable", value=password)
        expect(events, "form")
        assert b"#97C19E" in bot.form and b"#D98B8B" in bot.form
        key = re.search(rb"secret=([A-Z2-7]{32})", bot.form)[1]
        bot.click("map")
        expect(events, "map")
        expect(events, "preview")
        image = Image.frombytes("L", (128,128), bytes(255 if p==34 else 0 for p in bot.pixels))
        result = zxingcpp.read_barcode(image.resize((512,512), Image.Resampling.NEAREST))
        assert result and result.text.encode() in bot.form and key in result.text.encode()
        expect(events, "scan started")
        bot.command("pea dialog")
        expect(events, "erased")
        expect(events, "empty")
        expect(events, "bar removed")
        expect(events, "form")
        stale = bot.form
        open_form()
        current = bot.form
        bot.form = stale
        bot.click("cancel")
        bot.form = current
        bot.click("confirm", value=code(key, int(time.time())//30))
        expect(events, "2FA enabled.")
        expect(events, "form")
        codes = re.findall(rb"[A-Z2-7]{6}(?:-[A-Z2-7]{6}){3}", bot.form)
        assert len(set(codes)) == 8 and b"Copy all codes" in bot.form
        bot.command("logout")
        expect(events, "Signed out")
        open_form("login")
        bot.click("login", value=password)
        expect(events, "form")
        open_form("2fa")
        bot.click("recover", value=codes[0].decode())
        expect(events, "Signed in.")
        with connect(port, "Sam") as (other, queue):
            expect(queue, "Register with")
            other.command("register test-only-456 test-only-456")
            expect(queue, "Registered and signed in")
            other.command("pea 2fa enable test-only-456")
            expect(queue, "Open QR setup")
            other.command("pea dialog")
            expect(queue, "form")
            other.click("map")
            expect(queue, "preview")
            expect(queue, "scan started")
            started = time.monotonic()
            time.sleep(15)
            expect(queue, "scan warning")
            expect(queue, "erased")
            assert 29 <= time.monotonic() - started < 35
            expect(queue, "hotbar cleared")
            expect(queue, "empty")
            expect(queue, "cursor cleared")
            expect(queue, "bar removed")
            expect(queue, "form")
            assert b"Verify" in other.form
            other.click("cancel")
            expect(queue, "Setup cancelled")
            other.command("pea dialog")
            expect(queue, "form")
            assert b"Start setup" in other.form and b"otpauth://" not in other.form
            other.command("pea changepassword")
            expect(queue, "form")
            assert b"Authenticator code" not in other.form
            other.click("change", value="test-only-456", new="test-only-789", repeat="test-only-789")
            expect(queue, "Password changed.")
        open_form("changepassword")
        assert b"Authenticator code" in bot.form
        bot.click("change", value=password, new="test-only-567", repeat="wrong")
        expect(events, "Passwords do not match")
        open_form("changepassword")
        bot.click("change", value=password, new="test-only-567", repeat="test-only-567",
                  code=code(key, int(time.time())//30 + 1))
        expect(events, "Password changed.")
    logs = (root/"logs/latest.log").read_bytes()
    assert all(secret not in logs for secret in [key, password.encode(), *codes])


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Native registration, login, QR decode, map cleanup, confirmation and recovery passed")
