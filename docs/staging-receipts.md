# ASTP-04C/D | Generic native staging receipt verifier

Independent candidate, synthetic tests only. No production service address, signing keys or internal configuration are in this repository. The verifier accepts only a signed staging receipt, bound to the exact immutable request bytes, expected scope digest, ordered event IDs, claim ID, independently trusted issuer key and key ID. Strict payload parsing, signature verification, domain separation and clock sanity checks reject substitution and unsupported approval states. It cannot accept official attendance or payroll decisions. The receipt does not attest that a device was trusted or an employee worked.

This is a reusable native verification module, not yet connected to the desktop UI or local database. No records are removed from the outbox or marked centrally received by this candidate. The final authenticated request builder, trusted issuer discovery/rotation, scoped transport, durable receipt transaction, incremental downloads and review-state reconciliation remain open. Do not use real HR credentials or employee records in public builds. The test issuer seed is synthetic and never a runtime trust anchor.

Run cargo test --manifest-path auth/Cargo.toml --features os-vault. CI runs native and auth regressions on Windows and Linux. Cross-repository live integration and OS-keyring execution are not certified.
