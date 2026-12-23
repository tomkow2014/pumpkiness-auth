"""Run the real Auth provider and PumpkinEss consumer on a disposable Java server."""
from pathlib import Path
import tempfile
import shutil
import time
import disconnect
from two_factor import Client, code
from disconnect import PROJECT, start, connect, expect


def messages(events):
    time.sleep(.65)
    with events.mutex:
        return [str(x) for x in events.queue if isinstance(x, str)]


def run(root):
    data = root / "plugins/data/pumpkiness"
    data.mkdir(parents=True)
    for path, name in [(PROJECT, "pumpkin_ess_auth"), (PROJECT.parent / "essentials", "pumpkin_ess")]:
        shutil.copy(path / f"target/wasm32-wasip3/release/{name}.wasm", root / "plugins")
    cfg = data / "config.toml"
    cfg.write_text("[announcements]\nenabled=true\n[integrations.auth]\nenabled=true\n")
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Register with")
        assert not any("Welcome" in line for line in messages(events))
        bot.command("register test-only-123 test-only-123")
        expect(events, "Registered and signed in")
        expect(events, "Use /rules")
        expect(events, "Welcome Tester")
        console("op Tester")
        expect(logs, "operator")
        with connect(port, "Sam") as (other, lines):
            expect(lines, "Register with")
            bot.command("list")
            expect(events, "Players online: 1")
            bot.command("pay Sam 1")
            expect(events, "no longer online")
            bot.command("tpa Sam")
            expect(events, "No other players")
        assert not any("Sam" in line for line in messages(events))
        with connect(port, "Sam") as (other, lines):
            expect(lines, "Register with")
            other.command("register test-only-456 test-only-456")
            expect(events, "Welcome Sam")
            bot.command("ls")
            expect(events, "Players online: 2")
            bot.command("pay Sam 1")
            expect(events, "Paid")
            other.command("logout")
            expect(lines, "Signed out")
            bot.command("ls")
            expect(events, "Players online: 1")
            other.command("login test-only-456")
            expect(lines, "Signed in.")
            assert not any("Welcome Sam" in line for line in messages(events))
        expect(events, "Sam left")
        with connect(port, "Sam") as (_, lines):
            expect(lines, "session was restored")
            expect(events, "Sam joined")
        expect(events, "Sam left")

        auth = data.parent / "pumpkinessauth/config.toml"
        auth.write_text("[two_factor]\nenabled=true\nallow_enrollment=true\nrequire_all=true\n")
        console("pea reload")
        expect(logs, "PumpkinEssAuth configuration reloaded")
        with connect(port, "Alex") as (other, lines):
            expect(lines, "Register with")
            other.command("register test-only-789 test-only-789")
            expect(lines, "2FA required")
            bot.command("ls")
            expect(events, "Players online: 1")
            other.command("pea 2fa enable test-only-789")
            expect(lines, "/pea 2fa confirm")
            assert not any("Welcome Alex" in line for line in messages(events))
            other.command("pea 2fa confirm " + code(other.secret, int(time.time()) // 30))
            expect(events, "Welcome Alex")
            bot.command("ls")
            expect(events, "Players online: 2")
        expect(events, "Alex left")
        auth.write_text('[api]\nallowed_plugins = []\n')
        console("pea reload")
        expect(logs, "PumpkinEssAuth configuration reloaded")
        with connect(port, "Waiting") as (_, lines):
            expect(lines, "Register with")
            expect(logs, "PumpkinEss auth integration")
            expect(lines, "Use /rules")
            expect(lines, "Welcome Waiting")
            expect(events, "Welcome Waiting")
            bot.command("ls")
            expect(events, "Players online: 2")
            # Only reload the provider. PumpkinEss must retry even after draining pending joins.
            auth.write_text("[api]\nenabled = true\n")
            console("pea reload")
            expect(logs, "PumpkinEssAuth configuration reloaded")
            expect(logs, "PumpkinEss auth integration resumed")
            assert not any("Use /rules" in line or "Welcome Waiting" in line for line in messages(lines))
            bot.command("ls")
            expect(events, "Players online: 1")
        cfg.write_text("[integrations.auth]\nenabled=false\n")
        console("pess reload")
        expect(logs, "PumpkinEss configuration reloaded")
        with connect(port, "Independent") as (_, lines):
            expect(lines, "Use /rules")


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Deferred join, list, teleport requests, logout and restored sessions passed")
