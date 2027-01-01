# Changelog

All notable changes to **LunqDebloater** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Planned
- An additional option that allows you to remove all AI bloatware.
- Optional opt-in helper to add `lunq-debloater.exe` to Windows Defender exclusions.
- `crates/lunq-debloater-ui` graphical frontend built on top of `lunq-debloater-core`.
- Optional shared mock crate (`lunq-debloater-testkit`) and black-box CLI E2E test crate.

## [0.7.0] - 2027-01-01

### Changed
- Replaced the previous built-in presets (`safe_bloat`, `gaming_clean`) with a single built-in **`LUNQTWEAKS`** preset covering 25 consumer/telemetry UWP packages (including Widgets/WebExperience, Teams, Copilot, Bing, Outlook, Paint, YourPhone, DevHome, QuickAssist) plus Microsoft OneDrive removal (`Preset::remove_onedrive = true`), while preserving Store, Xbox, Gaming Services, and video codecs.
- Added `Preset::remove_onedrive` (`#[serde(default)]`) support to `lunq-debloater remove --preset` and updated the interactive preset menu (`commands/menu.rs`) to offer running-process termination (`Terminate` default / `Defer`) so Widgets and WebExperience remove cleanly.

## [0.6.1] - 2027-01-01

### Added
- Added read-only `Scan Microsoft OneDrive status` entry to the interactive main menu (`commands/menu.rs`).

## [0.6.0] - 2027-01-01

### Added
- Native Microsoft OneDrive removal (`onedrive.rs`, `native/onedrive.rs`, `lunq-debloater onedrive status|remove|restore`, and interactive menu entry): stops running `OneDrive.exe` processes, runs `%SystemRoot%\System32\OneDriveSetup.exe /uninstall` (with `SysWOW64` fallback; automatically skipped when OneDrive is already uninstalled unless `--force` is passed), optionally disables OneDrive via `HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive\DisableFileSyncNGSC = 1` (`--disable-policy`, with lossless revert snapshot) and removes `OneDriveSetup` autostart from `C:\Users\Default\NTUSER.DAT\...\Run` (`--default-user`), while never deleting user files in `%USERPROFILE%\OneDrive`.

### Changed
- Simplified the interactive main menu (`commands/menu.rs`) by removing the redundant `Execution mode: Preview plan only (Dry-Run)` step; interactive and preset removals always show the full removal plan table before the final `Proceed with removing ...? (y/N)` confirmation prompt (the CLI `--dry-run` flag remains available).

## [0.5.1] - 2027-01-01

### Fixed
- Fixed false `Removed` status when removing running packages (such as `MicrosoftWindows.Client.WebExperience` and `Microsoft.WidgetsPlatformRuntime`) under `InUsePolicy::DeferUntilReboot`: `executor.rs` now probes immediate removal first so WinRT surfaces `0x80073D02`, then retries with `DeferRemovalWhenPackagesAreInUse` and accurately reports `DeferredUntilReboot`.
- Improved `InUsePolicy::TerminateRunning` reliability: `NativeProcessBackend` now waits for terminated processes to exit via `WaitForSingleObject` before WinRT removal, and `executor.rs` pre-terminates all planned targets up front (preventing coupled packages like Widgets/WebExperience from respawning each other) and retries once if a new PID respawns on `0x80073D02`.

### Added
- Added running-package (`Defer` vs `Terminate`) policy selector to the interactive menu (`commands/menu.rs`) and more actionable `Deferred` details in CLI execution reports.

## [0.5.0] - 2027-01-01

### Added
- PowerShell one-line launcher (`scripts/run.ps1`) supporting `irm ... | iex`: caches `lunq-debloater.exe` in `%LOCALAPPDATA%\LunqDebloater\bin`, verifies SHA-256 against `SHA256SUMS.txt`, automatically elevates via UAC (`-Verb RunAs`), and supports `-Install`, `-NoElevate`, `-ForceDownload`, `-Version`, and `-CommandArgs`.
- Interactive main menu in `lunq-debloater-cli` (`commands/menu.rs`) when launched with no subcommand in an interactive terminal (with safe non-interactive/JSON fallback to help/error so pipes and CI never hang).

## [0.4.0] - 2026-12-29

### Added
- Embedded Windows PE `VS_VERSION_INFO` resource in `lunq-debloater.exe` via zero-dependency `crates/lunq-debloater-cli/build.rs` (`CompanyName = Lunqasd1337`, `FileDescription` including author and version, `FileVersion`/`ProductVersion` synced automatically from `Cargo.toml`) while keeping the `asInvoker` manifest.
- Added `authors = ["Lunqasd1337"]` to workspace metadata and `clap` CLI header.
- Interactive prompts in `remove --interactive` for enabling `anti-resurrection` and `C:\Users\Default\NTUSER.DAT` (`--default-user`) when not passed via flags.
- Added unit test `selectable_packages_distinguish_arch_and_sort_apps_before_frameworks`.
- Added GitHub Actions CI (`.github/workflows/ci.yml` on `windows-latest` & `ubuntu-latest`) and automated Windows x86_64 release workflow (`.github/workflows/release.yml` producing `lunq-debloater.exe`, ZIP bundle, and `SHA256SUMS.txt`).
- Added `[profile.release]` tuning (`lto = "thin"`, `strip = "symbols"`, `codegen-units = 1`), dynamic Windows Kits `rc.exe` lookup in `build.rs`, and non-Windows `UwpEngine::new()` fallback (`CoreError::Platform`) enabling cross-platform mock testing.
- Expanded automated test suite to 29 tests on Windows (30 on Linux) covering presets, `DefaultGuardPolicy`, CLI output formatting, journal validation, and `anti_resurrection` PFN deduplication.
- Added GitHub community templates (`feature_request.yml`, `config.yml`, `PULL_REQUEST_TEMPLATE.md`, `dependabot.yml`) and updated `README.md` / `README.ru.md` / `SECURITY.md`.

### Fixed
- Fixed `remove --interactive` collision bug when multiple architectures (`X64` / `X86`) share the same display name and `FamilyName` by passing a typed `SelectablePackage` wrapper directly to `inquire::MultiSelect` with `[arch | version]` labels.
- Improved interactive UX by sorting regular apps before `[Framework]` packages and checking Administrator elevation **before** opening the checklist (unless `--dry-run` is set).

## [0.3.0] - 2026-12-29

### Added
- `lunq-debloater remove --anti-resurrection [--default-user]`: applies 26H2 `RemoveDefaultMicrosoftStorePackages` (for successfully removed/deferred PFNs), `CloudContent`, and 6 `ContentDeliveryManager` keys (optionally inside `C:\Users\Default\NTUSER.DAT`) right after removal in a single command.
- Embedded optional `anti_resurrection: Option<AntiResurrectionReport>` inside `RemovalJournal` (`#[serde(default, skip_serializing_if = "Option::is_none")]`).
- Automatic lossless anti-resurrection revert in `restore_journal` **before** restoring individual package entries, so `lunq-debloater restore --latest` clears policy blocks and restores previous DWORD snapshots in one step.
- Added integration test verifying embedded `anti_resurrection` JSON round-trip and revert ordering in `restore_journal`, plus CLI flag validation tests for `--anti-resurrection` / `--default-user`.

## [0.2.0] - 2026-12-29

### Changed
- Aligned `anti_resurrection` with live Windows 11 Build `26300` ADMX templates:
  - Fixed `RemoveDefaultMicrosoftStorePackages` schema (`Enabled = 1`, `<PFN>\RemovePackage = 1` for all 25 built-in `AppxPackageManager.admx` PFNs, `DynamicRemovalList` `REG_MULTI_SZ` for custom PFNs).
  - Expanded `ContentDeliveryManager` to all 6 preinstall/content DWORDs (`ContentDeliveryAllowed`, `FeatureManagementEnabled`, `OemPreInstalledAppsEnabled`, `PreInstalledAppsEnabled`, `SilentInstalledAppsEnabled`, `SoftLandingEnabled` = `0`).
  - Added `DisableCloudOptimizedContent = 1` alongside `DisableWindowsConsumerFeatures = 1` (and fixed inverted value `0` → `1` in `W11_26H2_DISABLE_PREINST_APPS.reg`).
  - Added lossless DWORD snapshot backups (`RegistryDwordBackup`) in `AntiResurrectionReport` for exact `revert_anti_resurrection`.
  - Added opt-in `--default-user` flag (`apply_to_default_user`) mounting `C:\Users\Default\NTUSER.DAT` via RAII `RegLoadKeyW` / `RegUnLoadKeyW`.

### Added
- Extended `RegistryBackend` (and `NativeRegistryBackend`) with `read_dword`, `write_multi_sz`, and `with_default_user_hive`.
- Added CLI unit test for `anti-resurrection apply --default-user` and expanded core mock tests covering ADMX static/dynamic split, `Default User` hive mounting/unmounting, and lossless revert.

## [0.1.0] - 2026-12-28

### Added

#### `lunq-debloater-core`
- Native Windows 11 (24H2–26H2) UWP/MSIX debloater library built on `windows` `0.58`.
- Dedicated `COM MTA` worker thread (`ComWorker`, `COINIT_MULTITHREADED`) isolating WinRT/COM and token impersonation from host UI `STA` threads and async thread pools.
- Optional `tokio` feature providing `AsyncUwpEngine` via `spawn_blocking`.
- Environment preflight backend (`preflight.rs`) inspecting elevation, `CurrentBuildNumber`, `EditionID`, `AppXSvc`, `StateRepository`, `TrustedInstaller`, and Enterprise/Education `RemoveDefaultMicrosoftStorePackages` support.
- Native System Restore Point backend (`restore_point.rs`) calling `SRSetRestorePointW` from `srclient.dll` with `#[repr(C, packed(1))]` FFI structs and graceful `DisabledBySystem` degradation.
- WinRT `PackageManager` backend (`winrt_pm.rs`) supporting `FindPackages`, `FindPackagesByUserSecurityId`, `FindProvisionedPackages`, `DeprovisionPackageForAllUsersAsync`, `RemovePackageWithOptionsAsync` (`RemoveForAllUsers` + `DeferRemovalWhenPackagesAreInUse`), `RegisterPackageByUriAsync`, progress streaming, and `IAsyncInfo::Cancel()`.
- Lazy `dismapi.dll` fallback (`dism_ffi.rs`) using `DismInitialize`, `DismOpenSession(DISM_ONLINE_IMAGE)`, `DismGetProvisionedAppxPackages`, and `DismRemoveProvisionedAppxPackage`.
- Hybrid `Safe` and `Expert` modes: `Expert` writes `AppxAllUserStore\{Deprovisioned, EndOfLife}` under a short RAII `TrustedInstaller` scope (`privilege.rs`) that unconditionally calls `RevertToSelf` before any WinRT call, and retries once on `0x80073CFA`.
- `InUsePolicy` (`DeferUntilReboot` default, optional `TerminateRunning` via `CreateToolhelp32Snapshot` + `QueryFullProcessImageNameW`).
- Event Log diagnostics (`event_log.rs`) querying `Microsoft-Windows-AppXDeploymentServer/Operational` by `ActivityId`.
- `DefaultGuardPolicy` with 20 built-in Windows 11 26H2 `CRITICAL_PACKAGE_PREFIXES`, `STORE_PACKAGE_PREFIXES` protection, `extra_critical_prefixes`, and `allow_store_removal`.
- `DependencyGraph` with reverse-dependency framework blocking and deterministic Kahn topological removal ordering.
- Optional `ScanOptions` enrichment (`SHLoadIndirectString`, `AppxManifest.xml` icon lookup, recursive disk size calculation).
- Serializable presets (`safe_bloat`, `gaming_clean`) with case-insensitive wildcard matching (`*`, `?`).
- Serializable `RemovalJournal` and soft `Restorer` (`RegisterPackageByUriAsync` or `NeedsRedownload` with `ms-windows-store://pdp/?PFN=...` and `winget` hints).
- Opt-in `anti_resurrection` module (`RemoveDefaultMicrosoftStorePackages`, `DisableWindowsConsumerFeatures`, `ContentDeliveryManager`).
- 9 injectable backend traits (`BackendSet`) and 8 mock-based integration tests (`tests/core_tests.rs`).
- Read-only live example `examples/scan_demo.rs`.

#### `lunq-debloater-cli`
- `lunq-debloater.exe` CLI binary (`asInvoker` manifest) built with `clap` v4, `comfy-table`, `indicatif`, `inquire`, `ctrlc`, and `tracing-subscriber`.
- Strict stream separation: `table`/`json` output to `stdout`, `tracing` logs (`-v`/`-vv`/`RUST_LOG`) and progress bars to `stderr`.
- Subcommands: `preflight`, `scan`, `presets` (`list`/`show`/`export`), `remove` (wildcards, `--preset`, `--interactive`, `--mode`, `--in-use`, `--dry-run`, `--yes`, `--allow-store`, `--extra-critical`, `--journal`/`--no-journal`), `restore` (`--list`/`--latest`/`--journal`), and `anti-resurrection` (`apply`/`revert`).
- Automatic journal storage under `%LOCALAPPDATA%\LunqDebloater\journals\`.
- Two-stage `Ctrl+C` cancellation (`AtomicBool` -> force exit `130`).
- Semantic exit codes (`0` Ok, `1` Error, `2` PartialFailure, `3` ElevationRequired, `4` AllBlocked, `130` Cancelled).
- 6 unit tests covering CLI parsing, conflicting flags, exit-code mapping, journal storage, and wildcard target resolution.

#### Documentation
- Comprehensive bilingual documentation (`README.md`, `README.ru.md`).
- `LICENSE` (MIT), `.gitignore`, `SECURITY.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/TROUBLESHOOTING.md`, and `.github/ISSUE_TEMPLATE/bug_report.yml`.

### Verified On
- **Windows 11 Build `26300` Enterprise (26H2)** — `cargo test --workspace` (14 passed, 0 failed), `cargo clippy -- -D warnings` (0 warnings), live read-only `scan_demo` and `lunq-debloater.exe` checks.
