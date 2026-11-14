# ADR 0019: Signing and distribution

- Status: **accepted**. The owner chose to wire signing into CI through secrets and to buy the Windows certificate and the Apple Developer account themselves; until then the installers stay unsigned. 2026-11-14.
- Date: 2026-11-14
- Decided by: project owner
- Evidence: roadmap M13; `.github/workflows/installers.yml`; `scripts/build-installer.ps1` and `.sh`.

## Context

- **Warnings:** unsigned Windows installers meet SmartScreen warnings, and an unsigned, un-notarised macOS app is blocked by Gatekeeper until the user allows it in System Settings.
- **Only the owner can buy what signing needs:** an Authenticode certificate for Windows, and an Apple Developer account with a Developer ID Application certificate.

## Decision

1. **Signing is wired in and off by default.** Each step runs only when its secrets exist, and a build without them is exactly the unsigned build of today.
2. **Windows (Authenticode):**
   - **Secrets:** `WINDOWS_CERT_PFX_BASE64` (the `.pfx`, base64) and `WINDOWS_CERT_PASSWORD`.
   - **CI:** writes the `.pfx` to the runner's temp folder and sets `WINDOWS_SIGN_PFX` and `WINDOWS_SIGN_PASSWORD`.
   - **The build script** signs `atomacode.exe` before Inno Setup packages it, then the setup, with `signtool sign /fd sha256` and an RFC 3161 timestamp (`http://timestamp.digicert.com`).
   - **luau-lsp:** the bundled `luau-lsp.exe` is a third party's binary and is left as its authors ship it.
3. **macOS (Developer ID and notarisation):**
   - **Secrets:** `MACOS_CERT_P12_BASE64` and `MACOS_CERT_PASSWORD` (the Developer ID Application certificate), `MACOS_SIGN_IDENTITY` (its name, `Developer ID Application: …`), and for notarisation `APPLE_ID`, `APPLE_TEAM_ID` and `APPLE_APP_PASSWORD`, an app-specific password.
   - **CI:** imports the certificate into a temporary keychain.
   - **Signing:** the build script signs the nested `luau-lsp`, `atomacode` and the app bundle with the hardened runtime and a timestamp, verifies the app, builds the `.dmg` and signs it.
   - **Notarisation:** when the Apple credentials are present, it submits the `.dmg` with `notarytool --wait` and staples the ticket.
4. **Linux:** the `.deb` is not signed; apt repositories sign their own metadata, and none is planned for v1.
5. **No auto-update in v1** (roadmap). Releases are the GitHub release of a `v*` tag, with the three installers attached, as today.

## Consequences

- **Not tested:** nothing has been signed yet, since there are no certificates. The first run with the secrets is the test, and a failure there fails the build, by design.
- **Cost:** notarisation adds minutes to the macOS job while Apple scans the `.dmg`.
- **Third-party notices:** `scripts/third-party-notices.ps1` writes `installer/third-party/rust-crates.txt`, every crate compiled into the binary with its licence and texts. It must be run again whenever a dependency changes.
