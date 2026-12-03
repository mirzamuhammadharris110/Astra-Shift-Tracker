# ASTP-03 authorization candidate (synthetic only)

This module is an independent Rust source candidate, not a deployed authentication protocol. It accepts only synthetic identifiers, never connects to a real service, and is deliberately not wired to the desktop demo. Existing test builds remain passphrase-protected and must not be used for real employees. No issuer or production private key, endpoint, employee record, or proprietary protocol is published here.

## Implemented source boundaries

- Ed25519 strict signature verification of a bounded, domain-separated lease using an independently trusted issuer key. Exact scope, audience, expected registered public key and fresh challenge binding; strict typed claims.
- Independent device proof over the lease digest and challenge. Caller must obtain/consume the challenge via an authenticated online channel; no replay store or server is implemented here.
- Short synthetic lease duration, in-memory monotonic/wall-clock comparison, immediate local invalidation on revocation, no persisted authorization across restart. Only provisional attendance recording can be admitted. Protected data, administrative activity, synchronization and payroll are denied by this candidate.
- Separate generated signing and encryption secrets. Optional Windows credential-store/Linux Secret Service adapter, separate synthetic scope namespaces and fail-closed reads. No plaintext fallback, no automatic key recreation on normal unlock. Explicit provisioning requires an exclusive enrollment lock from the integrating application. OS credential storage is not TPM attestation or proof of a physical device.
- Test-only signing fixtures use deterministic synthetic private keys; they are never used by the runtime as trusted keys.

## Build and validation

```sh
cargo test --manifest-path auth/Cargo.toml --features os-vault
cargo test --manifest-path native/Cargo.toml
```

Windows and Linux CI compile the selected platform adapters and test the local cryptographic rules and key serialization. CI does **not** validate a running OS keyring, hardware backing, service transport or graphical login. No authentication is attached to the UI. Dependencies still need a reviewed lockfile and supply-chain checks.

## Required before live integration

Private or otherwise access-restricted development workspace; verified actual Identity application registration and MFA flow; trusted key discovery/rotation; enrolled-device binding, proof challenge replay prevention and current admission on server requests; credential lifecycle and process locking; revocation propagation; genuine OS credential-vault round-trip and recovery tests. Design an explicit offline shift policy, including reconnect and revoked/expired session reconciliation. The 15-minute candidate lease limit is a conservative test choice, not a production policy. Offline attendance is not evidence of continuous work. Server authority remains solely responsible for official employment and attendance.

Rollback: the module is isolated and can be removed without altering previous desktop vaults, employee records or central infrastructure.
