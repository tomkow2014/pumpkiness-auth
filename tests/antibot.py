"""Check connection admission and attack controls on a disposable Pumpkin server."""
import shutil
import tempfile
import tomllib
from pathlib import Path

from disconnect import PROJECT, connect, expect, start
from security import disconnected


def run(root):
    data = root / "plugins/data/pumpkinessauth"
    data.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = data / "config.toml"
    config.write_text("""[ip_limits]
unauthenticated = 1
logged_in = 2
[antibot]
enabled = false  # Keep this comment
activation_threshold = 3
window_seconds = 30
duration_seconds = 60
""")
    with start(root) as (port, console, logs):
        def command(args, result):
            console("pea " + args)
            expect(logs, result)

        def reject(name, reason):
            with connect(port, name) as (_, events):
                disconnected(events, reason)

        with connect(port, "Sam") as (sam, events):
            expect(events, "Register with")
            sam.command("register test-only-456 test-only-456")
            expect(events, "Registered and signed in")
        expect(logs, "Sam left")
        with connect(port) as (admin, staff):
            expect(staff, "Register with")
            reject("Third", "Too many players waiting")
            with connect(port, "Sam") as (_, events):
                expect(events, "session was restored")
                admin.command("register test-only-123 test-only-123")
                expect(staff, "Registered and signed in")
            expect(logs, "Sam left")
            admin.command("pea antibot enable")
            expect(staff, "have permission")
            console("op Tester")
            expect(logs, "operator")
            admin.command("pea antibot enable")
            expect(staff, "Automatic protection enabled")
            assert tomllib.loads(config.read_text())["antibot"]["enabled"]
            assert "# Keep this comment" in config.read_text()
            print("Shared IP, resumed session and permissions passed")
            with connect(port, "Waiting") as (waiting, events):
                expect(events, "Register with")
                reject("Second", "Too many players waiting")
                reject("Third", "Registration is temporarily closed")
                expect(staff, "Attack mode started (automatic)")
                command("audit", "Automatic attack mode started")
                waiting.command("register test-only-456 test-only-456")
                expect(events, "Registration is temporarily closed")
                command("antibot disable", "/pea antibot attack stop")
                assert not tomllib.loads(config.read_text())["antibot"]["enabled"]
                command("reload", "configuration reloaded")
                command("antibot", "Attack mode: active (automatic")
                reject("Newcomer", "Registration is temporarily closed")
                with connect(port, "Sam") as (_, other):
                    expect(other, "session was restored")
                command("antibot attack stop", "Attack mode stopped")
                expect(staff, "Attack mode ended")
                waiting.command("register test-only-456 test-only-456")
                expect(events, "Registered and signed in")
            print("Automatic protection, existing accounts, reload and stop passed")
            command("antibot attack start 2", "Attack mode started for 2s")
            reject("Newcomer", "Registration is temporarily closed")
            expect(staff, "Attack mode ended")
            command("antibot", "Attack mode: inactive")
            config.write_text(config.read_text() + """
[connection_limits]
enabled = true
connections_per_ip = 1
window_seconds = 30
block_seconds = 30
""")
            command("reload", "configuration reloaded")
            with connect(port, "First") as (_, events):
                expect(events, "Register with")
            expect(logs, "First left")
            reject("Second", "Too many connection attempts")
            command("reload", "configuration reloaded")
            command("antibot", "Blocked IPs: 1")
            reject("Third", "Too many connection attempts")
            command("antibot unblock 127.0.0.1", "Connection block removed")
            with connect(port, "Third") as (_, events):
                expect(events, "Register with")
            expect(logs, "Third left")
            print("Manual timer, connection blocks and unblock passed")
            command("forceregister Alex test-only-789", "Account registered")
            command("antibot enable", "Automatic protection enabled")
            for i in range(2, 4):
                with connect(port, f"Guest{i}", source=(f"127.0.0.{i}", 0)) as (_, events):
                    expect(events, "Register with")
                expect(logs, f"Guest{i} left")
            with connect(port, "Guest4", source=("127.0.0.4", 0)) as (_, events):
                disconnected(events, "Registration is temporarily closed")
            expect(staff, "Attack mode started (automatic)")
            with connect(port, "Alex", source=("127.0.0.5", 0)) as (alex, events):
                expect(events, "Sign in with")
                alex.command("login test-only-789")
                expect(events, "Signed in. Welcome back!")
            print("Distributed spike and password login during attack mode passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
