# Foundation boundary

## Implemented

A pure local shift-event reducer and elapsed-time preview; shift and break transitions, replay, duplicate-event protection, temporal checks and acknowledgement partitioning. All elapsed time is computed from integer UTC milliseconds. For this reference engine only, every recorded break is excluded from net time. No official pay rules, schedules, timezone allocation or working-day attribution are implied.

The reducer works on one synthetic ledger at a time. `partitionOutbox` takes the complete ledger and a set of already-authenticated receipts. Its result does not delete ledger entries; the caller would retain history and durably persist acknowledgement status. It cannot authenticate the sender or establish whether a server committed anything. Rejected or review-required records remain pending and require explicit disposition. Do not treat receipt presence as proof of approval.

## Required before pilot

- Establish authoritative HR and identity integration contracts in an appropriately restricted workspace. Reuse the existing authoritative workforce domain, do not create parallel employment records.
- Build a native client with OS-protected keys and encrypted durable storage; record event and outbox in the same transaction. No real records are allowed in this prototype. The pure reference engine is not durable storage.
- Add server-side current authorization, device/session restrictions, scoped idempotency, authenticated canonical acknowledgements, conflict review, bounded synchronization and recoverable backups.
- Distinguish device-recorded times from server acceptance and official attendance. A local clock is not trusted evidence of work; offline claims require explicit policy and reconciliation. Handle overnight schedules, paid/unpaid breaks, clock changes and multiple devices before certification.
- Build the employee and management interfaces, resource governor, signed installers and update/rollback path. Keep personal data out of build artifacts and test logs.
- Run source, native platform, security, recovery, live integration and pilot acceptance gates before real employee use. No payroll consequences before independent approval.

## Scope

This branch contains no live API calls, no real HR data, no authentication bypass, no production credentials, no runtime cloud configuration, no installer and no deployment. CI is a source-test matrix, not native build certification.
