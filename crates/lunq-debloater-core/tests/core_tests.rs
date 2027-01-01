use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lunq_debloater_core::{
    builtin_presets, AntiResurrectionConfig, BackendSet, CoreError, DefaultGuardPolicy,
    DependencyGraph, DeploymentOutcome, DismBackend, EnvironmentCheck, EventLogBackend,
    GuardPolicy, InUsePolicy, JournalEntry, MetadataBackend, OneDriveBackend,
    OneDriveRemovalOptions, OneDriveStatus, PackageBackend, PackageExecutionOutcome,
    PreflightBackend, PrivilegeProvider, ProcessBackend, RawPackageInfo, RegistryBackend,
    RegistryRoot, RemovalJournal, RemovalMode, RestoreOutcome, RestorePointBackend,
    RestorePointStatus, RiskLevel, ScanOptions, SignatureKind, UwpEngine,
    DEFAULT_USER_ONEDRIVE_VALUE, DEFAULT_USER_RUN_KEY, HRESULT_PACKAGE_IN_USE,
    HRESULT_REMOVAL_FAILED, ONEDRIVE_DISABLE_FILE_SYNC_VALUE, ONEDRIVE_POLICY_KEY,
};

fn make_pkg(
    name: &str,
    pub_hash: &str,
    sig: SignatureKind,
    is_framework: bool,
    is_provisioned: bool,
    installed_path: Option<&str>,
    deps: Vec<&str>,
) -> RawPackageInfo {
    let full_name = format!("{name}_1.0.0.0_x64__{pub_hash}");
    let family_name = format!("{name}_{pub_hash}");
    RawPackageInfo {
        full_name: full_name.clone(),
        family_name,
        name: name.to_string(),
        publisher: "CN=Test".to_string(),
        display_name: name.to_string(),
        version: "1.0.0.0".to_string(),
        architecture: "X64".to_string(),
        signature_kind: sig,
        is_framework,
        is_bundle: false,
        is_resource_package: false,
        is_optional: false,
        is_provisioned,
        provisioned_package_name: is_provisioned.then(|| full_name.clone()),
        installed_path: installed_path.map(String::from),
        logo_uri: None,
        dependencies: deps.into_iter().map(String::from).collect(),
    }
}

#[derive(Default)]
struct MockState {
    call_log: Vec<String>,
    impersonating_ti: bool,
    ti_entered_count: usize,
    saw_winrt_while_impersonating: bool,
    deprovision_outcomes: HashMap<String, DeploymentOutcome>,
    remove_queues: HashMap<String, Vec<DeploymentOutcome>>,
    register_outcome: Option<DeploymentOutcome>,
    dism_removed: Vec<String>,
    created_keys: Vec<String>,
    deleted_keys: Vec<String>,
    written_dwords: Vec<(RegistryRoot, String, String, u32)>,
    written_strings: Vec<(RegistryRoot, String, String, String)>,
    written_multi_sz: Vec<(RegistryRoot, String, String, Vec<String>)>,
    deleted_values: Vec<(RegistryRoot, String, String)>,
    dword_store: HashMap<(RegistryRoot, String, String), u32>,
    default_user_mounted: bool,
    default_user_mount_count: usize,
    event_log_queries: Vec<String>,
    terminated_dirs: Vec<String>,
    terminate_queues: HashMap<String, Vec<Vec<u32>>>,
    onedrive_status: Option<OneDriveStatus>,
    onedrive_terminated_pids: Vec<u32>,
    onedrive_setup_exit_code: i32,
    onedrive_setup_calls: Vec<(String, Vec<String>)>,
}

struct MockPackages {
    pkgs: Vec<RawPackageInfo>,
    state: Arc<Mutex<MockState>>,
}

impl PackageBackend for MockPackages {
    fn enumerate_packages(
        &self,
        _include_all_users: bool,
    ) -> Result<Vec<RawPackageInfo>, CoreError> {
        Ok(self.pkgs.clone())
    }

    fn deprovision_for_all_users(
        &self,
        family_name: &str,
        on_progress: &dyn Fn(u8),
        _cancel: &AtomicBool,
    ) -> Result<DeploymentOutcome, CoreError> {
        on_progress(100);
        let mut st = self.state.lock().unwrap();
        if st.impersonating_ti {
            st.saw_winrt_while_impersonating = true;
        }
        st.call_log.push(format!("deprovision:{family_name}"));
        Ok(st
            .deprovision_outcomes
            .get(family_name)
            .cloned()
            .unwrap_or_else(DeploymentOutcome::ok))
    }

    fn remove_package_all_users(
        &self,
        full_name: &str,
        defer_if_in_use: bool,
        on_progress: &dyn Fn(u8),
        _cancel: &AtomicBool,
    ) -> Result<DeploymentOutcome, CoreError> {
        on_progress(100);
        let mut st = self.state.lock().unwrap();
        if st.impersonating_ti {
            st.saw_winrt_while_impersonating = true;
        }
        st.call_log
            .push(format!("remove:{full_name}:defer={defer_if_in_use}"));
        if let Some(queue) = st.remove_queues.get_mut(full_name) {
            if !queue.is_empty() {
                return Ok(queue.remove(0));
            }
        }
        Ok(DeploymentOutcome::ok())
    }

    fn register_package_by_manifest(
        &self,
        manifest_path: &str,
    ) -> Result<DeploymentOutcome, CoreError> {
        let mut st = self.state.lock().unwrap();
        st.call_log.push(format!("register:{manifest_path}"));
        Ok(st
            .register_outcome
            .clone()
            .unwrap_or_else(DeploymentOutcome::ok))
    }
}

struct MockDism(Arc<Mutex<MockState>>);

impl DismBackend for MockDism {
    fn find_provisioned_name(&self, family_name: &str) -> Result<Option<String>, CoreError> {
        Ok(Some(format!("{family_name}_dism_prov")))
    }

    fn remove_provisioned_package(&self, package_name: &str) -> Result<(), CoreError> {
        let mut st = self.0.lock().unwrap();
        st.call_log.push(format!("dism_remove:{package_name}"));
        st.dism_removed.push(package_name.to_string());
        Ok(())
    }
}

struct MockRegistry {
    state: Arc<Mutex<MockState>>,
    sids: Vec<String>,
}

impl RegistryBackend for MockRegistry {
    fn list_user_sids(&self) -> Result<Vec<String>, CoreError> {
        Ok(self.sids.clone())
    }

    fn mark_deprovisioned(&self, family_name: &str) -> Result<String, CoreError> {
        let path = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned\{family_name}"
        );
        let mut st = self.state.lock().unwrap();
        assert!(st.impersonating_ti, "mark_deprovisioned must run under TI");
        st.call_log.push(format!("reg_deprov:{family_name}"));
        st.created_keys.push(path.clone());
        Ok(path)
    }

    fn mark_end_of_life(&self, sid: &str, full_name: &str) -> Result<String, CoreError> {
        let path = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife\{sid}\{full_name}"
        );
        let mut st = self.state.lock().unwrap();
        assert!(st.impersonating_ti, "mark_end_of_life must run under TI");
        st.call_log.push(format!("reg_eol:{sid}:{full_name}"));
        st.created_keys.push(path.clone());
        Ok(path)
    }

    fn delete_key_tree(&self, hklm_subkey: &str) -> Result<(), CoreError> {
        let mut st = self.state.lock().unwrap();
        st.deleted_keys.push(hklm_subkey.to_string());
        Ok(())
    }

    fn read_dword(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
    ) -> Result<Option<u32>, CoreError> {
        let st = self.state.lock().unwrap();
        Ok(st
            .dword_store
            .get(&(root, subkey.to_string(), value_name.to_string()))
            .copied())
    }

    fn write_dword(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        data: u32,
    ) -> Result<(), CoreError> {
        let mut st = self.state.lock().unwrap();
        st.written_dwords
            .push((root, subkey.to_string(), value_name.to_string(), data));
        st.dword_store
            .insert((root, subkey.to_string(), value_name.to_string()), data);
        Ok(())
    }

    fn write_string(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        data: &str,
    ) -> Result<(), CoreError> {
        let mut st = self.state.lock().unwrap();
        st.written_strings.push((
            root,
            subkey.to_string(),
            value_name.to_string(),
            data.to_string(),
        ));
        Ok(())
    }

    fn write_multi_sz(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        items: &[String],
    ) -> Result<(), CoreError> {
        let mut st = self.state.lock().unwrap();
        st.written_multi_sz.push((
            root,
            subkey.to_string(),
            value_name.to_string(),
            items.to_vec(),
        ));
        Ok(())
    }

    fn delete_value(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
    ) -> Result<(), CoreError> {
        let mut st = self.state.lock().unwrap();
        st.deleted_values
            .push((root, subkey.to_string(), value_name.to_string()));
        st.dword_store
            .remove(&(root, subkey.to_string(), value_name.to_string()));
        Ok(())
    }

    fn with_default_user_hive(
        &self,
        f: &mut dyn FnMut(&str) -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        {
            let mut st = self.state.lock().unwrap();
            st.default_user_mounted = true;
            st.default_user_mount_count += 1;
        }
        let res = f("MockDefaultUser");
        self.state.lock().unwrap().default_user_mounted = false;
        res
    }
}

struct MockPrivilege(Arc<Mutex<MockState>>);

impl PrivilegeProvider for MockPrivilege {
    fn run_as_trusted_installer(
        &self,
        f: &mut dyn FnMut() -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        {
            let mut st = self.0.lock().unwrap();
            st.impersonating_ti = true;
            st.ti_entered_count += 1;
            st.call_log.push("ti_enter".to_string());
        }
        let res = f();
        {
            let mut st = self.0.lock().unwrap();
            st.impersonating_ti = false;
            st.call_log.push("ti_revert".to_string());
        }
        res
    }
}

struct MockProcesses(Arc<Mutex<MockState>>);

impl ProcessBackend for MockProcesses {
    fn terminate_processes_in_dir(&self, dir_path: &str) -> Result<Vec<u32>, CoreError> {
        let mut st = self.0.lock().unwrap();
        st.call_log.push(format!("terminate:{dir_path}"));
        st.terminated_dirs.push(dir_path.to_string());
        if let Some(queue) = st.terminate_queues.get_mut(dir_path) {
            if !queue.is_empty() {
                return Ok(queue.remove(0));
            }
        }
        Ok(vec![4242])
    }
}

struct MockEventLog(Arc<Mutex<MockState>>);

impl EventLogBackend for MockEventLog {
    fn query_appx_deployment_events(&self, activity_id: &str, _max_events: usize) -> Vec<String> {
        let mut st = self.0.lock().unwrap();
        st.event_log_queries.push(activity_id.to_string());
        vec![format!("EventID 401: Deployment error for {activity_id}")]
    }
}

struct MockRestorePoint;

impl RestorePointBackend for MockRestorePoint {
    fn create_restore_point(&self, _description: &str) -> RestorePointStatus {
        RestorePointStatus::Created { sequence_number: 7 }
    }
}

struct MockPreflight(EnvironmentCheck);

impl PreflightBackend for MockPreflight {
    fn check_environment(&self) -> EnvironmentCheck {
        self.0.clone()
    }
}

struct MockMetadata;

impl MetadataBackend for MockMetadata {
    fn resolve_localized_name(&self, raw: &RawPackageInfo) -> Option<String> {
        Some(format!("Localized: {}", raw.name))
    }

    fn resolve_icon_path(&self, _raw: &RawPackageInfo) -> Option<String> {
        None
    }

    fn calculate_disk_size(&self, _installed_path: &str) -> Option<u64> {
        Some(1024)
    }
}

struct MockOneDrive(Arc<Mutex<MockState>>);

impl OneDriveBackend for MockOneDrive {
    fn detect_status(&self) -> OneDriveStatus {
        let st = self.0.lock().unwrap();
        st.onedrive_status.clone().unwrap_or_else(|| OneDriveStatus {
            installed: true,
            setup_exe_path: Some(r"C:\Windows\System32\OneDriveSetup.exe".to_string()),
            install_paths: vec![r"C:\Program Files\Microsoft OneDrive\OneDrive.exe".to_string()],
            running_pids: vec![7777],
            policy_disabled: false,
        })
    }

    fn terminate_onedrive(&self) -> Result<Vec<u32>, CoreError> {
        let mut st = self.0.lock().unwrap();
        st.call_log.push("onedrive_terminate".to_string());
        if st.onedrive_terminated_pids.is_empty() {
            Ok(vec![7777])
        } else {
            Ok(st.onedrive_terminated_pids.clone())
        }
    }

    fn run_setup(
        &self,
        setup_exe: &str,
        args: &[&str],
        _timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<i32, CoreError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }
        let mut st = self.0.lock().unwrap();
        let owned_args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        st.call_log.push(format!(
            "onedrive_setup:{setup_exe}:{}",
            owned_args.join(" ")
        ));
        st.onedrive_setup_calls
            .push((setup_exe.to_string(), owned_args));
        Ok(st.onedrive_setup_exit_code)
    }
}

fn default_env(elevated: bool, enterprise: bool) -> EnvironmentCheck {
    EnvironmentCheck {
        is_elevated: elevated,
        can_impersonate_trusted_installer: elevated,
        windows_build: 26200,
        windows_edition: if enterprise {
            "Enterprise".to_string()
        } else {
            "Professional".to_string()
        },
        supports_store_removal_policy: enterprise,
        appxsvc_running: true,
        state_repository_running: true,
        trusted_installer_available: true,
    }
}

fn build_engine(
    pkgs: Vec<RawPackageInfo>,
    env: EnvironmentCheck,
    state: Arc<Mutex<MockState>>,
) -> UwpEngine {
    let backends = BackendSet {
        packages: Arc::new(MockPackages {
            pkgs,
            state: Arc::clone(&state),
        }),
        dism: Arc::new(MockDism(Arc::clone(&state))),
        registry: Arc::new(MockRegistry {
            state: Arc::clone(&state),
            sids: vec!["S-1-5-18".to_string(), "S-1-5-21-1001".to_string()],
        }),
        privileges: Arc::new(MockPrivilege(Arc::clone(&state))),
        processes: Arc::new(MockProcesses(Arc::clone(&state))),
        event_log: Arc::new(MockEventLog(Arc::clone(&state))),
        restore_point: Arc::new(MockRestorePoint),
        preflight: Arc::new(MockPreflight(env)),
        metadata: Arc::new(MockMetadata),
        onedrive: Arc::new(MockOneDrive(Arc::clone(&state))),
    };
    UwpEngine::with_backends(backends)
}

#[test]
fn guard_classifies_critical_system_and_store_packages() {
    let policy = DefaultGuardPolicy::default();
    let start = make_pkg(
        "Microsoft.Windows.StartMenuExperienceHost",
        "cw5n1h2txyewy",
        SignatureKind::System,
        false,
        false,
        Some(r"C:\Windows\SystemApps\StartMenu"),
        vec![],
    );
    let sys_app = make_pkg(
        "Microsoft.SomeInboxTool",
        "cw5n1h2txyewy",
        SignatureKind::System,
        false,
        true,
        Some(r"C:\Windows\SystemApps\SomeInboxTool"),
        vec![],
    );
    let store_app = make_pkg(
        "Clipchamp.Clipchamp",
        "yxz26nhyzhsrt",
        SignatureKind::Store,
        false,
        true,
        Some(r"C:\Program Files\WindowsApps\Clipchamp"),
        vec![],
    );
    let graph =
        DependencyGraph::from_packages(&[start.clone(), sys_app.clone(), store_app.clone()]);

    let (r_start, _) = policy.classify(&start, &graph);
    assert_eq!(r_start, RiskLevel::Critical);
    assert!(policy.allow_in_mode(r_start, RemovalMode::Safe).is_err());
    assert!(policy.allow_in_mode(r_start, RemovalMode::Expert).is_err());

    let (r_sys, _) = policy.classify(&sys_app, &graph);
    assert_eq!(r_sys, RiskLevel::SystemNonRemovable);
    assert!(policy.allow_in_mode(r_sys, RemovalMode::Safe).is_err());
    assert!(policy.allow_in_mode(r_sys, RemovalMode::Expert).is_ok());

    let (r_store, _) = policy.classify(&store_app, &graph);
    assert_eq!(r_store, RiskLevel::Removable);
    assert!(policy.allow_in_mode(r_store, RemovalMode::Safe).is_ok());
}

#[test]
fn dependency_graph_blocks_framework_in_use_and_orders_when_both_selected() {
    let fw = make_pkg(
        "Microsoft.VCLibs.140.00",
        "8wekyb3d8bbwe",
        SignatureKind::Store,
        true,
        false,
        None,
        vec![],
    );
    let app = make_pkg(
        "Clipchamp.Clipchamp",
        "yxz26nhyzhsrt",
        SignatureKind::Store,
        false,
        false,
        None,
        vec![&fw.full_name],
    );

    let state = Arc::new(Mutex::new(MockState::default()));
    let engine = build_engine(
        vec![fw.clone(), app.clone()],
        default_env(true, false),
        state,
    );
    let policy = DefaultGuardPolicy::default();
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();

    // Selecting only the framework must block it.
    let plan_fw_only = engine
        .build_plan(
            &scanned,
            std::slice::from_ref(&fw.full_name),
            RemovalMode::Safe,
            InUsePolicy::DeferUntilReboot,
            false,
            &policy,
        )
        .unwrap();
    assert!(plan_fw_only.items.is_empty());
    assert_eq!(plan_fw_only.blocked.len(), 1);
    assert!(plan_fw_only.blocked[0]
        .reason
        .contains("Dependency conflict"));

    // Selecting both must succeed and remove app BEFORE framework.
    let plan_both = engine
        .build_plan(
            &scanned,
            &[fw.full_name.clone(), app.full_name.clone()],
            RemovalMode::Safe,
            InUsePolicy::DeferUntilReboot,
            false,
            &policy,
        )
        .unwrap();
    assert!(plan_both.blocked.is_empty());
    assert_eq!(plan_both.items.len(), 2);
    assert_eq!(plan_both.items[0].full_name, app.full_name);
    assert_eq!(plan_both.items[1].full_name, fw.full_name);
}

#[test]
fn safe_executor_deprovisions_first_uses_dism_fallback_and_retries_in_use() {
    let app = make_pkg(
        "Clipchamp.Clipchamp",
        "yxz26nhyzhsrt",
        SignatureKind::Store,
        false,
        true,
        Some(r"C:\Program Files\WindowsApps\Clipchamp"),
        vec![],
    );

    let state = Arc::new(Mutex::new(MockState::default()));
    {
        let mut st = state.lock().unwrap();
        st.deprovision_outcomes.insert(
            app.family_name.clone(),
            DeploymentOutcome::failed(0x80073CFA, Some(0x80073CFA), "WinRT deprov failed"),
        );
        st.remove_queues.insert(
            app.full_name.clone(),
            vec![
                DeploymentOutcome::failed(
                    HRESULT_PACKAGE_IN_USE,
                    Some(HRESULT_PACKAGE_IN_USE),
                    "in use",
                ),
                DeploymentOutcome::ok(),
            ],
        );
    }

    let engine = build_engine(
        vec![app.clone()],
        default_env(true, false),
        Arc::clone(&state),
    );
    let policy = DefaultGuardPolicy::default();
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();
    let plan = engine
        .build_plan(
            &scanned,
            std::slice::from_ref(&app.full_name),
            RemovalMode::Safe,
            InUsePolicy::TerminateRunning,
            true,
            &policy,
        )
        .unwrap();

    let cancel = AtomicBool::new(false);
    let report = engine.execute(&plan, |_| {}, &cancel).unwrap();

    assert_eq!(
        report.restore_point,
        RestorePointStatus::Created { sequence_number: 7 }
    );
    assert_eq!(report.results.len(), 1);
    let res = &report.results[0];
    assert!(res.dism_fallback_used);
    assert_eq!(res.outcome, PackageExecutionOutcome::DeferredUntilReboot);
    assert_eq!(res.terminated_pids, vec![4242]);

    let st = state.lock().unwrap();
    let deprov_idx = st
        .call_log
        .iter()
        .position(|c| c.starts_with("deprovision:"))
        .unwrap();
    let dism_idx = st
        .call_log
        .iter()
        .position(|c| c.starts_with("dism_remove:"))
        .unwrap();
    let remove_idx = st
        .call_log
        .iter()
        .position(|c| c.starts_with("remove:"))
        .unwrap();
    assert!(deprov_idx < dism_idx && dism_idx < remove_idx);
}

#[test]
fn expert_mode_reverts_trusted_installer_before_calling_winrt() {
    let sys_app = make_pkg(
        "Microsoft.SomeInboxTool",
        "cw5n1h2txyewy",
        SignatureKind::System,
        false,
        false,
        Some(r"C:\Windows\SystemApps\SomeInboxTool"),
        vec![],
    );

    let state = Arc::new(Mutex::new(MockState::default()));
    let engine = build_engine(
        vec![sys_app.clone()],
        default_env(true, false),
        Arc::clone(&state),
    );
    let policy = DefaultGuardPolicy::default();
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();
    let plan = engine
        .build_plan(
            &scanned,
            std::slice::from_ref(&sys_app.full_name),
            RemovalMode::Expert,
            InUsePolicy::DeferUntilReboot,
            false,
            &policy,
        )
        .unwrap();

    let cancel = AtomicBool::new(false);
    let report = engine.execute(&plan, |_| {}, &cancel).unwrap();
    assert_eq!(report.results[0].outcome, PackageExecutionOutcome::Removed);
    assert!(report.results[0].end_of_life_applied);

    let st = state.lock().unwrap();
    assert!(!st.saw_winrt_while_impersonating);
    assert_eq!(st.ti_entered_count, 1);

    let ti_revert_idx = st.call_log.iter().position(|c| c == "ti_revert").unwrap();
    let remove_idx = st
        .call_log
        .iter()
        .position(|c| c.starts_with("remove:"))
        .unwrap();
    assert!(ti_revert_idx < remove_idx);
}

#[test]
fn expert_mode_retries_with_end_of_life_on_0x80073cfa_and_logs_activity_id() {
    let app = make_pkg(
        "Microsoft.StubbornApp",
        "8wekyb3d8bbwe",
        SignatureKind::Store,
        false,
        false,
        None,
        vec![],
    );
    let state = Arc::new(Mutex::new(MockState::default()));
    state.lock().unwrap().remove_queues.insert(
        app.full_name.clone(),
        vec![
            DeploymentOutcome::failed(
                HRESULT_REMOVAL_FAILED,
                Some(HRESULT_REMOVAL_FAILED),
                "blocked",
            ),
            DeploymentOutcome::failed(0x80004005, Some(0x80004005), "still failing")
                .with_activity_id(Some("{11111111-2222-3333-4444-555555555555}".to_string())),
        ],
    );

    let engine = build_engine(
        vec![app.clone()],
        default_env(true, false),
        Arc::clone(&state),
    );
    let policy = DefaultGuardPolicy::default();
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();
    let plan = engine
        .build_plan(
            &scanned,
            std::slice::from_ref(&app.full_name),
            RemovalMode::Expert,
            InUsePolicy::DeferUntilReboot,
            false,
            &policy,
        )
        .unwrap();

    let report = engine
        .execute(&plan, |_| {}, &AtomicBool::new(false))
        .unwrap();
    assert!(report.results[0].end_of_life_applied);
    match &report.results[0].outcome {
        PackageExecutionOutcome::Failed {
            hresult,
            activity_id,
            event_log,
            ..
        } => {
            assert_eq!(*hresult, Some(0x80004005));
            assert_eq!(
                activity_id.as_deref(),
                Some("{11111111-2222-3333-4444-555555555555}")
            );
            assert_eq!(event_log.len(), 1);
        }
        other => panic!("Expected Failed outcome, got {other:?}"),
    }
    assert!(!state.lock().unwrap().saw_winrt_while_impersonating);
}

#[test]
fn requires_elevation_and_respects_cancel_flag() {
    let app = make_pkg(
        "Clipchamp.Clipchamp",
        "yxz26nhyzhsrt",
        SignatureKind::Store,
        false,
        false,
        None,
        vec![],
    );
    let policy = DefaultGuardPolicy::default();

    // Not elevated -> ElevationRequired.
    let engine_no_admin = build_engine(
        vec![app.clone()],
        default_env(false, false),
        Arc::new(Mutex::new(MockState::default())),
    );
    let scanned = engine_no_admin
        .scan(&ScanOptions::default(), &policy)
        .unwrap();
    let plan = engine_no_admin
        .build_plan(
            &scanned,
            std::slice::from_ref(&app.full_name),
            RemovalMode::Safe,
            InUsePolicy::DeferUntilReboot,
            false,
            &policy,
        )
        .unwrap();
    let err = engine_no_admin
        .execute(&plan, |_| {}, &AtomicBool::new(false))
        .unwrap_err();
    assert!(matches!(err, CoreError::ElevationRequired { .. }));

    // Cancelled -> Cancelled.
    let engine_admin = build_engine(
        vec![app],
        default_env(true, false),
        Arc::new(Mutex::new(MockState::default())),
    );
    let cancel = AtomicBool::new(true);
    let err = engine_admin.execute(&plan, |_| {}, &cancel).unwrap_err();
    assert!(matches!(err, CoreError::Cancelled));
    assert!(cancel.load(Ordering::Relaxed));
}

#[test]
fn journal_round_trips_and_restorer_cleans_keys() {
    let mut journal = RemovalJournal::new(26200);
    journal.push(JournalEntry {
        timestamp_unix: 1_700_000_000,
        full_name: "Clipchamp.Clipchamp_1.0.0.0_x64__yxz26nhyzhsrt".to_string(),
        family_name: "Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string(),
        display_name: "Clipchamp".to_string(),
        manifest_path: None,
        created_registry_keys: vec![
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned\Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string(),
        ],
        used_expert_mode: true,
        outcome: PackageExecutionOutcome::Removed,
    });

    let json = journal.to_json().unwrap();
    let loaded = RemovalJournal::from_json(&json).unwrap();
    assert_eq!(loaded, journal);

    let state = Arc::new(Mutex::new(MockState::default()));
    let engine = build_engine(vec![], default_env(true, false), Arc::clone(&state));
    let outcomes = engine.restore_journal(&loaded);
    assert_eq!(outcomes.len(), 1);
    match &outcomes[0].1 {
        RestoreOutcome::NeedsRedownload {
            family_name,
            store_uri,
            winget_hint,
        } => {
            assert_eq!(family_name, "Clipchamp.Clipchamp_yxz26nhyzhsrt");
            assert_eq!(
                store_uri,
                "ms-windows-store://pdp/?PFN=Clipchamp.Clipchamp_yxz26nhyzhsrt"
            );
            assert!(winget_hint.contains("winget install"));
        }
        other => panic!("Expected NeedsRedownload, got {other:?}"),
    }
    assert!(!state.lock().unwrap().deleted_keys.is_empty());
}

#[test]
fn anti_resurrection_respects_windows_edition_and_presets_filter_xbox() {
    use lunq_debloater_core::{
        anti_resurrection::{
            CLOUD_CONTENT_POLICY_KEY, CONTENT_DELIVERY_KEY, STORE_REMOVAL_POLICY_KEY,
        },
        CLOUD_CONTENT_VALUES, CONTENT_DELIVERY_VALUES,
    };

    let cfg = AntiResurrectionConfig {
        apply_enterprise_store_policy: true,
        disable_silent_installed_apps: true,
        disable_consumer_features: true,
        apply_to_default_user: true,
    };

    // Pro edition skips enterprise policy.
    let pro_state = Arc::new(Mutex::new(MockState::default()));
    let pro_engine = build_engine(vec![], default_env(true, false), Arc::clone(&pro_state));
    let pro_rep = pro_engine
        .apply_anti_resurrection(&["Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string()], &cfg)
        .unwrap();
    assert!(!pro_rep.enterprise_policy_applied);
    assert!(pro_rep.enterprise_policy_skipped_reason.is_some());
    assert!(pro_rep.consumer_features_disabled);
    assert!(pro_rep.silent_installed_apps_disabled);
    assert!(pro_rep.default_user_applied);

    // Enterprise edition writes exact ADMX static subkeys + DynamicRemovalList + snapshot backups.
    let ent_state = Arc::new(Mutex::new(MockState::default()));
    {
        let mut st = ent_state.lock().unwrap();
        // Seed distinct pre-existing values to verify exact revert.
        st.dword_store.insert(
            (
                RegistryRoot::Hkcu,
                CONTENT_DELIVERY_KEY.to_string(),
                "ContentDeliveryAllowed".to_string(),
            ),
            1,
        );
        st.dword_store.insert(
            (
                RegistryRoot::Hkcu,
                CONTENT_DELIVERY_KEY.to_string(),
                "SoftLandingEnabled".to_string(),
            ),
            0,
        );
        st.dword_store.insert(
            (
                RegistryRoot::Hklm,
                format!(r"MockDefaultUser\{CONTENT_DELIVERY_KEY}"),
                "SilentInstalledAppsEnabled".to_string(),
            ),
            1,
        );
    }

    let ent_engine = build_engine(vec![], default_env(true, true), Arc::clone(&ent_state));
    let ent_rep = ent_engine
        .apply_anti_resurrection(
            &[
                "Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string(),
                "Contoso.CustomApp_1234567890abc".to_string(),
            ],
            &cfg,
        )
        .unwrap();
    assert!(ent_rep.enterprise_policy_applied);
    assert_eq!(
        ent_rep.enterprise_policy_static_pfns,
        vec!["Clipchamp.Clipchamp_yxz26nhyzhsrt"]
    );
    assert_eq!(
        ent_rep.enterprise_policy_dynamic_pfns,
        vec!["Contoso.CustomApp_1234567890abc"]
    );
    assert!(ent_rep.default_user_applied);
    assert_eq!(
        ent_rep.dword_backups.len(),
        CLOUD_CONTENT_VALUES.len() + CONTENT_DELIVERY_VALUES.len() * 2
    );

    {
        let st = ent_state.lock().unwrap();
        assert!(!st.default_user_mounted);
        assert_eq!(st.default_user_mount_count, 1);

        // Enabled = 1 and static <PFN>\RemovePackage = 1
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hklm,
                STORE_REMOVAL_POLICY_KEY.to_string(),
                "Enabled".to_string()
            )),
            Some(&1)
        );
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hklm,
                format!(r"{STORE_REMOVAL_POLICY_KEY}\Clipchamp.Clipchamp_yxz26nhyzhsrt"),
                "RemovePackage".to_string()
            )),
            Some(&1)
        );
        // Custom PFN written to DynamicRemovalList (REG_MULTI_SZ)
        assert_eq!(
            st.written_multi_sz,
            vec![(
                RegistryRoot::Hklm,
                STORE_REMOVAL_POLICY_KEY.to_string(),
                "DynamicRemovalList".to_string(),
                vec!["Contoso.CustomApp_1234567890abc".to_string()]
            )]
        );
        // Both CloudContent values set to 1 (including fixed DisableCloudOptimizedContent=1)
        for &val in CLOUD_CONTENT_VALUES {
            assert_eq!(
                st.dword_store.get(&(
                    RegistryRoot::Hklm,
                    CLOUD_CONTENT_POLICY_KEY.to_string(),
                    val.to_string()
                )),
                Some(&1)
            );
        }
        // All 6 ContentDeliveryManager values set to 0 in HKCU and Default User hive
        for &val in CONTENT_DELIVERY_VALUES {
            assert_eq!(
                st.dword_store.get(&(
                    RegistryRoot::Hkcu,
                    CONTENT_DELIVERY_KEY.to_string(),
                    val.to_string()
                )),
                Some(&0)
            );
            assert_eq!(
                st.dword_store.get(&(
                    RegistryRoot::Hklm,
                    format!(r"MockDefaultUser\{CONTENT_DELIVERY_KEY}"),
                    val.to_string()
                )),
                Some(&0)
            );
        }
    }

    // Exact revert restores previous values and removes previously absent values.
    ent_engine.revert_anti_resurrection(&ent_rep).unwrap();
    {
        let st = ent_state.lock().unwrap();
        assert!(!st.default_user_mounted);
        assert_eq!(st.default_user_mount_count, 2);
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hkcu,
                CONTENT_DELIVERY_KEY.to_string(),
                "ContentDeliveryAllowed".to_string()
            )),
            Some(&1)
        );
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hkcu,
                CONTENT_DELIVERY_KEY.to_string(),
                "SoftLandingEnabled".to_string()
            )),
            Some(&0)
        );
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hkcu,
                CONTENT_DELIVERY_KEY.to_string(),
                "FeatureManagementEnabled".to_string()
            )),
            None
        );
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hklm,
                format!(r"MockDefaultUser\{CONTENT_DELIVERY_KEY}"),
                "SilentInstalledAppsEnabled".to_string()
            )),
            Some(&1)
        );
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hklm,
                CLOUD_CONTENT_POLICY_KEY.to_string(),
                "DisableCloudOptimizedContent".to_string()
            )),
            None
        );
        assert!(st
            .deleted_keys
            .contains(&STORE_REMOVAL_POLICY_KEY.to_string()));
    }

    // Gaming preset matches bloat while excluding Xbox/Store.
    let bloat = make_pkg(
        "Microsoft.BingNews",
        "8wekyb3d8bbwe",
        SignatureKind::Store,
        false,
        true,
        None,
        vec![],
    );
    let xbox = make_pkg(
        "Microsoft.XboxApp",
        "8wekyb3d8bbwe",
        SignatureKind::Store,
        false,
        true,
        None,
        vec![],
    );
    let store = make_pkg(
        "Microsoft.WindowsStore",
        "8wekyb3d8bbwe",
        SignatureKind::Store,
        false,
        true,
        None,
        vec![],
    );
    let policy = DefaultGuardPolicy::default();
    let engine = build_engine(
        vec![bloat.clone(), xbox, store],
        default_env(true, false),
        ent_state,
    );
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();

    let lunqtweaks = builtin_presets()
        .into_iter()
        .find(|p| p.id == "LUNQTWEAKS")
        .unwrap();
    assert!(lunqtweaks.remove_onedrive);
    let matched = lunqtweaks.match_packages(&scanned);
    assert_eq!(matched, vec![bloat.full_name]);
}

#[test]
fn restore_journal_reverts_embedded_anti_resurrection_before_entries() {
    use lunq_debloater_core::anti_resurrection::{
        CLOUD_CONTENT_POLICY_KEY, CONTENT_DELIVERY_KEY, STORE_REMOVAL_POLICY_KEY,
    };

    let cfg = AntiResurrectionConfig {
        apply_enterprise_store_policy: true,
        disable_silent_installed_apps: true,
        disable_consumer_features: true,
        apply_to_default_user: false,
    };

    let state = Arc::new(Mutex::new(MockState::default()));
    state.lock().unwrap().dword_store.insert(
        (
            RegistryRoot::Hkcu,
            CONTENT_DELIVERY_KEY.to_string(),
            "SilentInstalledAppsEnabled".to_string(),
        ),
        1,
    );

    let engine = build_engine(vec![], default_env(true, true), Arc::clone(&state));
    let ar_report = engine
        .apply_anti_resurrection(&["Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string()], &cfg)
        .unwrap();

    let mut journal = RemovalJournal::new(26300);
    journal.anti_resurrection = Some(ar_report);
    journal.push(JournalEntry {
        timestamp_unix: 1_700_000_001,
        full_name: "Clipchamp.Clipchamp_1.0.0.0_x64__yxz26nhyzhsrt".to_string(),
        family_name: "Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string(),
        display_name: "Clipchamp".to_string(),
        manifest_path: None,
        created_registry_keys: vec![],
        used_expert_mode: false,
        outcome: PackageExecutionOutcome::Removed,
    });

    // Verify JSON round-trip preserves embedded anti_resurrection report.
    let loaded = RemovalJournal::from_json(&journal.to_json().unwrap()).unwrap();
    assert!(loaded.anti_resurrection.is_some());

    let outcomes = engine.restore_journal(&loaded);
    assert_eq!(outcomes.len(), 1);
    assert!(matches!(
        outcomes[0].1,
        RestoreOutcome::NeedsRedownload { .. }
    ));

    let st = state.lock().unwrap();
    assert!(st
        .deleted_keys
        .contains(&STORE_REMOVAL_POLICY_KEY.to_string()));
    assert_eq!(
        st.dword_store.get(&(
            RegistryRoot::Hkcu,
            CONTENT_DELIVERY_KEY.to_string(),
            "SilentInstalledAppsEnabled".to_string(),
        )),
        Some(&1)
    );
    assert_eq!(
        st.dword_store.get(&(
            RegistryRoot::Hklm,
            CLOUD_CONTENT_POLICY_KEY.to_string(),
            "DisableCloudOptimizedContent".to_string(),
        )),
        None
    );
    // STORE_REMOVAL_POLICY_KEY must be deleted before the entry's Deprovisioned key.
    let policy_del_idx = st
        .deleted_keys
        .iter()
        .position(|k| k == STORE_REMOVAL_POLICY_KEY)
        .unwrap();
    let entry_deprov_idx = st
        .deleted_keys
        .iter()
        .position(|k| k.ends_with(r"\Deprovisioned\Clipchamp.Clipchamp_yxz26nhyzhsrt"))
        .unwrap();
    assert!(policy_del_idx < entry_deprov_idx);
}

#[test]
fn journal_from_json_rejects_invalid_payload() {
    let err = RemovalJournal::from_json("{ not valid json").unwrap_err();
    assert!(matches!(err, CoreError::Serialization(_)));
}

#[test]
fn anti_resurrection_deduplicates_pfns_and_ignores_blank_entries() {
    let cfg = AntiResurrectionConfig {
        apply_enterprise_store_policy: true,
        disable_silent_installed_apps: false,
        disable_consumer_features: false,
        apply_to_default_user: false,
    };

    let state = Arc::new(Mutex::new(MockState::default()));
    let engine = build_engine(vec![], default_env(true, true), state);
    let report = engine
        .apply_anti_resurrection(
            &[
                "  ".to_string(),
                "clipchamp.clipchamp_yxz26nhyzhsrt".to_string(),
                "Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string(),
                "Custom.App_12345".to_string(),
                "custom.app_12345".to_string(),
            ],
            &cfg,
        )
        .unwrap();

    assert!(report.enterprise_policy_applied);
    assert_eq!(
        report.enterprise_policy_static_pfns,
        vec!["Clipchamp.Clipchamp_yxz26nhyzhsrt".to_string()]
    );
    assert_eq!(
        report.enterprise_policy_dynamic_pfns,
        vec!["Custom.App_12345".to_string()]
    );
}

#[test]
fn defer_policy_probes_immediate_removal_and_reports_deferred_on_in_use() {
    let app = make_pkg(
        "MicrosoftWindows.Client.WebExperience",
        "cw5n1h2txyewy",
        SignatureKind::Store,
        false,
        false,
        Some(r"C:\Program Files\WindowsApps\WebExperience"),
        vec![],
    );

    let state = Arc::new(Mutex::new(MockState::default()));
    state.lock().unwrap().remove_queues.insert(
        app.full_name.clone(),
        vec![
            DeploymentOutcome::failed(
                HRESULT_PACKAGE_IN_USE,
                Some(HRESULT_PACKAGE_IN_USE),
                "in use",
            ),
            DeploymentOutcome::ok(),
        ],
    );

    let engine = build_engine(
        vec![app.clone()],
        default_env(true, false),
        Arc::clone(&state),
    );
    let policy = DefaultGuardPolicy::default();
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();
    let plan = engine
        .build_plan(
            &scanned,
            std::slice::from_ref(&app.full_name),
            RemovalMode::Safe,
            InUsePolicy::DeferUntilReboot,
            false,
            &policy,
        )
        .unwrap();

    let report = engine
        .execute(&plan, |_| {}, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(report.results.len(), 1);
    assert_eq!(
        report.results[0].outcome,
        PackageExecutionOutcome::DeferredUntilReboot
    );

    let st = state.lock().unwrap();
    assert_eq!(
        st.call_log,
        vec![
            format!("remove:{}:defer=false", app.full_name),
            format!("remove:{}:defer=true", app.full_name),
        ]
    );
}

#[test]
fn terminate_policy_pre_terminates_coupled_packages_and_retries_respawned_pid() {
    let widgets_rt = make_pkg(
        "Microsoft.WidgetsPlatformRuntime",
        "8wekyb3d8bbwe",
        SignatureKind::Store,
        false,
        false,
        Some(r"C:\Program Files\WindowsApps\WidgetsPlatformRuntime"),
        vec![],
    );
    let web_exp = make_pkg(
        "MicrosoftWindows.Client.WebExperience",
        "cw5n1h2txyewy",
        SignatureKind::Store,
        false,
        false,
        Some(r"C:\Program Files\WindowsApps\WebExperience"),
        vec![],
    );

    let state = Arc::new(Mutex::new(MockState::default()));
    {
        let mut st = state.lock().unwrap();
        // Pre-pass kills PID 1001, Step C sees nothing, 0x80073D02 retry kills respawned PID 2002.
        st.terminate_queues.insert(
            r"C:\Program Files\WindowsApps\WidgetsPlatformRuntime".to_string(),
            vec![vec![1001], vec![], vec![2002]],
        );
        st.terminate_queues.insert(
            r"C:\Program Files\WindowsApps\WebExperience".to_string(),
            vec![vec![3003], vec![]],
        );
        st.remove_queues.insert(
            widgets_rt.full_name.clone(),
            vec![
                DeploymentOutcome::failed(
                    HRESULT_PACKAGE_IN_USE,
                    Some(HRESULT_PACKAGE_IN_USE),
                    "respawned",
                ),
                DeploymentOutcome::ok(),
            ],
        );
    }

    let engine = build_engine(
        vec![widgets_rt.clone(), web_exp.clone()],
        default_env(true, false),
        Arc::clone(&state),
    );
    let policy = DefaultGuardPolicy::default();
    let scanned = engine.scan(&ScanOptions::default(), &policy).unwrap();
    let plan = engine
        .build_plan(
            &scanned,
            &[widgets_rt.full_name.clone(), web_exp.full_name.clone()],
            RemovalMode::Safe,
            InUsePolicy::TerminateRunning,
            false,
            &policy,
        )
        .unwrap();

    let report = engine
        .execute(&plan, |_| {}, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(report.results.len(), 2);
    assert_eq!(report.results[0].outcome, PackageExecutionOutcome::Removed);
    assert_eq!(report.results[0].terminated_pids, vec![1001, 2002]);
    assert_eq!(report.results[1].outcome, PackageExecutionOutcome::Removed);
    assert_eq!(report.results[1].terminated_pids, vec![3003]);

    let st = state.lock().unwrap();
    let first_remove_idx = st
        .call_log
        .iter()
        .position(|c| c.starts_with("remove:"))
        .unwrap();
    let pre_term_web_idx = st
        .call_log
        .iter()
        .position(|c| c == r"terminate:C:\Program Files\WindowsApps\WebExperience")
        .unwrap();
    assert!(
        pre_term_web_idx < first_remove_idx,
        "WebExperience processes must be pre-terminated before removing WidgetsPlatformRuntime"
    );
}

#[test]
fn onedrive_remove_stops_process_runs_uninstall_applies_policies_and_reverts_cleanly() {
    let state = Arc::new(Mutex::new(MockState::default()));
    state.lock().unwrap().dword_store.insert(
        (
            RegistryRoot::Hklm,
            ONEDRIVE_POLICY_KEY.to_string(),
            ONEDRIVE_DISABLE_FILE_SYNC_VALUE.to_string(),
        ),
        0,
    );

    let engine = build_engine(vec![], default_env(true, false), Arc::clone(&state));
    let opts = OneDriveRemovalOptions {
        create_restore_point: true,
        disable_policy: true,
        clean_default_user_run: true,
        force_uninstall: false,
    };

    let plan = engine.plan_onedrive_removal(&opts);
    assert!(plan
        .actions
        .iter()
        .any(|a| a.contains(r"C:\Windows\System32\OneDriveSetup.exe /uninstall")));
    assert!(plan
        .warnings
        .iter()
        .any(|w| w.contains(r"%USERPROFILE%\OneDrive")));

    let report = engine
        .remove_onedrive(&opts, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        report.restore_point,
        RestorePointStatus::Created { sequence_number: 7 }
    );
    assert!(report.uninstalled);
    assert_eq!(report.uninstall_exit_code, Some(0));
    assert_eq!(report.terminated_pids, vec![7777]);
    assert!(report.policy_disabled);
    assert!(report.default_user_cleaned);
    assert_eq!(report.dword_backups.len(), 1);
    assert_eq!(report.dword_backups[0].previous, Some(0));

    {
        let st = state.lock().unwrap();
        let term_idx = st
            .call_log
            .iter()
            .position(|c| c == "onedrive_terminate")
            .unwrap();
        let setup_idx = st
            .call_log
            .iter()
            .position(|c| c.starts_with("onedrive_setup:"))
            .unwrap();
        assert!(term_idx < setup_idx);
        assert_eq!(
            st.onedrive_setup_calls,
            vec![(
                r"C:\Windows\System32\OneDriveSetup.exe".to_string(),
                vec!["/uninstall".to_string()],
            )]
        );
        assert_eq!(st.default_user_mount_count, 1);
        assert!(!st.default_user_mounted);
        assert!(st.deleted_values.contains(&(
            RegistryRoot::Hklm,
            format!(r"MockDefaultUser\{DEFAULT_USER_RUN_KEY}"),
            DEFAULT_USER_ONEDRIVE_VALUE.to_string(),
        )));
        assert_eq!(
            st.dword_store.get(&(
                RegistryRoot::Hklm,
                ONEDRIVE_POLICY_KEY.to_string(),
                ONEDRIVE_DISABLE_FILE_SYNC_VALUE.to_string(),
            )),
            Some(&1)
        );
    }

    assert!(engine.onedrive_status().policy_disabled);

    // Reverting restores the exact previous DWORD (0).
    engine.revert_onedrive_policies(&report).unwrap();
    assert!(!engine.onedrive_status().policy_disabled);
    assert_eq!(
        state.lock().unwrap().dword_store.get(&(
            RegistryRoot::Hklm,
            ONEDRIVE_POLICY_KEY.to_string(),
            ONEDRIVE_DISABLE_FILE_SYNC_VALUE.to_string(),
        )),
        Some(&0)
    );

    // Reinstall invokes OneDriveSetup.exe without /uninstall.
    let (exe, code) = engine.reinstall_onedrive(&AtomicBool::new(false)).unwrap();
    assert_eq!(exe, r"C:\Windows\System32\OneDriveSetup.exe");
    assert_eq!(code, 0);
}

#[test]
fn onedrive_remove_requires_elevation_handles_missing_setup_and_nonzero_exit() {
    let opts = OneDriveRemovalOptions {
        create_restore_point: false,
        disable_policy: false,
        clean_default_user_run: false,
        force_uninstall: false,
    };

    // Non-elevated -> ElevationRequired.
    let engine_no_admin = build_engine(
        vec![],
        default_env(false, false),
        Arc::new(Mutex::new(MockState::default())),
    );
    let err = engine_no_admin
        .remove_onedrive(&opts, &AtomicBool::new(false))
        .unwrap_err();
    assert!(matches!(err, CoreError::ElevationRequired { .. }));

    // Missing OneDriveSetup.exe (while installed) -> Platform error when no policy steps requested.
    let state_missing = Arc::new(Mutex::new(MockState {
        onedrive_status: Some(OneDriveStatus {
            installed: true,
            ..Default::default()
        }),
        ..Default::default()
    }));
    let engine_missing = build_engine(vec![], default_env(true, false), state_missing);
    let err = engine_missing
        .remove_onedrive(&opts, &AtomicBool::new(false))
        .unwrap_err();
    assert!(matches!(err, CoreError::Platform(_)));

    // Non-zero exit code from OneDriveSetup.exe /uninstall -> Platform error (and skips policy write).
    let state_fail = Arc::new(Mutex::new(MockState {
        onedrive_setup_exit_code: 5,
        ..Default::default()
    }));
    let engine_fail = build_engine(vec![], default_env(true, false), Arc::clone(&state_fail));
    let err = engine_fail
        .remove_onedrive(
            &OneDriveRemovalOptions {
                create_restore_point: false,
                disable_policy: true,
                clean_default_user_run: false,
                force_uninstall: false,
            },
            &AtomicBool::new(false),
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Platform(_)));
    assert!(state_fail.lock().unwrap().written_dwords.is_empty());
}

#[test]
fn onedrive_remove_skips_uninstall_when_already_uninstalled_unless_forced() {
    let already_gone = OneDriveStatus {
        installed: false,
        setup_exe_path: Some(r"C:\Windows\System32\OneDriveSetup.exe".to_string()),
        install_paths: vec![],
        running_pids: vec![],
        policy_disabled: false,
    };

    let state = Arc::new(Mutex::new(MockState {
        onedrive_status: Some(already_gone),
        ..Default::default()
    }));
    let engine = build_engine(vec![], default_env(true, false), Arc::clone(&state));

    // No policies & not installed -> empty plan and clean no-op without calling setup.
    let noop_opts = OneDriveRemovalOptions::default();
    let noop_plan = engine.plan_onedrive_removal(&noop_opts);
    assert!(noop_plan.actions.is_empty());
    let noop_report = engine
        .remove_onedrive(&noop_opts, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(noop_report.restore_point, RestorePointStatus::Skipped);
    assert!(!noop_report.uninstalled);
    assert!(state.lock().unwrap().onedrive_setup_calls.is_empty());

    // Policy-only when already uninstalled -> applies policy without running OneDriveSetup.exe.
    let policy_opts = OneDriveRemovalOptions {
        create_restore_point: false,
        disable_policy: true,
        clean_default_user_run: false,
        force_uninstall: false,
    };
    let policy_plan = engine.plan_onedrive_removal(&policy_opts);
    assert_eq!(policy_plan.actions.len(), 1);
    assert!(policy_plan.actions[0].contains(ONEDRIVE_DISABLE_FILE_SYNC_VALUE));
    let policy_report = engine
        .remove_onedrive(&policy_opts, &AtomicBool::new(false))
        .unwrap();
    assert!(!policy_report.uninstalled);
    assert!(policy_report.policy_disabled);
    assert!(state.lock().unwrap().onedrive_setup_calls.is_empty());

    // Explicit --force -> runs OneDriveSetup.exe /uninstall anyway.
    let force_opts = OneDriveRemovalOptions {
        create_restore_point: false,
        disable_policy: false,
        clean_default_user_run: false,
        force_uninstall: true,
    };
    let force_report = engine
        .remove_onedrive(&force_opts, &AtomicBool::new(false))
        .unwrap();
    assert!(force_report.uninstalled);
    assert_eq!(state.lock().unwrap().onedrive_setup_calls.len(), 1);
}

#[cfg(not(windows))]
#[test]
fn native_engine_new_returns_platform_error_on_non_windows() {
    let err = match UwpEngine::new() {
        Ok(_) => panic!("expected Platform error on non-Windows"),
        Err(err) => err,
    };
    assert!(matches!(err, CoreError::Platform(_)));
}
