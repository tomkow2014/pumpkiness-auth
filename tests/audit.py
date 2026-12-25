"""Check audit privacy, permission boundaries and persistence on disposable Pumpkin."""
from pathlib import Path
import shutil
import tempfile
from disconnect import PROJECT, start, connect, expect


def run(root):
    data = root / "plugins/data/pumpkinessauth"
    data.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = data / "config.toml"
    secret = "test-only-953"
    with start(root) as (port, console, logs), connect(port) as (client, events):
        expect(events, "Register with")
        client.command(f"register {secret} {secret}")
        expect(events, "Registered and signed in")
        for cmd in ["history Tester", "audit"]:
            client.command("pea " + cmd)
            expect(events, "have permission")
        console("op Tester")
        expect(logs, "operator")
        client.command("pea info Tester")
        expect(events, "[History]")
        console("pea forceregister Alex test-only-987")
        expect(logs, "Account registered")
        client.command("pea unlock Alex")
        expect(events, "Account unlocked")
        client.command("pea audit Tester")
        expect(events, "Alex · Account unlocked · by Tester")
        client.command("pea history Alex")
        expect(events, "Account history Alex")
        expect(events, "Account unlocked · by Tester")
        expect(events, "Admin registration · by Console")
        console("pea forceunregister Alex")
        expect(logs, "Confirm within")
        console("pea forceunregister Alex confirm")
        expect(logs, "Account deleted")
        console("pea audit 0")
        expect(logs, "Usage: /pea audit")
        console("pea history Tester")
        expect(logs, "Registered")
    raw = (data / "audit.redb").read_bytes()
    assert all(word not in raw for word in [secret.encode(), b"test-only-987", b"127.0.0.1"])
    with start(root) as (_, console, logs):
        console("pea history Alex")
        expect(logs, "Admin deletion")
        expect(logs, "Admin registration")
        config.write_text("[audit]\nenabled=false\n")
        console("pea reload")
        expect(logs, "configuration reloaded")
        console("pea audit")
        expect(logs, "Audit logging is disabled")
        config.write_text("[audit]\nmax_entries=1\n")
        console("pea reload")
        expect(logs, "configuration reloaded")
        console("pea history Tester")
        expect(logs, "No events on this page")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Audit access, filters, retention, restart and privacy passed")
