"""Exercise overlapping password operations on two independent Java connections."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import tempfile
from threading import Barrier
from time import monotonic

from disconnect import PROJECT, connect, expect, start


def run(root):
    directory = root / "plugins/data/pumpkinessauth"
    directory.mkdir(parents=True)
    shutil.copy(PROJECT / "target/wasm32-wasip3/release/pumpkin_ess_auth.wasm", root / "plugins")
    # Separate concurrency from the rolling rate limit.
    (directory / "config.toml").write_text("[failed_logins]\nhashes_per_second = 0\n")
    with start(root) as (port, _, _), connect(port, "Alice") as alice, connect(port, "Bob") as bob:
        for _, events in (alice, bob):
            expect(events, "Register with")

        def both(template, expected):
            ready = Barrier(2)

            def send(pair, suffix):
                client, events = pair
                ready.wait(timeout=10)
                before = monotonic()
                client.command(template.format(suffix))
                expect(events, expected)
                return round((monotonic() - before) * 1000)

            with ThreadPoolExecutor(max_workers=2) as pool:
                times = list(pool.map(send, (alice, bob), ("123", "456")))
            print(template.split()[0], "response times (ms)", times)

        both("register demo-old-{0} demo-old-{0}", "Registered and signed in")
        both("changepassword demo-old-{0} demo-new-{0}", "Password changed.")
        both("logout", "Signed out.")
        both("login demo-new-{0}", "Signed in. Welcome back!")
        both("logout", "Signed out.")
        both("login demo-old-{0}", "Login failed.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Overlapping registration, password changes and logins passed")
