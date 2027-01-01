**English** | [Русский](README.ru.md)

# LunqDebloater

[![CI](https://github.com/Lunqasd1337/LunqDebloater/actions/workflows/ci.yml/badge.svg)](https://github.com/Lunqasd1337/LunqDebloater/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Lunqasd1337/LunqDebloater?display_name=tag)](https://github.com/Lunqasd1337/LunqDebloater/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows%2011-24H2--26H2-0078D6?logo=windows)](https://github.com/Lunqasd1337/LunqDebloater/releases)
[![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)](Cargo.toml)

Native **Windows 11 (24H2–26H2, Pro+ — Pro / Enterprise / Education)** UWP/MSIX debloater written in **Rust** (`windows-rs` `0.58`).  
Calls native Windows APIs directly — **no PowerShell scripts**, **no deprecated WMIC**, and **no direct SQLite edits to `StateRepository-Machine.srd`**.

Tested on live **Windows 11 Build `26300` (26H2, Pro / Enterprise)** with a full mock-based automated test suite and GitHub Actions CI/Release pipeline.

---

## Quick Start

### One-Line Launch (PowerShell, WinUtil-style)

Open **PowerShell** and run:

```powershell
irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1" | iex
```

`scripts/run.ps1` downloads the latest `lunq-debloater.exe` from GitHub Releases into `%LOCALAPPDATA%\LunqDebloater\bin`, verifies its SHA-256 against `SHA256SUMS.txt`, automatically requests Administrator privileges (UAC), and opens the interactive menu. *(PowerShell is used only as an optional one-line downloader; all package operations run natively via Rust/WinRT/DISM/Win32 APIs.)*

Optional launcher flags:
```powershell
# Install into User PATH so `lunq-debloater` works from any terminal
& ([scriptblock]::Create((irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1"))) -Install

# Run a read-only / dry-run command without UAC elevation
& ([scriptblock]::Create((irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1"))) -NoElevate -CommandArgs "remove", "--preset", "LUNQTWEAKS", "--dry-run"
```

### Manual Download

1. Download the latest `lunq-debloater.exe` (or `LunqDebloater-v*-windows-x86_64.zip`) and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/Lunqasd1337/LunqDebloater/releases).
2. *(Optional)* Verify the SHA-256 checksum in PowerShell:
   ```powershell
   Get-FileHash .\lunq-debloater.exe -Algorithm SHA256
   ```
3. Run `.\lunq-debloater.exe` without arguments in an interactive terminal to open the main menu, or inspect your system safely without Administrator rights:
   ```powershell
   .\lunq-debloater.exe preflight
   .\lunq-debloater.exe scan --risk removable
   .\lunq-debloater.exe remove --preset LUNQTWEAKS --dry-run
   ```
4. To execute removals manually, run an **elevated** terminal (or use `remove --interactive` for a multi-select checklist).

> [!NOTE]
> Unsigned builds calling native WinRT/DISM/token APIs may trigger SmartScreen or Defender heuristics — see [SECURITY.md](SECURITY.md) or build reproducibly from source via `cargo build --release --locked -p lunq-debloater-cli`.

---

## Table of Contents

- [Quick Start](#quick-start)
- [Why Native Windows APIs](#why-native-windows-apis)
- [Workspace Architecture & Module Map](#workspace-architecture--module-map)
- [Core Capabilities (`lunq-debloater-core`)](#core-capabilities-lunq-debloater-core)
  - [COM MTA Isolation & Concurrency](#com-mta-isolation--concurrency)
  - [Two-Phase `Plan (Dry-Run) -> Execute` Pipeline](#two-phase-plan-dry-run---execute-pipeline)
  - [Handled HRESULT Codes](#handled-hresult-codes)
  - [Guard Policy & Dependency Graph](#guard-policy--dependency-graph)
  - [Metadata Enrichment (`ScanOptions`)](#metadata-enrichment-scanoptions)
  - [Presets System (`LUNQTWEAKS`, custom JSON)](#presets-system)
  - [Audit Journal & Soft Restore](#audit-journal--soft-restore)
  - [Opt-In Anti-Resurrection Module](#opt-in-anti-resurrection-module)
- [Complete CLI Reference (`lunq-debloater.exe`)](#complete-cli-reference-lunq-debloaterexe)
  - [Design Principles (`asInvoker`, Streams, Cancellation)](#design-principles)
  - [Global Flags](#global-flags)
  - [Commands & Flag Tables](#commands--flag-tables)
  - [PowerShell Scripting & Pipeline Recipes](#powershell-scripting--pipeline-recipes)
  - [Semantic Exit Codes](#semantic-exit-codes)
- [Using `lunq-debloater-core` as a Rust Library](#using-lunq-debloater-core-as-a-rust-library)
  - [Synchronous `UwpEngine` Example](#synchronous-uwpengine-example)
  - [Async `AsyncUwpEngine` Example (`tokio`)](#async-asyncuwpengine-example-tokio)
  - [Injectable `BackendSet` Traits (Testing)](#injectable-backendset-traits)
- [Building, Testing & Verification](#building-testing--verification)
- [License & Safety Disclaimer](#license--safety-disclaimer)

---

## Why Native Windows APIs

Most debloaters shell out to PowerShell (`Remove-AppxPackage`), rely on deprecated `WMIC`, or forcefully patch `StateRepository-Machine.srd`. On Windows 11 24H2–26H2, those approaches are slow, brittle across cumulative updates, and risky for servicing/Sysprep.

**LunqDebloater** instead talks directly to documented native layers:
- **WinRT `Windows.Management.Deployment.PackageManager`** for enumeration, deprovisioning, removal, and manifest re-registration.
- **Lazy `dismapi.dll` FFI** (`DismRemoveProvisionedAppxPackage`) as an on-demand fallback when WinRT deprovisioning fails.
- **Short RAII `TrustedInstaller` token impersonation** strictly for `AppxAllUserStore\Deprovisioned` and `EndOfLife` registry markers in `Expert` mode — **always reverted before calling WinRT**.
- **`srclient.dll` (`SRSetRestorePointW`)** for native System Restore Points without WMI/PowerShell.
- **`EvtQuery` / `EvtRender`** against `Microsoft-Windows-AppXDeploymentServer/Operational` for `ActivityId`-correlated failure diagnostics.
- **`RemoveDefaultMicrosoftStorePackages`** policy support on Windows 11 **Enterprise / Education** (build `26100+`).

---

## Workspace Architecture & Module Map

```text
LunqDebloater/
├── Cargo.toml                                  # Workspace root & shared dependency versions
├── README.md                                   # English documentation
├── README.ru.md                                # Russian documentation
├── scripts/
│   └── run.ps1                                 # One-line PowerShell launcher (SHA-256 verify + cache + UAC)
└── crates/
    ├── lunq-debloater-core/                    # Core library (std sync + optional `tokio` feature)
    │   ├── Cargo.toml
    │   ├── examples/
    │   │   └── scan_demo.rs                    # Read-only live scan example
    │   ├── tests/
    │   │   └── core_tests.rs                   # Mock-based integration tests
    │   └── src/
    │       ├── lib.rs                          # Public re-exports
    │       ├── engine.rs                       # `UwpEngine` facade
    │       ├── async_tokio.rs                  # `AsyncUwpEngine` (`#[cfg(feature = "tokio")]`)
    │       ├── model.rs                        # Serde DTOs (PackageInfo, RemovalPlan, ProgressEvent, etc.)
    │       ├── error.rs                        # `CoreError` + HRESULT constants
    │       ├── backend.rs                      # 9 injectable backend traits + `BackendSet`
    │       ├── guard/
    │       │   ├── mod.rs                      # `GuardPolicy` trait & `DefaultGuardPolicy`
    │       │   ├── rules_26h2.rs               # Built-in critical & Store prefixes (24H2–26H2)
    │       │   └── dep_graph.rs                # Reverse dependencies & Kahn topological sort
    │       ├── presets.rs                      # `Preset`, `builtin_presets()`, `wildcard_match()`
    │       ├── journal.rs                      # `RemovalJournal`, `JournalEntry` (JSON persistence)
    │       ├── planner.rs                      # Dry-run `build_plan()` with fixed-point dep validation
    │       ├── executor.rs                     # `execute_plan()` orchestration & retries
    │       ├── restorer.rs                     # `restore_entry()` / `restore_journal()`
    │       ├── anti_resurrection.rs            # Opt-in Enterprise Store Policy & CDM tweaks
    │       └── native/                         # `#[cfg(windows)]` native Win32/WinRT implementations
    │           ├── mod.rs                      # `build_native_backends()` & UTF-16 helpers
    │           ├── com_worker.rs               # Dedicated `COINIT_MULTITHREADED` worker thread
    │           ├── winrt_pm.rs                 # WinRT `PackageManager` + async progress/cancel bridge
    │           ├── dism_ffi.rs                 # Lazy `dismapi.dll` loader & session guards
    │           ├── privilege.rs                # RAII `TrustedInstaller` scope (`RevertToSelf`)
    │           ├── registry_store.rs           # `AppxAllUserStore` & policy Win32 Registry API
    │           ├── restore_point.rs            # `srclient.dll` `SRSetRestorePointW` (packed FFI)
    │           ├── preflight.rs                # Token elevation, build/edition, SCM service checks
    │           ├── process_mgr.rs              # `CreateToolhelp32Snapshot` + terminate by install dir
    │           ├── manifest_meta.rs            # `SHLoadIndirectString`, icon resolver, disk size
    │           └── event_log.rs                # `EvtQuery` / `EvtRender` by `ActivityId`
    └── lunq-debloater-cli/                     # CLI binary (`lunq-debloater.exe`, asInvoker)
        ├── Cargo.toml
        ├── build.rs                            # Embeds Windows PE `VS_VERSION_INFO` (Lunqasd1337 + version)
        └── src/
            ├── main.rs                         # CLI dispatch, `tracing` on stderr, `Ctrl+C` handler
            ├── cli.rs                          # `clap` v4 derive parser & subcommands
            ├── exit_codes.rs                   # Semantic exit codes (`0/1/2/3/4/130`)
            ├── output.rs                       # `comfy-table` & JSON renderers (strictly stdout)
            ├── progress.rs                     # `indicatif` progress bar bridge (strictly stderr)
            ├── journal_store.rs                # `%LOCALAPPDATA%\LunqDebloater\journals\` manager
            └── commands/
                ├── mod.rs
                ├── menu.rs
                ├── preflight.rs
                ├── scan.rs
                ├── presets.rs
                ├── remove.rs
                ├── restore.rs
                └── anti_resurrection.rs
```

### Architecture Flow

```mermaid
flowchart TD
    Host["CLI (`lunq-debloater.exe`) / Future UI (`lunq-debloater-ui`)"]
    Engine["UwpEngine (std) / AsyncUwpEngine (tokio)"]
    Logic["GuardPolicy + DependencyGraph + Planner + Executor + Restorer + AntiResurrection"]
    Worker["ComWorker (Dedicated COM MTA Thread)"]
    WinRT["WinRT PackageManager"]
    TI["RAII TrustedInstallerGuard (RevertToSelf)"]
    Reg["HKLM AppxAllUserStore (Deprovisioned / EndOfLife)"]
    DISM["Lazy dismapi.dll Fallback"]
    SR["srclient.dll (SRSetRestorePointW)"]
    Evt["EvtQuery (AppXDeploymentServer/Operational)"]

    Host --> Engine
    Engine --> Logic
    Logic --> Worker
    Logic --> DISM
    Logic --> SR
    Logic --> Evt
    Worker --> WinRT
    Worker --> TI
    TI --> Reg
```

> **Future GUI Support:** A future `crates/lunq-debloater-ui` crate (e.g., **Tauri v2**, **`egui`**, **`iced`**, or **Slint**) can plug directly into `lunq-debloater-core` (all DTOs derive `Serialize`/`Deserialize`) with zero changes to core code. UI `STA` threads never deadlock with WinRT calls thanks to `ComWorker`.

---

## Core Capabilities (`lunq-debloater-core`)

### COM MTA Isolation & Concurrency
- **`ComWorker` (`native/com_worker.rs`)**: spawns one named OS thread (`"lunq-com-mta"`), calls `CoInitializeEx(None, COINIT_MULTITHREADED)` with a RAII `CoUninitialize()` guard, and serializes WinRT and impersonation closures safely over an `mpsc` channel + `Condvar`.
- **Progress & Cancellation**: `IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress>` updates are bridged cleanly into `ProgressEvent { package_full_name, stage, percent, message }`. Setting `cancel: &AtomicBool` triggers `IAsyncInfo::Cancel()` on the active deployment operation.
- **Optional Async Wrapper (`--features tokio`)**: `AsyncUwpEngine` wraps `Arc<UwpEngine>` and runs blocking calls via `tokio::task::spawn_blocking`, keeping async executors free of COM apartment conflicts and impersonation leaks.

### Two-Phase `Plan (Dry-Run) -> Execute` Pipeline

1. **Preflight Check (`preflight()`)**: Checks token elevation (`GetTokenInformation(TokenElevation)`), `CurrentBuildNumber`, `EditionID`, `supports_store_removal_policy` (build `>= 26100` and Enterprise/Education/IoTEnterprise/Server), and Windows services (`AppXSvc`, `StateRepository`, `TrustedInstaller`). Execution requires `is_elevated == true`, otherwise returns `CoreError::ElevationRequired`.
2. **System Restore Point (`native/restore_point.rs`)**: When `create_restore_point == true` and `plan.items` is non-empty, dynamically loads `srclient.dll` and calls `SRSetRestorePointW` with `BEGIN_SYSTEM_CHANGE (100)` and `APPLICATION_UNINSTALL (1)` using `#[repr(C, packed(1))]` structs matching `SrRestorePtApi.h`. Maps `ERROR_SERVICE_DISABLED (1058)` to `RestorePointStatus::DisabledBySystem`.
3. **Step A — Deprovision Strictly Before Removal**: If the package is provisioned, calls `PackageManager::DeprovisionPackageForAllUsersAsync(family_name)`. If WinRT fails, lazily loads `dismapi.dll` (`DismInitialize` → `DismOpenSession(DISM_ONLINE_IMAGE)` → `DismGetProvisionedAppxPackages` → `DismRemoveProvisionedAppxPackage`).
4. **Step B — Expert `AppxAllUserStore` Markers (Short RAII `TrustedInstaller` Scope)**: For `SystemNonRemovable` packages in `RemovalMode::Expert` (or once on retry after `0x80073CFA`), `NativePrivilegeProvider`:
   - Enables `SeDebugPrivilege` (and attempts `SeImpersonatePrivilege`).
   - Briefly impersonates `SYSTEM` via `winlogon.exe` to ensure the `TrustedInstaller` service is running and get its PID, then reverts.
   - Impersonates `TrustedInstaller` **only** while creating:
     - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned\<PFN>`
     - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife\<SID>\<FullName>` (for `S-1-5-18` and all `S-1-5-21-*` profiles in `ProfileList`).
   - **Unconditionally calls `RevertToSelf()` via `Drop` before returning**, guaranteeing WinRT calls never execute under `TrustedInstaller`.
5. **Step C — In-Use Process Termination (`InUsePolicy::TerminateRunning`)**: Pre-terminates processes across all planned packages (for multi-package runs such as `WebExperience` + `WidgetsPlatformRuntime`) and re-checks each package's `InstalledPath\` via `CreateToolhelp32Snapshot` + `QueryFullProcessImageNameW` (skipping PID `0`, PID `4`, and self), calling `TerminateProcess` and waiting for process exit (`WaitForSingleObject`) before invoking WinRT.
6. **Step D — Package Removal**: Calls `RemovePackageWithOptionsAsync(full_name, RemovalOptions::RemoveForAllUsers)` immediately first so WinRT surfaces `0x80073D02` when files are in use instead of silently deferring with `S_OK`.
   - On `0x80073CFA` in `Expert` mode (if Step B had not yet run), applies `Deprovisioned` + `EndOfLife` under `TrustedInstaller` and retries once.
   - On `0x80073D02` (in use) under `TerminateRunning`, checks once for newly respawned PIDs and retries immediate removal; if still in use (or under `DeferUntilReboot`), retries once with `RemovalOptions(8192)` (`DeferRemovalWhenPackagesAreInUse`) and accurately records `PackageExecutionOutcome::DeferredUntilReboot`.
   - Extracts `ExtendedErrorCode()`, `ErrorText()`, and `ActivityId()`. On final failure, queries `Microsoft-Windows-AppXDeploymentServer/Operational` via `EvtQuery` (`*[System[Correlation[@ActivityID='{...}']]]`) and `EvtRender`.
7. **Step E — Audit Recording**: Appends a `JournalEntry` containing metadata, created registry keys, expert flag, and outcome to `RemovalJournal`.

### Handled HRESULT Codes

| Constant | Hex Code | Meaning & Engine Behavior |
| :--- | :--- | :--- |
| `HRESULT_DEPENDENCY_CONFLICT` | `0x80073CF3` | Package dependency conflict (prevented proactively by `DependencyGraph`) |
| `HRESULT_REMOVAL_FAILED` | `0x80073CFA` | Removal rejected (triggers DISM fallback on deprovision, and `EndOfLife` retry in `Expert` mode) |
| `HRESULT_PACKAGE_IN_USE` | `0x80073D02` | Package files locked by running processes (retries with `DeferRemovalWhenPackagesAreInUse`) |
| `HRESULT_ACCESS_DENIED` | `0x80070005` | Access denied (elevation / token requirement) |

### Guard Policy & Dependency Graph

| `RiskLevel` | How Detected | `Safe` Mode | `Expert` Mode |
| :--- | :--- | :--- | :--- |
| `Removable` | Standard Store / Developer / Enterprise AppX package | Allowed | Allowed |
| `SystemNonRemovable` | `SignatureKind::System` or installed under `\Windows\SystemApps\` | **Blocked** | Allowed (writes `EndOfLife` + `Deprovisioned`) |
| `FrameworkInUse` | `IsFramework == true` with active reverse dependents | Blocked if any dependent stays unselected; **allowed & ordered last** if all dependents are also selected | Same |
| `Critical` | Built-in 26H2 critical list, `extra_critical_prefixes`, or Store apps (unless `allow_store_removal`) | **Blocked** | **Blocked** |

**Built-in `CRITICAL_PACKAGE_PREFIXES` (`guard/rules_26h2.rs`):**  
`Microsoft.Windows.StartMenuExperienceHost`, `Microsoft.Windows.ShellExperienceHost`, `windows.immersivecontrolpanel`, `Microsoft.Windows.SecHealthUI`, `Microsoft.Windows.CloudExperienceHost`, `Microsoft.AAD.BrokerPlugin`, `Microsoft.AccountsControl`, `Microsoft.LockApp`, `Microsoft.Windows.CBSPreview`, `Microsoft.Windows.OOBENetworkCaptivePortal`, `Microsoft.Windows.OOBENetworkConnectionFlow`, `Microsoft.Windows.AssignedAccessLockApp`, `Microsoft.Windows.CapturePicker`, `Microsoft.CredDialogHost`, `Microsoft.ECApp`, `Microsoft.BioEnrollment`, `Microsoft.Windows.PinningConfirmationDialog`, `Microsoft.Windows.XGpuEjectDialog`, `MicrosoftWindows.UndockedDevKit`, `Microsoft.DesktopAppInstaller`.

**Built-in `STORE_PACKAGE_PREFIXES` (protected unless `allow_store_removal` / `--allow-store`):**  
`Microsoft.WindowsStore`, `Microsoft.StorePurchaseApp`.

**Topological Ordering (`guard/dep_graph.rs`):**  
Uses Kahn's algorithm with deterministic `BTreeSet` tie-breaking so dependent apps are always removed **before** their frameworks/dependencies. Fixed-point validation in `planner.rs` handles cascading dependency blocks.

### Metadata Enrichment (`ScanOptions`)
- `resolve_localized_names` — resolves `ms-resource:...` strings via Win32 `SHLoadIndirectString` (`@{FullName?ms-resource://...}`).
- `resolve_icon_paths` — checks WinRT `Logo()` URI and parses `Square44x44Logo`, `Square150x150Logo`, and `<Logo>` from `AppxManifest.xml`, probing `.targetsize-48/32/24` and `.scale-200/150/125/100` variants.
- `calculate_disk_size` — recursive directory size summation (safely skipping unreadable entries).

### Presets System

The built-in preset ships in `presets.rs` (wildcard matching supports case-insensitive `*` and `?`):

- **`LUNQTWEAKS`** (mode: `Safe`, `remove_onedrive: true`):
  - Includes 25 UWP packages: `Clipchamp.Clipchamp*`, `MSTeams*`, `Microsoft.BingNews*`, `Microsoft.BingSearch*`, `Microsoft.BingWeather*`, `Microsoft.Edge.GameAssist*`, `Microsoft.GetHelp*`, `Microsoft.MicrosoftOfficeHub*`, `Microsoft.MicrosoftSolitaireCollection*`, `Microsoft.MicrosoftStickyNotes*`, `Microsoft.OutlookForWindows*`, `Microsoft.Paint*`, `Microsoft.PowerAutomateDesktop*`, `Microsoft.StartExperiencesApp*`, `Microsoft.Todos*`, `Microsoft.WidgetsPlatformRuntime*`, `Microsoft.Windows.DevHome*`, `Microsoft.WindowsAlarms*`, `Microsoft.WindowsCamera*`, `Microsoft.WindowsFeedbackHub*`, `Microsoft.WindowsSoundRecorder*`, `Microsoft.YourPhone*`, `MicrosoftCorporationII.QuickAssist*`, `MicrosoftWindows.Client.WebExperience*`, `MicrosoftWindows.CrossDevice*`.
  - Also uninstalls **Microsoft OneDrive** (`OneDriveSetup.exe /uninstall`, automatically skipped if already uninstalled).
  - Excludes: `*Xbox*`, `Microsoft.GamingApp*`, `Microsoft.GamingServices*`, `Microsoft.WindowsStore*`, `Microsoft.StorePurchaseApp*`, `Microsoft.VP9VideoExtensions*`, `Microsoft.HEVCVideoExtension*`, `Microsoft.AV1VideoExtension*`.

**Custom Preset JSON Schema** (export with `lunq-debloater presets export`, edit, and run with `--preset .\custom.json`):

```json
{
  "id": "my_custom_preset",
  "name": "My Clean Profile",
  "description": "Removes selected consumer apps while keeping Store and Xbox.",
  "mode": "Safe",
  "family_name_patterns": [
    "Clipchamp.Clipchamp*",
    "Microsoft.BingNews*"
  ],
  "exclude_patterns": [
    "*Xbox*",
    "Microsoft.WindowsStore*"
  ],
  "remove_onedrive": false
}
```

### Audit Journal & Soft Restore

By default, CLI removals save a JSON journal to `%LOCALAPPDATA%\LunqDebloater\journals\journal-<unix_timestamp>.json`.

```json
{
  "version": 1,
  "created_at_unix": 1766900000,
  "windows_build": 26300,
  "entries": [
    {
      "timestamp_unix": 1766900002,
      "full_name": "Microsoft.ZuneMusic_11.2400.0.0_x64__8wekyb3d8bbwe",
      "family_name": "Microsoft.ZuneMusic_8wekyb3d8bbwe",
      "display_name": "Windows Media Player",
      "manifest_path": "C:\\Program Files\\WindowsApps\\...\\AppxManifest.xml",
      "created_registry_keys": [
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Appx\\AppxAllUserStore\\Deprovisioned\\Microsoft.ZuneMusic_8wekyb3d8bbwe"
      ],
      "used_expert_mode": false,
      "outcome": "Removed"
    }
  ]
}
```

When restoring (`restore_entry` / `restore_journal`):
1. If the journal embeds an `anti_resurrection` snapshot (saved by `remove --anti-resurrection`), reverts those policies and restores exact previous DWORD values **first** so Store blocks do not interfere with re-registration or reinstall.
2. Deletes recorded `created_registry_keys` plus `AppxAllUserStore\Deprovisioned\<PFN>` (using `TrustedInstaller` when `used_expert_mode == true`, or falling back to it if direct Admin delete fails).
3. If `manifest_path` still exists on disk, attempts `PackageManager::RegisterPackageByUriAsync` with `RegisterPackageOptions::SetDeveloperMode(true)` → returns `RestoreOutcome::Reregistered`.
4. Otherwise returns `RestoreOutcome::NeedsRedownload` with:
   - `ms-windows-store://pdp/?PFN=<family_name>`
   - `winget install --id <family_name> --source msstore`

### Opt-In Anti-Resurrection Module

Never runs automatically — only when explicitly invoked via `apply_anti_resurrection` or `lunq-debloater anti-resurrection apply`:

| Option | Registry Key | Value(s) Applied | Reverted To |
| :--- | :--- | :--- | :--- |
| `apply_enterprise_store_policy` *(Enterprise/Edu build `>= 26100` only)* | `HKLM\SOFTWARE\Policies\Microsoft\Windows\Appx\RemoveDefaultMicrosoftStorePackages` | `Enabled = 1`, `<PFN>\RemovePackage = 1` (25 built-in ADMX PFNs), `DynamicRemovalList` (`REG_MULTI_SZ`, custom PFNs) | Key tree deleted |
| `disable_consumer_features` | `HKLM\SOFTWARE\Policies\Microsoft\Windows\CloudContent` | `DisableWindowsConsumerFeatures = 1`, `DisableCloudOptimizedContent = 1` | Exact snapshot restore (or delete if absent) |
| `disable_silent_installed_apps` | `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\ContentDeliveryManager` | `ContentDeliveryAllowed`, `FeatureManagementEnabled`, `OemPreInstalledAppsEnabled`, `PreInstalledAppsEnabled`, `SilentInstalledAppsEnabled`, `SoftLandingEnabled` (`0`) | Exact snapshot restore (or delete if absent) |
| `apply_to_default_user` (`--default-user`) | `C:\Users\Default\NTUSER.DAT` (mounted temporarily under `HKLM`) | Same 6 `ContentDeliveryManager` DWORDs (`0`) for newly created user profiles | Exact snapshot restore (or delete if absent) |

On Home/Pro editions, `apply_enterprise_store_policy` is cleanly skipped and documented in `enterprise_policy_skipped_reason`.

---

## Complete CLI Reference (`lunq-debloater.exe`)

### Design Principles
- **`asInvoker` UAC policy:** Does **not** embed `requireAdministrator`. `--help`, `preflight`, `scan`, `presets`, and `remove --dry-run` work in standard terminals and pipes. Mutating commands check elevation explicitly and return exit code `3`. When launched via `scripts/run.ps1`, UAC elevation is requested automatically unless `-NoElevate` is passed.
- **Interactive main menu:** Running `lunq-debloater.exe` with no subcommand in an interactive terminal opens a `inquire`-powered main menu (interactive removal, built-in presets, scan, preflight, journals/restore, anti-resurrection). In non-interactive pipes or with `--format json`, it prints help/error without blocking.
- **Strict stream separation:** Tables and JSON go exclusively to **`stdout`**. `tracing` logs (`-v` / `-vv` / `RUST_LOG`) and `indicatif` progress bars go exclusively to **`stderr`**.
- **Two-stage `Ctrl+C`:** First `Ctrl+C` sets the cancellation `AtomicBool` (calling `IAsyncInfo::Cancel()` on the active WinRT operation). Second `Ctrl+C` force-exits with code `130`.

### Global Flags

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--format <table\|json>` | `table` | Structured output format written to `stdout` |
| `-v`, `--verbose` | `warn` | Log verbosity on `stderr` (`-v` = `info`, `-vv` = `debug`; overridden by `RUST_LOG`) |
| `-q`, `--quiet` | `false` | Suppress `indicatif` progress bars on `stderr` |
| `-h`, `--help` | — | Print help |
| `-V`, `--version` | — | Print version |

### Commands & Flag Tables

#### `preflight`
Inspects Windows build, edition, elevation, `TrustedInstaller` availability, `AppXSvc`, `StateRepository`, and `RemoveDefaultMicrosoftStorePackages` policy support.
```powershell
lunq-debloater preflight
lunq-debloater preflight --format json
```

#### `scan`
Enumerates installed/provisioned packages and classifies them via `DefaultGuardPolicy`.

| Flag | Description |
| :--- | :--- |
| `--risk <removable\|system\|framework\|critical>` | Filter by `RiskLevel` |
| `--provisioned` | Show only provisioned packages |
| `--search <SUBSTR>` | Case-insensitive substring filter on display name, family name, or full name |
| `--localize` | Resolve `ms-resource:` names via `SHLoadIndirectString` |
| `--icons` | Resolve PNG icon paths from `AppxManifest.xml` |
| `--sizes` | Calculate on-disk package directory sizes |

#### `presets`
- `lunq-debloater presets list` — list built-in presets (`LUNQTWEAKS`).
- `lunq-debloater presets show <ID>` — show include/exclude patterns.
- `lunq-debloater presets export <ID> <OUTPUT.json>` — export a preset to JSON.

#### `remove`
Builds a Dry-Run `RemovalPlan`, optionally prompts for confirmation, removes packages, and saves a journal.

| Arg / Flag | Default | Description |
| :--- | :--- | :--- |
| `[TARGETS...]` | — | Exact `FullName`, `FamilyName` (PFN), or wildcard patterns (`*Clipchamp*`) |
| `--preset <ID\|FILE.json>` | — | Built-in preset ID or path to a custom JSON preset file |
| `-i`, `--interactive` | `false` | Terminal checklist (`inquire::MultiSelect`; apps listed before `[Framework]` with `[arch \| version]`, early Admin check unless `--dry-run`, plus prompts for `anti-resurrection` & `Default User`; disallowed with `--format json`) |
| `--mode <safe\|expert>` | `safe` | `expert` enables `SystemNonRemovable` removal via `EndOfLife` + `TrustedInstaller` |
| `--in-use <defer\|terminate>` | `defer` | Defer locked packages until reboot or terminate their running processes |
| `--dry-run` | `false` | Print plan and exit without modifying the system |
| `-y`, `--yes` | `false` | Skip interactive confirmation (required when executing with `--format json`) |
| `--no-restore-point` | `false` | Skip creating a Windows System Restore Point |
| `--allow-store` | `false` | Allow Microsoft Store components to pass `DefaultGuardPolicy` |
| `--extra-critical <PREFIX>` | — | Additional critical prefixes to block (repeatable) |
| `--journal <PATH>` | auto | Custom journal output path (conflicts with `--no-journal`) |
| `--no-journal` | `false` | Do not save a removal journal file |
| `--anti-resurrection` | `false` | After removal, apply 26H2 Store policy for removed PFNs + `CloudContent` + 6 CDM keys and embed the revert snapshot in the journal |
| `--default-user` | `false` | With `--anti-resurrection`, also write the 6 CDM keys into `C:\Users\Default\NTUSER.DAT` |

#### `restore`
- `lunq-debloater restore --list` — list saved journals in `%LOCALAPPDATA%\LunqDebloater\journals\`.
- `lunq-debloater restore --latest` — restore from the newest saved journal (Admin required).
- `lunq-debloater restore --journal <PATH>` — restore from a specific journal JSON file (Admin required).

#### `anti-resurrection`
- `lunq-debloater anti-resurrection apply [--enterprise-policy <PFN>...] [--no-silent-apps] [--no-consumer-features] [--default-user] [--report <PATH>]`
- `lunq-debloater anti-resurrection revert --report <PATH>`

#### `onedrive`
- `lunq-debloater onedrive status` — inspect OneDrive installation, `System32`/`SysWOW64` `OneDriveSetup.exe` path, running PIDs, and `DisableFileSyncNGSC` policy state (read-only, no Admin required).
- `lunq-debloater onedrive remove [--dry-run] [--yes] [--no-restore-point] [--disable-policy] [--default-user] [--force] [--report <PATH>]` — stop running `OneDrive.exe`, run `%SystemRoot%\System32\OneDriveSetup.exe /uninstall` (with `SysWOW64` fallback; skipped if already uninstalled unless `--force` is set), optionally set `HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive\DisableFileSyncNGSC = 1` (`--disable-policy`) and remove `OneDriveSetup` from `C:\Users\Default\NTUSER.DAT\...\Run` (`--default-user`). User files in `%USERPROFILE%\OneDrive` are never deleted.
- `lunq-debloater onedrive restore [--report <PATH>] [--reinstall]` — revert saved OneDrive policy changes and/or launch `OneDriveSetup.exe` to reinstall.

### PowerShell Scripting & Pipeline Recipes

```powershell
# Parse preflight as PowerShell object
$envInfo = lunq-debloater preflight --format json | ConvertFrom-Json
if ($envInfo.supports_store_removal_policy) { "Enterprise 26H2 policy supported!" }

# Find largest removable packages
lunq-debloater scan --risk removable --localize --sizes --format json |
    ConvertFrom-Json |
    Sort-Object disk_size_bytes -Descending |
    Select-Object -First 10 family_name, disk_size_bytes

# Export, customize, and preview a preset without touching Xbox or Edge
lunq-debloater presets export LUNQTWEAKS .\custom.json
lunq-debloater remove --preset .\custom.json --extra-critical Microsoft.MicrosoftEdge.Stable --dry-run

# Automated headless execution (Admin terminal)
lunq-debloater --format json -q remove --preset LUNQTWEAKS --yes --journal .\run.json > .\result.json
```

### Semantic Exit Codes

| Code | Variant | Meaning |
| ---: | :--- | :--- |
| `0` | `Ok` | Command succeeded |
| `1` | `Error` | General error, invalid flags, or no targets matched |
| `2` | `PartialFailure` | Completed, but one or more packages failed to remove/restore |
| `3` | `ElevationRequired` | Administrator privileges required |
| `4` | `AllBlocked` | All targeted packages were blocked by `GuardPolicy` or dependency conflicts |
| `130` | `Cancelled` | Cancelled via `Ctrl+C` or declined confirmation |

---

## Using `lunq-debloater-core` as a Rust Library

```toml
# Sync core (no tokio dependency)
lunq-debloater-core = { path = "../lunq-debloater-core" }

# With optional tokio async facade (for Tauri v2 / async hosts)
lunq-debloater-core = { path = "../lunq-debloater-core", features = ["tokio"] }
```

### Synchronous `UwpEngine` Example

```rust
use std::sync::atomic::AtomicBool;
use lunq_debloater_core::{
    builtin_presets, DefaultGuardPolicy, InUsePolicy, RemovalMode, ScanOptions, UwpEngine,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let engine = UwpEngine::new()?;
    let policy = DefaultGuardPolicy::default()
        .with_extra_critical(["Microsoft.MicrosoftEdge.Stable"]);

    let packages = engine.scan(&ScanOptions {
        resolve_localized_names: true,
        resolve_icon_paths: true,
        calculate_disk_size: false,
    }, &policy)?;

    let preset = builtin_presets().into_iter().find(|p| p.id == "LUNQTWEAKS").unwrap();
    let targets = preset.match_packages(&packages);

    let plan = engine.build_plan(
        &packages,
        &targets,
        RemovalMode::Safe,
        InUsePolicy::DeferUntilReboot,
        true,
        &policy,
    )?;

    let cancel = AtomicBool::new(false);
    let report = engine.execute(&plan, |ev| {
        println!("[{:?}] {}% - {}", ev.stage, ev.percent, ev.message);
    }, &cancel)?;

    report.journal.save_to_file(std::path::Path::new("journal.json"))?;
    Ok(())
}
```

### Async `AsyncUwpEngine` Example (`tokio`)

```rust
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use lunq_debloater_core::{AsyncUwpEngine, DefaultGuardPolicy, ScanOptions, UwpEngine};

async fn scan_and_stream() -> Result<(), Box<dyn std::error::Error>> {
    let engine = AsyncUwpEngine::new(UwpEngine::new()?);
    let policy = Arc::new(DefaultGuardPolicy::default());
    let packages = engine.scan(ScanOptions::default(), policy).await?;
    println!("Found {} packages", packages.len());

    let _cancel = Arc::new(AtomicBool::new(false));
    Ok(())
}
```

### Injectable `BackendSet` Traits
For unit testing or custom host integration, use `UwpEngine::with_backends(BackendSet { ... })` with implementations of:  
`PackageBackend`, `DismBackend`, `RegistryBackend`, `PrivilegeProvider`, `ProcessBackend`, `EventLogBackend`, `RestorePointBackend`, `PreflightBackend`, and `MetadataBackend`.

---

## Building, Testing & Verification

### Prerequisites
- Rust toolchain: `stable-x86_64-pc-windows-msvc`.
- Visual Studio / Build Tools with **Desktop development with C++** and Windows 10/11 SDK (`10.0.26100.0`).

### Build & Lint Commands

In **Developer PowerShell for VS**:
```powershell
cargo fmt --all -- --check
cargo test --workspace --locked
cargo test -p lunq-debloater-core --features tokio --locked
cargo clippy -p lunq-debloater-core --all-targets --features tokio --locked -- -D warnings
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p lunq-debloater-cli   # -> target\release\lunq-debloater.exe
cargo run --example scan_demo
```

In a plain PowerShell / cmd without VS environment variables, initialize `vcvars64.bat` for your installed Visual Studio version first (for example VS 2022 Community):
```powershell
cmd.exe /c 'call "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat" >nul && cargo test --workspace --locked'
```

### 4-Level Testing Workflow

1. **Level 1 — Automated Mock Tests (29 tests on Windows / 30 on Linux, 100% safe):**  
   `cargo test --workspace` covers `GuardPolicy`, `DependencyGraph` blocking & topological ordering, Safe flow + DISM fallback + `0x80073D02` defer retry, Expert flow verifying `TrustedInstaller` reverts before WinRT, `0x80073CFA` retry + `ActivityId` Event Log lookup, elevation/cancellation, JSON journal & `Restorer`, `AntiResurrection` edition & PFN deduplication checks, preset safety invariants, CLI parsing & JSON output formatting, wildcard resolution, journal store, and exit codes. Every push and pull request is verified automatically by [GitHub Actions CI](.github/workflows/ci.yml).
2. **Level 2 — Live Read-Only Checks (no Admin required):**
   ```powershell
   $cli = ".\target\debug\lunq-debloater.exe"
   & $cli preflight
   & $cli scan --risk removable --localize --sizes
   & $cli remove --preset LUNQTWEAKS --dry-run
   & $cli remove *StartMenuExperienceHost* --dry-run   # Expect exit code 4
   & $cli remove *ZuneMusic* --yes                     # Expect exit code 3 (without Admin)
   ```
3. **Level 3 — Single Safe App Removal & Restore (elevated terminal):**  
   Test `remove *ZuneMusic*`, confirm with `Get-AppxPackage -AllUsers *ZuneMusic*`, then run `restore --list` and `restore --latest`.
4. **Level 4 — Full `Expert` & `Anti-Resurrection` Testing (Windows Sandbox / Hyper-V VM):**  
   Build `--release`, copy `target\release\lunq-debloater.exe` into **Windows Sandbox** (available on Windows 11 Pro+) or a **Hyper-V VM snapshot**, and test `--mode expert --in-use terminate -vv`, `Ctrl+C` cancellation (`exit 130`), and `anti-resurrection apply/revert`.

---

## Additional Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — threading model (`ComWorker`), `BackendSet` traits, FFI contracts, registry schemas, and future GUI integration guide.
- [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) — HRESULT decoding, `ActivityId` Event Viewer queries, exit codes, and recovery workflows.
- [SECURITY.md](SECURITY.md) — threat model, `TrustedInstaller` scoping, antivirus notes, and vulnerability reporting.
- [CONTRIBUTING.md](CONTRIBUTING.md) — build prerequisites, required checks, mock-testing rules, and preset/guard guidelines.
- [CHANGELOG.md](CHANGELOG.md) — version history and verified Windows 11 builds.
- [AGENTS.md](AGENTS.md) — hard invariants and verification rules for AI coding agents.
- [LICENSE](LICENSE) — MIT License text.

---

## License & Safety Disclaimer

Licensed under the [MIT](LICENSE) license.  
Removing system or inbox packages in `Expert` mode can affect Windows features. Always inspect the `--dry-run` plan before confirming, keep System Restore Points enabled, and validate aggressive configurations inside Windows Sandbox or a virtual machine first.
