# Testing PumpkinEssAuth

[Build from source](README.md#build-from-source), then run `cargo test --locked --release`.

## Integration tests and benchmarks

These tests use Python 3.11+ and the local plugin-dev workspace. They expect
`../tools/multiplayer_test.py` and `../../pumpkin-X64-v3-Linux` relative to this repository.
The Rust tests and release build work without those files.

After building, run `python3 -B tests/disconnect.py` from the auth directory
in this workspace. It uses the shared Java bot and a temporary loopback
server. It inspects saved player NBT before reconnecting, restarts the
server and checks password and session restoration, including a dimension
change and an inventory slot conflict while waiting for login.

Run `python3 -B tests/migration.py /path/to/0.12.10.wasm` to test upgrading a disposable enrolled account.

Run `python3 -B tests/integration.py` with a sibling PumpkinEss release build to exercise both plugins together.

Run `cargo test --release audit_query_benchmark -- --ignored --nocapture` for a native benchmark of 10,000 synthetic audit events.

Run `cargo test --release password_lock_benchmark -- --ignored --nocapture`
to sample state lock availability during native registration and password changes.

Run `python3 -B tests/hashing.py` for overlapping registration, password changes and sign-ins on two Java connections. The reported times include the server and network.

Run `python3 -B tests/audit.py` to check audit permissions, persistence, filtering and privacy.

Run `python3 -B tests/backups.py` for rotation, restore confirmation, corruption handling and offline recovery.

Run `python3 -B tests/permissions.py` with a sibling PumpkinEssPerms release build to verify security grants and offline protection.

Run `python3 -B tests/security.py` to exercise password rules, persisted
lockouts and missing-database refusal on a disposable Java server.

Run `python3 -B tests/release16.py` for migration, recovery and registration
limits. From plugin-dev, run `python3 auth/tests/release16_demo.py artifacts/FRESH`
with an unused directory to record a two-client demonstration.

Run `python3 -B tests/captcha.py` for challenge admission, Java dialog and
chat prompts, restored sessions, timeout and configuration reloads.

Run `python3 -B tests/antibot.py` on Linux for shared IPs, separate loopback
addresses, session restoration, temporary blocks, attack controls and reloads.

Run `python3 -B tests/administration.py` for countdown packets, locale selection,
admin commands, deletion and restart. `tests/pea.py` checks permissions and aliases.

Run `python3 -B tests/two_factor.py` to test enrollment, code verification,
recovery, replay protection and administrative reset on a disposable server.

Run `uv run --with zxing-cpp --with pillow python -B tests/dialogs.py` to
exercise the Java dialog packets, decode the QR image independently and
verify preview cleanup, stale submissions, cancellation and recovery.
