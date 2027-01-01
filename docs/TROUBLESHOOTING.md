# Troubleshooting & Recovery Guide

Diagnostics, HRESULT decoding, CLI exit code explanations, and recovery procedures for **LunqDebloater** on Windows 11 (24H2–26H2).

---

## 1. Common HRESULT & Win32 Error Codes

| Code | Name | Likely Cause | Recommended Action |
| :--- | :--- | :--- | :--- |
| `0x80070005` | `E_ACCESSDENIED` | Non-elevated terminal, restricted sandbox, or `AppXSVC` RPC rejection | Run from an elevated **Windows Terminal (Administrator)**. Inside restricted sandboxes, `AppXSVC` may deny even read-only enumeration. |
| `0x80073CF3` | Dependency conflict | A package/framework is still referenced by another installed package | Let `DependencyGraph` order removals automatically, or include all dependent apps in the same removal plan. |
| `0x80073CFA` | Removal failed | Package is flagged as `NonRemovable` / inbox or blocked by deployment state | Verify it is not critical, then retry with `--mode expert` inside a VM/Sandbox if intentional. Inspect the logged `ActivityId` in Event Viewer. |
| `0x80073D02` | Package in use | Background process holds open files inside the package directory | Default `defer` policy retries automatically with `DeferRemovalWhenPackagesAreInUse` (`DeferredUntilReboot`) — reboot to finish removal. Or use `--in-use terminate`. |
| `1058` | `ERROR_SERVICE_DISABLED` | Windows System Restore / System Protection is disabled on the OS drive | Reported safely as `RestorePointStatus::DisabledBySystem`. Enable System Protection in `sysdm.cpl` if you want automatic restore points. |

---

## 2. Inspecting AppX Deployment Events by `ActivityId`

When removal fails, `lunq-debloater` captures `ActivityId` and queries `Microsoft-Windows-AppXDeploymentServer/Operational` automatically. To inspect full event details manually:

### PowerShell
```powershell
$aid = "{11111111-2222-3333-4444-555555555555}"
Get-WinEvent -LogName "Microsoft-Windows-AppXDeploymentServer/Operational" `
    -FilterXPath "*[System[Correlation[@ActivityID='$aid']]]" |
    Select-Object TimeCreated, Id, LevelDisplayName, Message |
    Format-List
```

### Event Viewer
1. Open `eventvwr.msc`.
2. Navigate to **Applications and Services Logs → Microsoft → Windows → AppXDeploymentServer → Operational**.
3. Filter or search for the `ActivityId` reported by `lunq-debloater`.

---

## 3. CLI Exit Codes

| Exit Code | Meaning | How to Fix |
| ---: | :--- | :--- |
| `0` | Success | No action needed. |
| `1` | General error / invalid arguments | Check `-vv` stderr output; ensure targets, preset paths, or journal paths exist. |
| `2` | Partial failure | Inspect the summary table or JSON `report.results` for failed entries and `ActivityId`. |
| `3` | `ElevationRequired` | Re-run the command from **Windows Terminal (Administrator)**. |
| `4` | `AllBlocked` | Every selected package was protected by `GuardPolicy` or had unselected framework dependents. Run with `--dry-run` to view the block reason. |
| `130` | `Cancelled` | Execution was aborted via `Ctrl+C` or declined confirmation prompt. |

---

## 4. Recovering Removed Packages

### Option A: Soft Restore from Journal (Recommended First Step)
```powershell
# List saved journals (%LOCALAPPDATA%\LunqDebloater\journals\)
lunq-debloater restore --list

# Restore the most recent run (Administrator terminal)
lunq-debloater restore --latest

# Or restore a specific journal file
lunq-debloater restore --journal "C:\path\to\journal-1766900000.json"
```

- If the package manifest is still staged on disk (`SystemApps` / `WindowsApps`), `lunq-debloater` re-registers it directly (`Reregistered`).
- If Microsoft Store files were purged, it prints `NeedsRedownload` with direct `winget` and `ms-windows-store://` reinstall commands.

### Option B: Reinstall via `winget` or Microsoft Store
```powershell
# Replace <PFN> with the Package Family Name printed by restore
winget install --id Microsoft.ZuneMusic_8wekyb3d8bbwe --source msstore

# Or open the Microsoft Store page directly
Start-Process "ms-windows-store://pdp/?PFN=Microsoft.ZuneMusic_8wekyb3d8bbwe"
```

### Option C: Revert `AntiResurrection` Policies
If you previously enabled opt-in policies and want Windows to allow Store/default installs again:
```powershell
lunq-debloater anti-resurrection revert --report .\ar.json
```

### Option D: Manual `AppxAllUserStore` Cleanup
If an app remains blocked from reinstalling and no journal exists:
1. Open `regedit.exe` (or elevated PowerShell).
2. Remove the matching subkey from:
   - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned\<PFN>`
   - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife\<SID>\<FullName>`
3. Reinstall via `winget`, Microsoft Store, or `Add-AppxPackage -Register`.

### Option E: Windows System Restore Point
If `lunq-debloater` created a restore point before an `Expert` removal (`Restore Point: Created (seq #N)`), open **`rstrui.exe`** and roll back to **"LunqDebloater UWP Removal"**.

---

## 5. Build & Toolchain Issues

### `error: linker 'link.exe' not found`
Plain PowerShell does not load Visual Studio C++ paths automatically. Either:
- Open **Developer PowerShell for VS**, or
- Call `vcvars64.bat` before running `cargo`:
  ```powershell
  cmd.exe /c 'call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" >nul && cargo build -p lunq-debloater-cli'
  ```

### `Could not resolve host: index.crates.io`
If dependencies are already cached locally after `cargo fetch`, append `--offline` to `cargo check` / `cargo test` / `cargo build` / `cargo clippy`.
