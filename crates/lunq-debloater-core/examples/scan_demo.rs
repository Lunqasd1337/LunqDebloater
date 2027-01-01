use lunq_debloater_core::{DefaultGuardPolicy, RiskLevel, ScanOptions, UwpEngine};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let engine = UwpEngine::new()?;
    let env = engine.preflight();

    println!("=== LunqDebloater Preflight ===");
    println!("Windows Build      : {}", env.windows_build);
    println!("Windows Edition    : {}", env.windows_edition);
    println!("Elevated (Admin)   : {}", env.is_elevated);
    println!("AppXSvc running    : {}", env.appxsvc_running);
    println!("StateRepository    : {}", env.state_repository_running);
    println!("TrustedInstaller   : {}", env.trusted_installer_available);
    println!("26H2 Store Policy  : {}", env.supports_store_removal_policy);
    println!();

    let policy = DefaultGuardPolicy::default();
    let packages = engine.scan(&ScanOptions::default(), &policy)?;

    let mut removable = 0usize;
    let mut system_expert = 0usize;
    let mut critical = 0usize;
    let mut frameworks_in_use = 0usize;

    for pkg in &packages {
        match pkg.risk_level {
            RiskLevel::Removable => removable += 1,
            RiskLevel::SystemNonRemovable => system_expert += 1,
            RiskLevel::Critical => critical += 1,
            RiskLevel::FrameworkInUse => frameworks_in_use += 1,
        }
    }

    println!("=== Package Scan Summary (read-only) ===");
    println!("Total packages     : {}", packages.len());
    println!("Removable (Safe)   : {}", removable);
    println!("System (Expert)    : {}", system_expert);
    println!("Frameworks in use  : {}", frameworks_in_use);
    println!("Critical (Blocked) : {}", critical);
    println!();

    println!("Sample removable packages:");
    for pkg in packages
        .iter()
        .filter(|p| p.risk_level == RiskLevel::Removable)
        .take(10)
    {
        println!(
            "  - {} ({}) [prov={}]",
            pkg.best_display_name(),
            pkg.raw.family_name,
            pkg.raw.is_provisioned
        );
    }

    Ok(())
}
