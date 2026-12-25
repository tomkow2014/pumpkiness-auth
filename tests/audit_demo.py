"""From plugin-dev run python3 auth/tests/audit_demo.py artifacts/FRESH."""
import argparse
import sys
from pathlib import Path

from disconnect import PROJECT
import client_demo as demo

original_server = demo.server
original_scenario = demo.scenario


def server(stack, root, out, args):
    port, proc = original_server(stack, root, out, args)
    log = out / "server.log"

    def console(command, result):
        before = log.stat().st_size
        proc.stdin.write((command + "\n").encode())
        proc.stdin.flush()
        demo.wait_for(proc, lambda: result in log.read_bytes()[before:].decode(errors="replace"), result, 12)

    def play(players, output, steps):
        original_scenario(players, output, steps[:2])
        console("op Alice", "operator")
        console("pea unlock Alice", "Account unlocked")
        original_scenario(players, output, steps[2:])

    demo.scenario = play
    return port, proc


if __name__ == "__main__":
    demo.KEYS["slash"] = 47
    demo.server = server
    demo.run(argparse.Namespace(
        output=Path(sys.argv[1]), poly=demo.POLY, config=None, auth_config=None, solo=True,
        plugin=PROJECT.parent / "essentials/target/wasm32-wasip3/release/pumpkin_ess.wasm",
        auth=PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm",
        scenario=Path(__file__).with_name("audit.json"),
    ))
