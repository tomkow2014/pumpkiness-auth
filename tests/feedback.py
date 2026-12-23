"""Check player-only feedback packets on a disposable Java 26.4 server."""

import shutil
import tempfile
from pathlib import Path

from disconnect import PROJECT, connect, expect, mc, start


def check(root, enabled):
    folder = root / "plugins/data/pumpkinessauth"
    folder.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    if not enabled:
        (folder / "config.toml").write_text(
            "login_effects = {action_bar = false, particles = false, sound = false}\n"
        )
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Register with")
        packets = []
        play = bot.play

        def capture(kind, data, queue):
            packets.append((kind, data))
            play(kind, data, queue)

        bot.play = capture
        for command, response, greeting in [
            ("register test-only-123 test-only-123", "Registered and signed in", "Welcome, Tester!"),
            ("logout", "Signed out.", None),
            ("l test-only-123", "Signed in.", "Welcome back, Tester!"),
        ]:
            packets.clear()
            bot.command(command)
            expect(events, response)
            chat = next(data for kind, data in packets if kind == 125 and response in mc.component(data))
            if greeting:
                assert b"#97C19E" in chat
            else:
                assert b"/login <password>" in chat and b"#D8C092" in chat
                assert b"#85C7C1" not in chat
            # Ignore ambient sounds and particles unrelated to the greeting.
            effects = [kind for kind, data in packets
                       if kind == 90 or (kind == 49 and data.startswith(b"\x1b"))
                       or (kind == 120 and data.startswith(b"\x1e\x07"))]
            if enabled and greeting:
                assert sorted(effects) == [49, 90, 120], effects
                bar = next(data for kind, data in packets if kind == 90)
                assert mc.component(bar) == greeting
                assert bar.count(b"gray") == 2 and b"#D8C092" in bar and b"#85C7C1" not in bar
            else:
                assert not effects, effects


        def check_chat(command, text, *colors):
            packets.clear()
            bot.command(command)
            expect(events, text)
            packet = next(data for kind, data in packets if kind == 125 and mc.component(data) == text)
            assert all(color in packet for color in colors), packet
            assert b"#85C7C1" not in packet and b"#94BDDE" not in packet
            if b"#D98B8B" not in colors:
                assert b"#D98B8B" not in packet
            return packet

        for cmd, syntax in [("unregister", "/unregister <password>"),
                            ("pea 2fa disable", "/pea 2fa disable <password> <code>"),
                            ("pea changepassword old", "/pea changepassword <old> <new>")]:
            packet = check_chat(cmd, "Usage: " + syntax, b"gray", b"#D8C092")
            assert syntax.encode() in packet
        check_chat("login", "You are already signed in.", b"#D98B8B")
        console("op Tester")
        expect(logs, "operator")
        check_chat("pea info", "Usage: /pea info <player>", b"gray", b"#D8C092")
        check_chat("pea reload extra", "Usage: /pea reload", b"gray", b"#D8C092")
        check_chat("pea info Tester", "Player: Tester", b"gray", b"#D8C092")
        check_chat("pea reload", "PumpkinEssAuth configuration reloaded.", b"#97C19E")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        for enabled in (True, False):
            check(Path(tmp) / str(enabled), enabled)
    print("Login feedback and disabled effects passed")
