"""Exercise one-time migration and confirmed, transactional startup restores."""
import json
import shutil
import tempfile
from pathlib import Path

from disconnect import PROJECT, connect, expect, start, snapshot
from security import disconnected


def run(root):
    data = root / "plugins/data/pumpkinessauth"
    data.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    backups = data / "backups"
    legacy = data / "accounts-v1.json"
    legacy.write_text("{}")
    (data / "accounts-v1.initialized").write_text("empty")
    (data / "config.toml").write_text("[backups]\nkeep=2\n")
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Register with")
        assert list(backups.glob("*-migration.json"))
        bot.command("register first-pass123 first-pass123")
        expect(events, "Registered and signed in")
        console("op Tester")
        expect(logs, "operator")
        bot.command("pea backup")
        expect(events, "Backup created")
        file = next(backups.glob("*-manual.json"))
        name = file.stem
        console("pea backup list")
        expect(logs, name)
        console(f"pea backup info {name}")
        expect(logs, "Integrity verified")
        bot.command(f"pea backup restore {name}")
        expect(events, "Only the console")
        restore = f"pea backup restore {name}"
        console(restore + " confirm")
        expect(logs, "Request the restore again")
        console(restore)
        expect(logs, "Confirm within 30s")
        console(restore + " confirm")
        expect(logs, "Restore scheduled")
        console("pea forcechangepassword Tester second-pass123")
        expect(logs, "Password")
        for _ in range(3):
            changed = snapshot(data, console, logs)
        assert file.exists() and list(backups.glob("*-auto.json"))
        assert len(list(backups.glob("*-manual.json"))) == 3
        assert legacy.read_text() == "{}"
    original = file.read_bytes()
    file.write_bytes(original[:-10])
    with start(root) as (port, _, _), connect(port) as (_, events):
        disconnected(events, "Authentication unavailable")
    assert not list(backups.glob("*-safety.json"))
    file.write_bytes(original)
    with start(root) as (port, console, logs), connect(port) as (bot, events):
        expect(events, "Sign in with")
        safety = next(backups.glob("*-safety.json"))
        assert json.loads(safety.read_text())["data"] == changed
        bot.command("login first-pass123")
        expect(events, "Signed in")
    with start(root) as (port, _, _), connect(port) as (_, events):
        expect(events, "Sign in with")
        assert len(list(backups.glob("*-safety.json"))) == 1
    (data / "auth.redb").unlink()
    with start(root) as (port, _, _), connect(port) as (_, events):
        disconnected(events, "Authentication unavailable")
    assert not (data / "auth.redb").exists()
    (data / "restore-from.txt").write_text(name)
    with start(root) as (port, _, _), connect(port) as (bot, events):
        expect(events, "Sign in with")
        bot.command("login first-pass123")
        expect(events, "Signed in")
    assert not (data / "restore-from.txt").exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Backup rotation, confirmation, corruption refusal, safety copy and startup restore passed")
