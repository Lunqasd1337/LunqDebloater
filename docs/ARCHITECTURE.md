# Architecture Reference

Technical design guide for contributors and for building future frontends (such as `crates/lunq-debloater-ui`) on top of `lunq-debloater-core`.

---

## 1. Crate Dependency Graph

```text
lunq-debloater-cli  ──┐
                      ├──► lunq-debloater-core ──► windows 0.58 (WinRT/Win32)
lunq-debloater-ui*  ──┘         │
                                └── (optional feature `tokio`) ──► AsyncUwpEngine
```

`*` Planned frontend crate. Neither `lunq-debloater-cli` nor a future `lunq-debloater-ui` touches WinRT, DISM, `TrustedInstaller`, or `AppxAllUserStore` directly — every OS interaction goes through `UwpEngine` / `AsyncUwpEngine`.

---

## 2. Threading & Apartment Model (`ComWorker`)

Windows UI frameworks (WinUI, WebView2/Tauri v2, `winit`/`egui`, `iced`, Slint) typically initialize their UI thread as a **COM Single-Threaded Apartment (`STA`)**. Blocking on WinRT `IAsyncOperationWithProgress` inside an `STA` thread risks deadlocks and UI freezes. Meanwhile, `ImpersonateLoggedOnUser` is **thread-scoped**, so calling it on a shared `tokio` worker thread risks leaking `TrustedInstaller` privileges into unrelated async tasks.

`native/com_worker.rs` solves both problems simultaneously:
- Spawns a single named OS thread (`"lunq-com-mta"`).
- Calls `CoInitializeEx(None, COINIT_MULTITHREADED)` on startup with a RAII `ComGuard` calling `CoUninitialize()` on shutdown.
- Executes closures sent over `std::sync::mpsc::Sender` and waits synchronously via `Arc<(Mutex<Option<R>>, Condvar)>`.
- Shares one `Arc<ComWorker>` between `NativePackageBackend` and `NativePrivilegeProvider`.

**Key invariant:** `ImpersonationGuard` is created and dropped *inside* the closure submitted by `NativePrivilegeProvider::run_as_trusted_installer`, guaranteeing `RevertToSelf()` executes on the exact same OS thread before the next WinRT call runs.

---

## 3. Injectable Backend Traits (`backend.rs`)

All OS side effects sit behind 9 `Send + Sync` traits bundled into `BackendSet`:

| Trait | Production Implementation | Responsibility |
| :--- | :--- | :--- |
| `PackageBackend` | `NativePackageBackend` (`winrt_pm.rs`) | Enumerate, deprovision, remove, register via WinRT `PackageManager` |
| `DismBackend` | `NativeDismBackend` (`dism_ffi.rs`) | Lazy `dismapi.dll` fallback for provisioned package removal |
| `RegistryBackend` | `NativeRegistryBackend` (`registry_store.rs`) | Profile SID enumeration, `AppxAllUserStore`, policy keys |
| `PrivilegeProvider` | `NativePrivilegeProvider` (`privilege.rs`) | Short RAII `TrustedInstaller` impersonation scope |
| `ProcessBackend` | `NativeProcessBackend` (`process_mgr.rs`) | Terminate processes whose image path lies in `InstalledPath\` |
| `EventLogBackend` | `NativeEventLogBackend` (`event_log.rs`) | `EvtQuery` / `EvtRender` correlation by `ActivityId` |
| `RestorePointBackend` | `NativeRestorePointBackend` (`restore_point.rs`) | `srclient.dll` `SRSetRestorePointW` |
| `PreflightBackend` | `NativePreflightBackend` (`preflight.rs`) | Elevation, build, edition, SCM service checks |
| `MetadataBackend` | `NativeMetadataBackend` (`manifest_meta.rs`) | `SHLoadIndirectString`, icon resolver, recursive disk size |

`UwpEngine::with_backends(BackendSet)` enables deterministic mock testing (`tests/core_tests.rs`) and can also power a GUI "demo mode" on non-destructive data.

---

## 4. Guard Policy & Dependency Graph

### Classification Precedence (`guard/mod.rs`)
1. `CRITICAL_PACKAGE_PREFIXES` (`guard/rules_26h2.rs`) → `RiskLevel::Critical` (blocked in `Safe` and `Expert`).
2. `extra_critical_prefixes` (host overrides) → `RiskLevel::Critical`.
3. `STORE_PACKAGE_PREFIXES` when `!allow_store_removal` → `RiskLevel::Critical`.
4. `pkg.is_framework && !graph.dependents_of(full_name).is_empty()` → `RiskLevel::FrameworkInUse`.
5. `SignatureKind::System` or path containing `\Windows\SystemApps\` → `RiskLevel::SystemNonRemovable` (blocked in `Safe`, allowed in `Expert`).
6. Everything else → `RiskLevel::Removable`.

### Dependency Resolution (`guard/dep_graph.rs` & `planner.rs`)
- Builds `forward` (`full_name -> dependencies`) and `reverse` (`dependency -> dependents`) adjacency maps.
- `build_plan()` runs a fixed-point loop: if a selected framework still has any dependent outside `accepted_set`, it is moved to `plan.blocked` with a dependency conflict message (and the loop repeats to catch cascading cases).
- Remaining accepted targets are ordered using **Kahn's algorithm** (`BTreeSet` tie-breaking) so dependent apps are always emitted **before** the frameworks they require.

---

## 5. `execute_plan()` State Machine (`executor.rs`)

```text
preflight.is_elevated == false ──► Err(CoreError::ElevationRequired)
         │
         ▼
create_restore_point == true ──► srclient.dll::SRSetRestorePointW (soft fail: DisabledBySystem)
         │
         ▼
if TerminateRunning && items.len() > 1:
  pre-terminate processes across all planned items (TerminateProcess + WaitForSingleObject)
         │
         ▼
for each item in plan.items:
  if cancel.load() ──► Err(CoreError::Cancelled)
  [A] DeprovisionWinRt? ──► PackageManager::DeprovisionPackageForAllUsersAsync
         └─ on failure ──► lazy dismapi.dll::DismRemoveProvisionedAppxPackage
  [B] MarkAppxAllUserStore? (Expert + SystemNonRemovable)
         └─ run_as_trusted_installer { Deprovisioned\<PFN>, EndOfLife\<SID>\<FullName> } -> RevertToSelf
  [C] InUsePolicy::TerminateRunning?
         └─ terminate_processes_in_dir(installed_path) (skip PID 0, PID 4, self; wait for exit)
  [D] RemovePackageWithOptionsAsync(full_name, RemoveForAllUsers)  # immediate first
         ├─ Expert + 0x80073CFA & ![B] yet ──► run [B] -> retry [D] once
         ├─ TerminateRunning + 0x80073D02 & new PID killed ──► retry [D] immediate once
         ├─ 0x80073D02 ──► retry [D] with DeferRemovalWhenPackagesAreInUse -> DeferredUntilReboot
         └─ on final failure ──► EvtQuery(ActivityId) -> PackageExecutionOutcome::Failed
  [E] Append JournalEntry to RemovalJournal
```

---

## 6. Dynamic FFI Contracts

### `dismapi.dll` (`native/dism_ffi.rs`)
- Loaded lazily via `LoadLibraryW` / `GetProcAddress` only when WinRT deprovisioning fails — zero startup overhead on normal runs.
- `DismApi` RAII `Drop` calls `DismShutdown` and `FreeLibrary`.
- `DismSession` RAII `Drop` calls `DismCloseSession`.

### `srclient.dll` (`native/restore_point.rs`)
- Uses `#[repr(C, packed(1))]` for `RestorePointInfoW` and `StateMgrStatus` to match Windows `SrRestorePtApi.h`.
- Fields are copied to local variables before creating references to prevent unaligned-reference UB (`E0793`).

---

## 7. Registry Schemas

### `AppxAllUserStore` (`native/registry_store.rs`)
- `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned\<PFN>`
- `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife\<SID>\<PackageFullName>`
  - Populated for `S-1-5-18` and every `S-1-5-21-*` subkey under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList`.

### Opt-In `AntiResurrection` (`anti_resurrection.rs`)
- `HKLM\SOFTWARE\Policies\Microsoft\Windows\Appx\RemoveDefaultMicrosoftStorePackages` (Enterprise/Education build `>= 26100` only, exact `AppxPackageManager.admx` schema):
  - `Enabled = DWORD(1)`
  - `<PFN>\RemovePackage = DWORD(1)` for the 25 built-in ADMX PFNs (`ADMX_KNOWN_STORE_PFNS`)
  - `DynamicRemovalList = REG_MULTI_SZ` for custom PFNs
- `HKLM\SOFTWARE\Policies\Microsoft\Windows\CloudContent`:
  - `DisableWindowsConsumerFeatures = DWORD(1)`
  - `DisableCloudOptimizedContent = DWORD(1)`
- `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\ContentDeliveryManager` (and optionally `C:\Users\Default\NTUSER.DAT` via RAII `RegLoadKeyW`/`RegUnLoadKeyW` when `--default-user` is set):
  - `ContentDeliveryAllowed = DWORD(0)`
  - `FeatureManagementEnabled = DWORD(0)`
  - `OemPreInstalledAppsEnabled = DWORD(0)`
  - `PreInstalledAppsEnabled = DWORD(0)`
  - `SilentInstalledAppsEnabled = DWORD(0)`
  - `SoftLandingEnabled = DWORD(0)`
- Pre-apply DWORD snapshots are saved in `AntiResurrectionReport::dword_backups` for exact `revert_anti_resurrection`.
- When invoked via `lunq-debloater remove --anti-resurrection`, the report is embedded directly in `RemovalJournal::anti_resurrection` and automatically reverted by `restore_journal()` **before** restoring individual entries.

### Microsoft OneDrive (`onedrive.rs` & `native/onedrive.rs`)
- Separate from WinRT `PackageManager` because OneDrive is a Win32 application.
- `NativeOneDriveBackend` resolves `%SystemRoot%\System32\OneDriveSetup.exe` (falling back to `%SystemRoot%\SysWOW64\OneDriveSetup.exe`), stops running `OneDrive.exe` processes (`TerminateProcess` + `WaitForSingleObject`), and runs `OneDriveSetup.exe /uninstall` directly with `CREATE_NO_WINDOW`, timeout, and `AtomicBool` cancellation.
- Optional policies:
  - `HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive\DisableFileSyncNGSC = DWORD(1)` (snapshotted in `OneDriveReport::dword_backups` for exact `revert_onedrive_policies`).
  - Removes `OneDriveSetup` from `C:\Users\Default\NTUSER.DAT\SOFTWARE\Microsoft\Windows\CurrentVersion\Run` via `RegistryBackend::with_default_user_hive`.
- Never deletes user data in `%USERPROFILE%\OneDrive`.

---

## 8. Integrating a Future `crates/lunq-debloater-ui`

All public DTOs (`PackageInfo`, `RemovalPlan`, `ProgressEvent`, `ExecutionReport`, `RemovalJournal`, `Preset`, `EnvironmentCheck`, `RestoreOutcome`, `AntiResurrectionReport`) derive `serde::{Serialize, Deserialize}`.

- **Tauri v2 (async):** depend on `lunq-debloater-core` with `features = ["tokio"]`, store `AsyncUwpEngine` in Tauri managed state, pass a `tokio::sync::mpsc::UnboundedSender<ProgressEvent>` forwarding events via `app_handle.emit("lunq://progress", event)`.
- **Pure Rust GUI (`egui`, `iced`, `Slint`):** depend on `lunq-debloater-core` without `tokio`, run `engine.execute()` on a background `std::thread::spawn` sending `ProgressEvent` over `std::sync::mpsc`, and trigger cancellation via a shared `Arc<AtomicBool>`.
- **UAC:** attach a Windows `requireAdministrator` manifest to the GUI executable, or start as `asInvoker` and inspect `engine.preflight().is_elevated` before mutating operations.
