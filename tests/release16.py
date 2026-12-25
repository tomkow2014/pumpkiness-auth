"""Check AuthMe migration, config recovery and registration policy on Pumpkin."""
import hashlib
from pathlib import Path
import shutil
import tempfile

from disconnect import PROJECT, connect, expect, snapshot, start
from security import disconnected


def fixture(name="Alice"):
    def sha(value):
        return hashlib.sha256(value.encode()).hexdigest()
    return f'{name},$SHA$demoSalt${sha(sha("demo-only-123") + "demoSalt")}\n'


def run(root):
    data = root / "plugins/data/pumpkinessauth"
    data.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = data / "config.toml"
    config.write_text("[registration]\nenabled=false\n")
    source = data / "authme.csv"
    with start(root) as (port, console, logs):
        def command(args, text):
            console("pea " + args)
            expect(logs, text)

        prefix = "import authme authme.csv"
        source.write_text(fixture() + fixture("alice"))
        command(prefix, "Duplicate or existing")
        source.write_text("nickname,hash\n" + fixture())
        command(prefix, "Preview: 1")
        source.write_text(fixture("Sam"))
        command(prefix + " confirm", "Preview this file again")
        assert not snapshot(data, console, logs)["accounts"]
        source.write_text("nickname,hash\n" + fixture())
        command(prefix, "Preview: 1")
        command(prefix + " confirm", "Imported 1 AuthMe")
        command(prefix, "Duplicate or existing")
        with connect(port, "Visitor") as (_, events):
            disconnected(events, "Registration is closed")
        with connect(port, "Alice") as (bot, events):
            expect(events, "Sign in with")
            bot.command("pea version")
            expect(events, "PumpkinEssAuth v0.18.1")
            bot.command("login demo-only-123")
            expect(events, "Signed in. Welcome back!")
            row = snapshot(data, console, logs)["accounts"]["Alice"]
            assert "imported" not in row and row["uuid"] and any(row["hash"])
            command("forceregister Staff demo-only-123", "Account registered")
        print("Preview, atomic import, scrypt upgrade and closed registration passed")
    config.write_text("[registration]\nenabled=treu\n")
    with start(root) as (port, console, logs):
        console("pea stats")
        expect(logs, "Using config.last-good.toml")
        assert "treu" in config.read_text()
        with connect(port, "Visitor") as (_, events):
            disconnected(events, "Registration is closed")
        with connect(port, "Alice") as (alice, events):
            expect(events, "Sign in with")
            alice.command("login demo-only-123")
            expect(events, "Signed in. Welcome back!")
            config.write_text("[ip_limits]\nregistrations=1\nregistration_window_hours=24\n")
            console("pea reload")
            expect(logs, "configuration reloaded")
            with connect(port, "Sam") as (sam, other):
                expect(other, "Register with")
                expect(logs, "Multiple players share a loopback")
                sam.command("register demo-only-123 demo-only-123")
                expect(other, "Registered and signed in")
            with connect(port, "Visitor") as (bot, other):
                expect(other, "Register with")
                bot.command("register demo-only-123 demo-only-123")
                expect(other, "Registration limit reached")
    print("Config recovery, persisted login, proxy warning and IP limit passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
