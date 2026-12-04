# Astra Shift Tracker
Engineering release candidate v0.5.0 on development/astp-04-sync. Native encrypted local synthetic workspace, attendance and history, assignments, HR notices, schedules, career revisions, reports, engagement, document references, reconciliation diagnostics and a local management laboratory. The application has no live service connections and is not suitable for employee or payroll use.

See docs/pilot-workspace.md and the prior architecture documents. Run npm test and cargo test --manifest-path native/Cargo.toml. Use the native build workflow for Windows/Linux and the installer workflow for unsigned engineering bundles. Never add secrets, real employee records or private integration configuration to this public repository.

Additional native change-page persistence and release-integrity verification source: docs/pilot-release-gates.md. Live services and publisher-signed installers remain blocked until their acceptance gates pass.
