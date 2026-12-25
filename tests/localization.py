"""Exercise two simulated client languages on a temporary Pumpkin server."""
import shutil
import tempfile
from pathlib import Path

import disconnect
from disconnect import PROJECT, connect, expect, start, mc


class Client(disconnect.Client):
    def send(self, packet_id, payload=b""):
        if self.name == "Bob" and packet_id == 0 and payload.startswith(mc.string("en_us")):
            payload = mc.string("de_de") + payload[6:]
        super().send(packet_id, payload)

    def play(self, kind, data, events):
        if kind == 144:
            self.dialog = data
            events.put("form")
        super().play(kind, data, events)


def run(root):
    data = root / "plugins/data/pumpkinessauth"
    folder = data / "locales"
    folder.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    config = data / "config.toml"
    config.write_text('locale="en_US"\nuse_client_locale=true\n[colors]\nhighlight="#123456"\n')
    server = folder / "en_US.toml"
    base = '[registration]\nprompt="Server prompt"\nsuccess="Server success"\n[commands]\nversion="Version {version}"\n'
    server.write_text(base)
    other = folder / "de_DE.toml"
    other.write_text('''[registration]
prompt="Client prompt"
[dialogs.registration]
title="Custom title"
submit="Submit now"
[dialogs.labels]
password="<highlight>Custom input"
[commands]
version="Build {version}"
''')
    with start(root) as (port, console, logs), connect(port, "Alice") as (alice, a), connect(port, "Bob") as (bob, b):
        expect(a, "Server prompt")
        expect(b, "Client prompt")
        assert server.with_suffix(".toml.bak").read_text() == base
        assert "[antibot]" in server.read_text()
        for bot, events, title in [(alice, a, "Version"), (bob, b, "Build")]:
            bot.command("pea version")
            expect(events, title + " 0.18.2")
        bob.command("register")
        expect(b, "form")
        for part in [b"Custom title", b"Submit now", b"Custom input", b"#123456", b"/register"]:
            assert part in bob.dialog, part
        bob.command("register demo-only-123 demo-only-123")
        expect(b, "Server success")
        other.write_text('[commands]\nversion="Bad {wrong}"\n')
        console("pea reload")
        expect(logs, "Invalid placeholders")
        bob.command("pea version")
        expect(b, "Build 0.18.2")
        other.write_text('[commands]\nversion="Changed {version}"\n')
        console("pea reload")
        expect(logs, "configuration reloaded")
        bob.command("pea version")
        expect(b, "Changed 0.18.2")
        config.write_text('locale="en_US"\nuse_client_locale=false\n')
        console("pea reload")
        expect(logs, "configuration reloaded")
        bob.command("pea version")
        expect(b, "Version 0.18.2")


if __name__ == "__main__":
    disconnect.Client = Client
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Client selection, dialog labels, fallback, maintenance and reload passed")
