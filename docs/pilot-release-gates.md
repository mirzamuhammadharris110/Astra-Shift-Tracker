# Consolidated candidate release checklist
Native schema 5 adds per-employment encrypted change cursors and immutable change rows. The native-only consumer validates ordered pages, scope, state transitions, claim digests and receipt identities, then commits rows and cursor atomically. Cross-device claims are metadata, not automatically local receipts. This is not an authenticated transport implementation; call only after native code authenticates the server and enrolled scope. No renderer command, no network polling or outbox removal. HR's current source is the sole canonical authority.

The release integrity module verifies a domain-separated Ed25519 manifest with a pinned trusted key, platform, monotonic version and streamed size/SHA-256 digest. It does not install packages, provision keys or replace platform publisher signing. Unsigned engineering bundles are never called signed releases.

## Pilot gate (all mandatory)
- Repository access restricted before real employee integration; reviewed exact MBTA-derived Identity enrollment/MFA, scope and revocation, credential storage and server registration.
- Authenticated native HTTPS transport, proof binding and challenge replay defense, trusted issuer/rotation, real relay and client cursor integration.
- HR pilot capability allocation, per-object policy adapter, actual approved schedules and attendance policy, independent review/promotion and database migration/restore on isolated testing D1.
- Certified Mailbox document authorization/preview; permanent Tasks/Operations ownership/handoff; full employment role/tier policy history and Books integration if approved.
- Signed release with company-controlled keys, dependency lock and provenance, clean Windows/Linux installation/uninstall/update/rollback and graphical smoke, recovery and resource measurements.
- Explicit limited pilot participants, consent/disclosure, correction and privacy procedures, no payroll consequence until separately certified.

No live activation or main promotion. Incomplete shifts remain in the encrypted ledger; no automatic clock-out or data reset. No production credentials or employee data in repository or build logs.
