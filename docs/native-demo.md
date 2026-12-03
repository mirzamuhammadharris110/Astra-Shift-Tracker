# ASTP-02 native candidate (synthetic only)

This branch adds a Tauri 2 shell, generic Rust/SQLCipher ledger and a local prototype outbox. A user-supplied **demo** passphrase unlocks a separately named encrypted database. It is not Astra sign-in; there is no identity, device registration, real employee data, production encryption key lifecycle, or network service. Do not enter an organizational password. No server acknowledgements are accepted and nothing is marked synchronized.

All attendance actions are transactional: event and pending outbox row are committed together. The current shift is reconstructed by replay when reopening. Invalid transitions and conflicting event IDs are rejected. Wrong keys and unknown schema versions fail rather than reset. The UI calculates its displayed timer without periodic database queries. All demo breaks are excluded from net time; this is not an official pay policy.

## Build (development only)

Install Rust stable, Python 3 and Tauri 2 platform prerequisites, then run:
```sh
npm test
cargo test --manifest-path native/Cargo.toml
python desktop/generate-icons.py
cargo build --manifest-path desktop/src-tauri/Cargo.toml --release
```

The native build workflow attempts Windows and Linux binaries. Successful builds are unsigned engineering artifacts, not installers, and no signing or deployment is configured. Cargo dependency resolution is not yet locked and must be pinned/reviewed before certification.

## Acceptance gates still open

- Native CI tests must complete. Tests exercise close/reopen recovery, encrypted file header, wrong key, transactional rollback, duplicate IDs, invalid transitions, schema rejection, and missing outbox detection. Abrupt power-loss, concurrent processes and graphical smoke tests are not yet certified.
- Replace the temporary demo key prompt with device/session-scoped OS key protection, key rotation and recovery; authenticated per-user storage and offline access policy.
- Production ledger must use incremental checkpoints, bounded historical queries, canonical employment identity and scoped server-signed receipts. This demo deliberately replays at most 50,000 events on actions; it does not scale as a general workforce engine.
- Add device-bound authentication, server integration, official policy calculations, clock-tamper reconciliation, paid/unpaid breaks, actual assignments and notices, documents, management, signed updates and restore testing.
- Never store real employee data or internal service contracts in this public repository. The native shell cannot connect to services. No live attendance or payroll use.

Rollback: discard the candidate branch/build, leaving foundation and any real HR system untouched. Keep synthetic databases separate; never reset them automatically on failed unlock.
