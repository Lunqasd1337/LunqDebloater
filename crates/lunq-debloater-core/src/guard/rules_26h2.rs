/// Windows 11 (24H2–26H2) package name prefixes considered critical for OS stability.
/// Removal of matching packages is blocked by `DefaultGuardPolicy` in both Safe and Expert modes.
pub const CRITICAL_PACKAGE_PREFIXES: &[&str] = &[
    "Microsoft.Windows.StartMenuExperienceHost",
    "Microsoft.Windows.ShellExperienceHost",
    "windows.immersivecontrolpanel",
    "Microsoft.Windows.SecHealthUI",
    "Microsoft.Windows.CloudExperienceHost",
    "Microsoft.AAD.BrokerPlugin",
    "Microsoft.AccountsControl",
    "Microsoft.LockApp",
    "Microsoft.Windows.CBSPreview",
    "Microsoft.Windows.OOBENetworkCaptivePortal",
    "Microsoft.Windows.OOBENetworkConnectionFlow",
    "Microsoft.Windows.AssignedAccessLockApp",
    "Microsoft.Windows.CapturePicker",
    "Microsoft.CredDialogHost",
    "Microsoft.ECApp",
    "Microsoft.BioEnrollment",
    "Microsoft.Windows.PinningConfirmationDialog",
    "Microsoft.Windows.XGpuEjectDialog",
    "MicrosoftWindows.UndockedDevKit",
    "Microsoft.DesktopAppInstaller",
];

/// Package name prefixes protected in Safe mode unless explicitly opted into removal.
pub const STORE_PACKAGE_PREFIXES: &[&str] = &[
    "Microsoft.WindowsStore",
    "Microsoft.StorePurchaseApp",
];
