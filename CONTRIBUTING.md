# Contributing to LunqDebloater

Thank you for contributing! Because `LunqDebloater` manages privileged Windows 11 AppX/MSIX deployment APIs, please follow these engineering and safety standards.

## Prerequisites

- **OS:** Windows 11 (24H2–26H2 recommended for live read-only verification).
- **Rust:** `stable-x86_64-pc-windows-msvc`.
- **C++ Toolchain:** Visual Studio or Build Tools with **Desktop development with C++** and Windows 10/11 SDK (`10.0.26100.0`).

If you use a plain PowerShell or `cmd` window instead of **Developer PowerShell for VS**, initialize MSVC (`vcvars64.bat`) first, for example:

```powershell
cmd.exe /c 'call "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat" >nul && cargo test --workspace'
```

## Required Quality Checks

Every pull request must pass all four checks cleanly with zero warnings (also enforced by GitHub Actions CI):

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy -p lunq-debloater-core --all-targets --features tokio --locked -- -D warnings
cargo clippy --workspace --all-targets --locked -- -D warnings
```

## Testing Guidelines

1. **Never mutate the host OS in automated tests.**  
   All unit and integration tests in `cargo test --workspace` must use `BackendSet` mock implementations (`crates/lunq-debloater-core/tests/core_tests.rs`).
2. **Test new core logic through mocks.**  
   If you add a new fallback branch, HRESULT retry, guard rule, or registry action, add a corresponding mock test covering both success and failure paths.
3. **Validate live `Expert` / `AntiResurrection` changes in isolation.**  
   Run destructive tests inside **Windows Sandbox** or a **Hyper-V VM snapshot** — never against a contributor's primary workstation.
4. **CLI read-only smoke tests** (`preflight`, `scan`, `presets list`, `remove --dry-run`) are safe to run locally without Administrator privileges.

## Architecture Rules

- **Keep `lunq-debloater-core` runtime-agnostic:** `tokio` must remain strictly behind `--features tokio`.
- **Keep `ComWorker` invariants intact:** never call WinRT `PackageManager` while impersonating `TrustedInstaller`, and never directly edit `StateRepository-Machine.srd`.
- **Keep `lunq-debloater-cli` stream-clean:** formatted tables and JSON go exclusively to `stdout`; `tracing` logs and `indicatif` progress bars go exclusively to `stderr`. Keep the binary as `asInvoker`.

## Updating Guard Rules & Presets

### `crates/lunq-debloater-core/src/guard/rules_26h2.rs`
- Only add prefixes to `CRITICAL_PACKAGE_PREFIXES` when removal is known to break core Windows shell, logon, OOBE, security, or servicing functionality.
- Reference the affected Windows 11 build number (e.g., `26300`) and symptom in the PR description.

### `crates/lunq-debloater-core/src/presets.rs`
- Built-in presets must stay conservative (`RemovalMode::Safe`).
- `gaming_clean` must continue to exclude Xbox (`*Xbox*`, `Microsoft.GamingApp*`, `Microsoft.GamingServices*`), Store (`Microsoft.WindowsStore*`, `Microsoft.StorePurchaseApp*`), and video codecs (`VP9`, `HEVC`, `AV1`).
- Document any preset pattern change in `CHANGELOG.md`, `README.md`, and `README.ru.md`.

## Commit & Documentation Style

- Keep commits focused (one logical change per commit).
- Update `CHANGELOG.md` under `[Unreleased]` for user-visible behavior changes.
- Keep `README.md` and `README.ru.md` synchronized when changing CLI flags, presets, or public APIs.
