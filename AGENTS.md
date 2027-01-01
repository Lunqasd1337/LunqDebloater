# AGENTS.md

Engineering instructions and hard invariants for AI coding agents working in **`LunqDebloater`**.

## Workspace Layout

- `Cargo.toml` — Cargo workspace root (`resolver = "2"`, shared `[workspace.dependencies]`).
- `crates/lunq-debloater-core/` — Core library (`std` sync default, optional `--features tokio` exposing `AsyncUwpEngine`).
  - `src/native/` — `#[cfg(windows)]` native WinRT/Win32 implementations (`windows = "0.58"`).
  - `src/guard/` — `GuardPolicy`, `rules_26h2.rs`, `dep_graph.rs`.
  - `tests/core_tests.rs` — Mock-based integration tests.
  - `examples/scan_demo.rs` — Read-only live scan example.
- `crates/lunq-debloater-cli/` — `lunq-debloater.exe` CLI binary (`clap` v4, `comfy-table`, `indicatif`, `inquire`, `ctrlc`, `tracing-subscriber`).
- Planned: `crates/lunq-debloater-ui/` (must depend only on `lunq-debloater-core` without leaking UI code into core).

## Non-Negotiable Invariants

1. **NEVER call WinRT `PackageManager` while impersonating `TrustedInstaller`.**  
   `PrivilegeProvider::run_as_trusted_installer` must wrap only `AppxAllUserStore` registry operations inside an RAII `ImpersonationGuard` that unconditionally calls `RevertToSelf()` before returning.
2. **NEVER directly modify `StateRepository-Machine.srd`.**  
   Use only documented WinRT `PackageManager`, `AppxAllUserStore\{Deprovisioned, EndOfLife}`, and lazy `dismapi.dll` APIs.
3. **Route all WinRT/COM and impersonation calls through `ComWorker` (`COINIT_MULTITHREADED`).**  
   Do not execute `PackageManager` or `ImpersonateLoggedOnUser` on caller UI `STA` threads or `tokio` worker pool threads.
4. **Preserve packed FFI structs in `native/restore_point.rs`.**  
   `RestorePointInfoW` and `StateMgrStatus` MUST remain `#[repr(C, packed(1))]` to match `SrRestorePtApi.h`. Always copy fields into local variables before taking references (avoids `E0793` UB).
5. **Handle per-package WinRT failures gracefully during enumeration.**  
   `Package::InstalledPath()` and `Package::Logo()` fail on some stub/framework/resource packages — treat errors as `None`; never abort the whole scan for one package.
6. **Keep `lunq-debloater-core` runtime-agnostic.**  
   All `tokio` imports must stay gated behind `#[cfg(feature = "tokio")]`.
7. **Keep `lunq-debloater-cli` stream-clean and `asInvoker`.**
   - Do **not** embed a `requireAdministrator` manifest in the CLI binary.
   - Write structured data (`table` / `json`) **strictly to `stdout`**.
   - Write logs (`tracing_subscriber`) and progress bars (`indicatif`) **strictly to `stderr`**.
   - Preserve semantic exit codes (`0` Ok, `1` Error, `2` PartialFailure, `3` ElevationRequired, `4` AllBlocked, `130` Cancelled).
8. **Respect `windows = "0.58"` quirks.**
   - `RemovalOptions::DeferRemovalWhenPackagesAreInUse` is missing from `windows 0.58.0` WinMD bindings — keep `const DEFER_REMOVAL_WHEN_PACKAGES_ARE_IN_USE: RemovalOptions = RemovalOptions(8192);` in `native/winrt_pm.rs`.
   - Keep `Feature = "System"` enabled on `windows` for `PackageId::Architecture()`.
   - Non-elevated enumeration uses `FindPackagesByUserSecurityId(&HSTRING::new())`.

## Build, Lint & Test Commands

In **Developer PowerShell for VS**:
```powershell
cargo test --workspace
cargo clippy -p lunq-debloater-core --all-targets --features tokio -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p lunq-debloater-cli
```

In a plain PowerShell shell (MSVC not yet on `PATH`):
```powershell
cmd.exe /c 'call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" >nul && cargo clippy -p lunq-debloater-core --all-targets --features tokio --offline -- -D warnings && cargo clippy --workspace --all-targets --offline -- -D warnings && cargo test --workspace --offline'
```

Notes for Windows PowerShell 5.1:
- Do not use `&&` / `||` directly in PowerShell 5.1 (use `;` or invoke `cmd.exe /c`).
- Add `--offline` when network access is restricted after `cargo fetch`.

## Verification Safety Rule

- **NEVER run destructive live commands** (`lunq-debloater remove` without `--dry-run`, `restore`, or `anti-resurrection apply/revert`) against the host OS during automated verification.
- Safe automated checks:
  - `cargo test --workspace` (uses `BackendSet` mocks only).
  - Read-only CLI commands: `--help`, `preflight`, `scan`, `presets list/show`, and `remove ... --dry-run`.
- If a test requires mutating real packages or `HKLM`, instruct the user to run it in **Windows Sandbox** or a **Hyper-V VM snapshot**.

## Documentation Sync

When modifying CLI flags, built-in presets, `CRITICAL_PACKAGE_PREFIXES`, or public `lunq-debloater-core` APIs, update:
- `README.md` and `README.ru.md` (keep both mirrored 1:1)
- `CHANGELOG.md` (under `[Unreleased]`)
- `docs/ARCHITECTURE.md` or `docs/TROUBLESHOOTING.md` if invariants or error handling changed
