"""Exercise disconnect staging on a temporary local Pumpkin Java 26.4.1 server."""

import gzip
import json
import queue
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager
from io import BytesIO
from pathlib import Path

PROJECT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(PROJECT.parent / "tools"))
import multiplayer_test as mc

DEST = (234.5, 105.0, 321.5)


class Client(mc.Bot):
    def play(self, kind, data, events):
        if kind == 74:
            buf = BytesIO(data)
            mc.read_varint(buf)
            events.put(struct.unpack(">ddd", buf.read(24)))
        elif kind == 85:  # Respawn carries the new dimension after its type ID.
            buf = BytesIO(data)
            mc.read_varint(buf)
            events.put(buf.read(mc.read_varint(buf)).decode())
        elif kind == 125:
            events.put(mc.component(data))
        super().play(kind, data, events)


def expect(events, expected):
    while True:
        try:
            event = events.get(timeout=20)
        except queue.Empty:
            raise AssertionError(f"Timed out waiting for {expected!r}") from None
        if isinstance(event, Exception):
            raise event
        if event == expected or isinstance(expected, str) and expected in str(event):
            return
        if event == DEST:
            raise AssertionError("Private position sent before authentication")


@contextmanager
def connect(port, name="Tester", *, source=None):
    with socket.create_connection((mc.HOST, port), timeout=15, source_address=source) as sock:
        bot = Client(sock, name, mc.HOST)
        events = queue.Queue()

        def read():
            try:
                bot.run(events)
            except Exception as error:
                events.put(error)

        thread = threading.Thread(target=read, daemon=True)
        thread.start()
        try:
            yield bot, events
        finally:
            sock.shutdown(socket.SHUT_RDWR)
            thread.join(timeout=5)


@contextmanager
def start(root):
    with socket.socket() as listener:
        listener.bind((mc.HOST, 0))
        port = listener.getsockname()[1]
    (root / "pumpkin.toml").write_text(mc.CONFIG.format(port=port))
    server = subprocess.Popen(
        [PROJECT.parents[1] / "pumpkin-X64-v3-Linux"], cwd=root, text=True,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
    )
    logs = queue.Queue()

    def read():
        for line in server.stdout:
            logs.put(line)
        logs.put(RuntimeError("Server exited"))

    def console(command):
        server.stdin.write(command + "\n")
        server.stdin.flush()

    threading.Thread(target=read, daemon=True).start()
    try:
        expect(logs, "Loaded pumpkinessauth")
        expect(logs, "Server is now running")
        yield port, console, logs
    finally:
        if server.poll() is None:
            console("stop")
            try:
                server.wait(timeout=20)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
                raise


def saved_spawn(root, previous=0):
    # Inspect the actual gzip file before the next join can run the fallback.
    for _ in range(100):
        files = list(root.rglob("????????-????-????-????-????????????.dat"))
        if files and files[0].stat().st_mtime_ns > previous:
            try:
                raw = gzip.decompress(files[0].read_bytes())
                if raw:
                    break
            except (EOFError, OSError):
                pass
        time.sleep(.05)
    else:
        raise AssertionError("Missing player save")
    pos = raw.split(b"\x09\x00\x03Pos\x06\x00\x00\x00\x03", 1)[1]
    spawn = struct.unpack(">ddd", pos[:24])
    assert spawn != DEST
    inventory = raw.split(b"\x09\x00\x09Inventory", 1)[1]
    assert int.from_bytes(inventory[1:5], "big") == 0
    stored = raw.split(b"pumpkinessauth", 1)[1]
    point = stored.split(b"\x08\x00\x06return", 1)[1]
    size = int.from_bytes(point[:2], "big")
    point = json.loads(point[2:2 + size])
    assert tuple(point["position"]) == DEST
    assert point["world"] and point["dimension"] == "minecraft:overworld", point
    assert b"slot0" in stored and b"slot39" in stored
    return spawn, files[0].stat().st_mtime_ns


def run(root):
    (root / "plugins").mkdir()
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    with start(root) as (port, console, logs):
        with connect(port) as (bot, events):
            expect(events, "Register with")
            bot.command("register test-only-123 test-only-123")
            expect(events, "Registered and signed in")
            console("tp Tester 234 105 321")
            expect(events, DEST)
            console("give Tester diamond 7")
            console("item replace entity Tester armor.head with diamond_helmet")
            expect(logs, "Diamond Helmet")
        expect(logs, "Tester left the game")
        spawn, stamp = saved_spawn(root)
    with start(root) as (port, console, logs):
        with connect(port) as (_, events):
            expect(events, spawn)
            expect(events, "Sign in with")
        expect(logs, "Tester left the game")
        current_spawn, stamp = saved_spawn(root, stamp)
        assert current_spawn == spawn
        with connect(port) as (bot, events):
            expect(events, spawn)
            expect(events, "Sign in with")
            # A server-side move while locked must not change the return dimension.
            console("execute in minecraft:the_nether run tp Tester 14 100 20")
            expect(events, "minecraft:the_nether")
            expect(events, (14.5, 100.0, 20.5))
            # A reward given into a slot reserved for a saved stack must survive.
            console("give Tester emerald 3")
            console("clear Tester emerald 0")
            expect(logs, "Found 3 matching")
            bot.command("login test-only-123")
            expect(events, "minecraft:overworld")
            expect(events, DEST)
            expect(events, "Signed in.")
            for item, count in [("diamond", 7), ("diamond_helmet", 1), ("emerald", 3)]:
                console(f"clear Tester {item} 0")
                expect(logs, f"Found {count} matching")
        expect(logs, "Tester left the game")
        current_spawn, stamp = saved_spawn(root, stamp)
        assert current_spawn == spawn
        with connect(port) as (_, events):
            expect(events, DEST)
            expect(events, "session was restored")
        expect(logs, "Tester left the game")
        current_spawn, stamp = saved_spawn(root, stamp)
        assert current_spawn == spawn


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Disconnect, restart, password and session restoration passed")


def snapshot(directory, console, logs):
    """Read a verified logical export while the server owns the database."""
    console("pea backup")
    expect(logs, "Backup created")
    latest = max((directory / "backups").glob("*-manual.json"))
    return json.loads(latest.read_text())["data"]
