# Security Policy

## Supported Platforms & Versions

| Component | Version | Supported OS |
| :--- | :--- | :--- |
| `lunq-debloater-core` | `0.1.x` | Windows 11 24H2–26H2 (build `26100+`; verified on build `26300` Enterprise) |
| `lunq-debloater-cli` | `0.1.x` | Windows 11 24H2–26H2 (build `26100+`) |

Older Windows versions may run `Safe` mode WinRT APIs, but `CRITICAL_PACKAGE_PREFIXES` and `RemoveDefaultMicrosoftStorePackages` policy checks specifically target Windows 11 24H2–26H2.

---

## Threat Model & Security Boundaries

`LunqDebloater` is a local system administration tool. Because it interacts with privileged Windows deployment APIs, its security boundaries are explicit:

### 1. Explicit Elevation (`asInvoker`)
- `lunq-debloater.exe` does **not** embed a `requireAdministrator` manifest.
- Read-only commands (`--help`, `preflight`, `scan`, `presets`, `remove --dry-run`) execute with standard user privileges.
- Mutating commands (`remove` without `--dry-run`, `restore`, `anti-resurrection apply/revert` for `HKLM` keys) verify `GetTokenInformation(TokenElevation)` and abort with exit code `3` (`ElevationRequired`) when not elevated.

### 2. Scoped `TrustedInstaller` Impersonation (`Expert` Mode Only)
- `SeDebugPrivilege` and `TrustedInstaller` token impersonation (`native/privilege.rs`) are invoked **only** when explicitly running `RemovalMode::Expert` for `SystemNonRemovable` packages (or retrying after `0x80073CFA`), or when cleaning `Expert`-created registry keys during `restore`.
- Impersonation runs on the dedicated `ComWorker` MTA thread inside a strict RAII `ImpersonationGuard` whose `Drop` unconditionally calls `RevertToSelf()`.
- Impersonation is scoped **strictly** to writing/deleting keys under `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\{Deprovisioned, EndOfLife}`.
- WinRT `PackageManager` calls **never** run while impersonating `TrustedInstaller`.

### 3. Explicit Non-Goals & Protections
- **Never modifies `StateRepository-Machine.srd` directly** (avoids database corruption and broken Windows Update / Sysprep).
- **Process termination safety (`InUsePolicy::TerminateRunning`)**: skips PID `0`, PID `4`, and the current process ID, and only targets executables strictly inside the target package's `InstalledPath\`.
- **Guard policy defaults**: core shell/security packages (`CRITICAL_PACKAGE_PREFIXES`) are blocked in both `Safe` and `Expert` modes; Microsoft Store (`Microsoft.WindowsStore`, `Microsoft.StorePurchaseApp`) is protected unless `--allow-store` / `allow_store_removal` is explicitly enabled.

### 4. What Is **Not** Considered a Vulnerability
- System instability caused by an administrator intentionally running `--mode expert`, `--allow-store`, or custom `GuardPolicy` overrides on inbox components.
- Inability to remove packages when invoked without Administrator elevation.
- Antivirus heuristics triggered solely by API usage described below.

---

## Antivirus / Windows Defender False Positives

Security software may occasionally flag binaries that combine:
- `AdjustTokenPrivileges` (`SeDebugPrivilege`)
- `OpenProcessToken` / `DuplicateTokenEx` / `ImpersonateLoggedOnUser`
- `CreateToolhelp32Snapshot` / `TerminateProcess`
- Dynamic loading of `dismapi.dll` / `srclient.dll`

Every such call exists solely for the documented native Windows deployment workflows in `crates/lunq-debloater-core/src/native/`. Users who want full assurance should build from source using the pinned `Cargo.lock`:

```powershell
cargo build --release -p lunq-debloater-cli --locked
```

---

## Reporting a Vulnerability

If you discover a security vulnerability (for example: privilege escalation beyond the documented scope, impersonation leak past `RevertToSelf`, command/path injection in manifest or registry handling, or unintended bypass of `DefaultGuardPolicy`):

1. **Do not** open a public issue with exploit details.
2. Report privately to the repository maintainer via your private contact channel or GitHub Security Advisories (once hosted).
3. Include:
   - Affected crate/version (`lunq-debloater-core` / `lunq-debloater-cli`)
   - Windows build and edition (`lunq-debloater preflight --format json`)
   - Minimal reproduction steps and expected vs actual behavior
   - Impact assessment

Maintainers will acknowledge reports promptly and coordinate a fix before public disclosure.
