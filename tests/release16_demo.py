"""From plugin-dev run python3 auth/tests/release16_demo.py artifacts/FRESH."""
import argparse
import sys
from pathlib import Path

from release16 import PROJECT, fixture
import client_demo as demo

original_server = demo.server
original_scenario = demo.scenario


def server(stack, root, out, args):
    port, proc = original_server(stack, root, out, args)
    data = root / "plugins/data/pumpkinessauth"
    (data / "demo.csv").write_text("nickname,hash\n" + fixture())
    log = out / "server.log"

    def console(command, result):
        before = log.stat().st_size
        proc.stdin.write((command + "\n").encode())
        proc.stdin.flush()
        demo.wait_for(proc, lambda: result in log.read_bytes()[before:].decode(errors="replace"), result, 12)

    console("pea import authme demo.csv", "Preview: 1")
    console("pea import authme demo.csv confirm", "Imported 1 AuthMe")

    def play(players, output, steps):
        batch = []
        for step in steps:
            if "stage" in step:
                original_scenario(players, output, batch)
                batch = []
                console("tp Alice 0.5 200 0.5 0 0", "Teleported Alice")
                console("tp Bob 0.5 200 4.5 180 0", "Teleported Bob")
            elif "registration" in step:
                original_scenario(players, output, batch)
                batch = []
                enabled = str(step["registration"]).lower()
                (data / "config.toml").write_text(f"[registration]\nenabled={enabled}\n")
                console("pea reload", "configuration reloaded")
            else:
                batch.append(step)
        original_scenario(players, output, batch)

    demo.scenario = play
    return port, proc


if __name__ == "__main__":
    demo.server = server
    demo.run(argparse.Namespace(
        output=Path(sys.argv[1]), poly=demo.POLY, config=None, auth_config=None, solo=False,
        plugin=PROJECT.parent / "essentials/target/wasm32-wasip3/release/pumpkin_ess.wasm",
        auth=PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm",
        scenario=Path(__file__).with_name("release16.json"),
    ))
