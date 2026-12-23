"""Exercise actual OP, direct and group rules with both release plugins."""
import json
import shutil
import tempfile
from pathlib import Path

from disconnect import PROJECT, connect, expect, start

NODE = "pumpkinessauth:security."


def run(root):
    data = root / "plugins/data/pumpkinessauth"
    data.mkdir(parents=True)
    for project, plugin in [(PROJECT, "auth"), (PROJECT.parent / "permissions", "perms")]:
        shutil.copy(project / f"target/wasm32-wasip3/release/pumpkin_ess_{plugin}.wasm", root / "plugins")
    config = data / "config.toml"
    settings = "[two_factor]\nenabled=true\nallow_enrollment=true\nrequire_operators=true\n"
    config.write_text(settings)
    with start(root) as (port, console, logs), connect(port) as (admin, events):
        def command(cmd, result):
            console(cmd)
            expect(logs, result)

        expect(events, "Register with")
        admin.command("register test-only-123 test-only-123")
        expect(events, "Registered and signed in")
        command("op Tester", "operator")
        admin.command("logout")
        expect(events, "Signed out")
        admin.command("login test-only-123")
        expect(events, "2FA required")
        config.write_text("[administration]\nignore_native_ops=true\n" + settings)
        command("pea reload", "configuration reloaded")
        command("pea forcelogout Tester", "already signed out")
        command("pea forcelogin Tester", "Signed in by an administrator")
        expect(events, "Signed in by an administrator")
        admin.command("pea forceunregister Tester")
        expect(events, "Confirm within 30s")
        command("pep group staff create", "Created group")
        for node in ("protected", "disableSessions"):
            command("pep group staff grant " + NODE + node, "Granted")
        with connect(port, "Sam") as (sam, other):
            expect(other, "Register with")
            sam.command("register test-only-456 test-only-456")
            expect(other, "Registered and signed in")
            command("pep add Sam staff", "Added Sam")
            admin.command("pea forcechangepassword Sam test-only-789")
            expect(events, "protected account")
        expect(logs, "Sam left")
        uid = json.loads((data / "accounts-v1.json").read_text())["Sam"]["uuid"]
        for verb in ("forceunregister", "reset2fa", "unrequire2fa", "unlock"):
            admin.command(f"pea {verb} Sam")
            expect(events, "protected account")
        command("pep deny " + uid + " " + NODE + "protected", "Denied")
        admin.command("pea unlock Sam")
        expect(events, "Account unlocked")
        with connect(port, "Sam") as (sam, other):
            expect(other, "Sign in with")
            command("pep grant Sam " + NODE + "require2fa", "Granted")
            sam.command("login test-only-456")
            expect(other, "2FA required")
            command("pea forcelogin Sam", "2FA required")
            expect(other, "2FA required")
        command("pea unlock Sam", "Account unlocked")

        with connect(port, "Alex") as (alex, other):
            expect(other, "Register with")
            command("pep grant Alex *", "Granted")
            alex.command("register test-only-789 test-only-789")
            expect(other, "2FA required")
            admin.command("pea unlock Alex")
            expect(events, "protected account")
        expect(logs, "Alex left")
        admin.command("pea unlock Alex")
        expect(events, "protected account")
        config.write_text("[administration]\nignore_native_ops=true\nignore_security_permissions=true\n" + settings)
        command("pea reload", "configuration reloaded")
        admin.command("pea unlock Alex")
        expect(events, "Account unlocked")
        with connect(port, "Alex") as (alex, other):
            expect(other, "Sign in with")
            alex.command("login test-only-789")
            expect(other, "Signed in")
            admin.command("pea unlock Alex")
            expect(events, "Account unlocked")
        expect(logs, "Alex left")
        with connect(port, "Alex") as (_, other):
            expect(other, "session was restored")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Native OP toggle, session restriction, forced enrollment and offline account protection passed")
