// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionMonitor's constructor and systemReady startMonitoring path. Its synchronized
//! tables remain on this same object that ConnectivityService queries for LISTEN.

use crate::bpf::BpfNetMaps;
use binder::SpIBinder;
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_context_sdk::{ContentObserverChange, ContentUri, NativeContentObserverTransport};
use native_settings_int_sdk::NativeSettingsIntClient;
use native_context_sdk::{Context as NativeApplicationContext, PackageManager as NativeContextPackageManager, UserManager as NativeContextUserManager};
use native_handler_runtime::{current_thread_tid, CallbackFailure, Handler, HandlerThread};
use native_context_sdk::IntentFilter;
use native_monitor_client::Monitor;
use native_netd_client::{NetdCallError, NetdClient};
use native_context_sdk::SystemConfigManager;
use native_util_local_log::LocalLog;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

const PERMISSION_NONE: i32 = 0;
const PERMISSION_NETWORK: i32 = 1;
const PERMISSION_SYSTEM: i32 = 2;
const PERMISSION_INTERNET: i32 = 4;
const PERMISSION_UPDATE_DEVICE_STATS: i32 = 8;
const GET_PERMISSIONS: i64 = 0x1000;
const GRANTED: i32 = 2;
const PER_USER_RANGE: i32 = 100_000;
const SDK_SANDBOX_OFFSET: i32 = 10_000;
const TAG: &str = "PermissionMonitor";
const RESTRICTED_SETTING: &str = "uids_allowed_on_restricted_networks";
const PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const EXTERNAL_AVAILABLE: &str = "android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE";
const USER_ADDED: &str = "android.intent.action.USER_ADDED";
const USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const INTERNET: &str = "android.permission.INTERNET";
const UPDATE_DEVICE_STATS: &str = "android.permission.UPDATE_DEVICE_STATS";
const CHANGE_NETWORK_STATE: &str = "android.permission.CHANGE_NETWORK_STATE";
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";
const NETWORK_STACK: &str = "android.permission.NETWORK_STACK";
const USE_RESTRICTED: &str = "android.permission.CONNECTIVITY_USE_RESTRICTED_NETWORKS";

fn app_id(uid: i32) -> i32 { uid % PER_USER_RANGE }
fn sandbox_uid(uid: i32) -> Option<i32> {
    (10_000..=19_999).contains(&app_id(uid)).then_some(uid.wrapping_add(SDK_SANDBOX_OFFSET))
}
fn null_manager(name: &'static str) -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some(name)))
}
fn status_failure(status: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(status)
}
fn has_permission(package: &native_context_sdk::InstalledPackageInfo,
    permission: &str) -> bool {
    let (Some(names), Some(flags)) = (&package.requestedPermissions,
        &package.requestedPermissionsFlags) else { return false; };
    names.iter().position(|name| name.as_deref() == Some(permission))
        .and_then(|index| flags.get(index))
        .map_or(false, |flags| (*flags & GRANTED) != 0)
}
fn traffic_permission_mask(package: &native_context_sdk::InstalledPackageInfo) -> i32 {
    let (Some(names), Some(flags)) = (&package.requestedPermissions,
        &package.requestedPermissionsFlags) else { return PERMISSION_NONE; };
    names.iter().zip(flags).fold(PERMISSION_NONE, |mut mask, (name, flags)| {
        if flags & GRANTED != 0 {
            if name.as_deref() == Some(INTERNET) { mask |= PERMISSION_INTERNET; }
            if name.as_deref() == Some(UPDATE_DEVICE_STATS) {
                mask |= PERMISSION_UPDATE_DEVICE_STATS;
            }
        }
        mask
    })
}
fn package_network_permission(package: &native_context_sdk::InstalledPackageInfo,
    allowed: &BTreeSet<i32>) -> Result<i32, CallbackFailure> {
    let carryover = package.hasApplicationInfo &&
        ((package.applicationTargetSdkVersion < 29 &&
            (package.applicationIsVendor || package.applicationIsOem ||
                package.applicationIsProduct)) ||
         (app_id(package.applicationUid) == 1_000 &&
             native_framework::native_build_version::device_initial_sdk_int().map_err(|error|
                 CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))? < 29));
    if carryover || (package.hasApplicationInfo && allowed.contains(&package.applicationUid))
        || has_permission(package, MAINLINE_NETWORK_STACK)
        || has_permission(package, NETWORK_STACK)
        || has_permission(package, USE_RESTRICTED) {
        Ok(PERMISSION_SYSTEM)
    } else if has_permission(package, CHANGE_NETWORK_STATE) {
        Ok(PERMISSION_NETWORK)
    } else { Ok(PERMISSION_NONE) }
}
fn read_allowed_restricted_uids(settings: &NativeSettingsIntClient)
    -> Result<BTreeSet<i32>, CallbackFailure> {
    let Some(encoded) = settings.global_string(RESTRICTED_SETTING)? else {
        return Ok(BTreeSet::new());
    };
    if encoded.is_empty() { return Ok(BTreeSet::new()); }
    let mut pieces: Vec<&str> = encoded.split(';').collect();
    while pieces.last() == Some(&"") { pieces.pop(); }
    pieces.into_iter().map(|piece| piece.parse::<i32>().map_err(CallbackFailure::new)).collect()
}

#[derive(Default)]
struct PermissionState {
    users: BTreeSet<i32>,
    all_apps: BTreeSet<i32>,
    allowed_restricted_uids: BTreeSet<i32>,
    users_traffic_permissions: BTreeMap<i32, BTreeMap<i32, i32>>,
}

// Context retains the three accepted AMS filters. ContentService retains the same observer
// Binder; these local leases are kept with the original PermissionMonitor for its lifetime.
struct Registrations {
    _all_users_context: NativeApplicationContext,
    _receiver_object: NativeBroadcastReceiverObject,
    _observer: Arc<NativeContentObserverTransport>,
}

struct IntentReceiver(Weak<PermissionMonitor>);
impl NativeBroadcastReceiver for IntentReceiver {
    fn on_receive(&self, _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference) -> Result<(), ReceiverCallbackError> {
        // Registration is real. These deliveries must not silently mutate only a partial
        // permission table while the Package/VPN callback producers are being connected.
        let action = delivery.intent.action.as_deref();
        match action {
            Some(PACKAGE_ADDED | PACKAGE_REMOVED) => {
                let owner = self.0.upgrade().ok_or_else(||
                    ReceiverCallbackError::Diagnostic(
                        "PermissionMonitor was released before receiver delivery".to_owned()))?;
                let uid = delivery.intent.extra_uid.unwrap_or(-1);
                let package = delivery.intent.data.scheme_specific_part.as_deref();
                let outcome = if action == Some(PACKAGE_ADDED) {
                    owner.on_package_added(package, uid)
                } else { owner.on_package_removed(uid) };
                outcome.map_err(ReceiverCallbackError::Original)
            },
            Some(EXTERNAL_AVAILABLE) => {
                let owner = self.0.upgrade().ok_or_else(||
                    ReceiverCallbackError::Diagnostic(
                        "PermissionMonitor was released before receiver delivery".to_owned()))?;
                owner.on_external_applications_available(
                    delivery.intent.extra_changed_package_list.as_ref()
                        .and_then(|values| values.as_ref()).map(|values| values.as_slice()))
                    .map_err(ReceiverCallbackError::Original)
            },
            Some(USER_ADDED | USER_REMOVED) => {
                let owner = self.0.upgrade().ok_or_else(||
                    ReceiverCallbackError::Diagnostic(
                        "PermissionMonitor was released before receiver delivery".to_owned()))?;
                let Some(user) = delivery.intent.extra_user.flatten() else {
                    native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG,
                        &format!("{} broadcast without EXTRA_USER",
                            action.unwrap_or_default()))
                        .map_err(|error| ReceiverCallbackError::Original(
                            CallbackFailure::new(error)))?;
                    return Ok(());
                };
                let outcome = if action == Some(USER_ADDED) {
                    owner.on_user_added(user)
                } else {
                    owner.on_user_removed(user)
                };
                outcome.map_err(ReceiverCallbackError::Original)
            },
            _ => {
                native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG,
                    &format!("received unexpected intent: {action:?}"))
                    .map_err(|error| ReceiverCallbackError::Original(
                        CallbackFailure::new(error)))?;
                Ok(())
            }
        }
    }
}

/// The three Context manager fetches preserve their original evaluation order and errors.
#[derive(Debug)]
pub enum PermissionMonitorConstructionError {
    /// Context.getPackageManager failed.
    Package(native_context_sdk::Error),
    /// Context.getSystemService(USER_SERVICE) failed.
    User(native_context_sdk::Error),
    /// Context.getSystemService(SystemConfigManager.class) failed.
    SystemConfig(native_context_sdk::Error),
}
impl fmt::Display for PermissionMonitorConstructionError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package(error) => write!(output, "PermissionMonitor PackageManager: {error}"),
            Self::User(error) => write!(output, "PermissionMonitor UserManager: {error}"),
            Self::SystemConfig(error) => {
                write!(output, "PermissionMonitor SystemConfigManager: {error}")
            }
        }
    }
}
impl std::error::Error for PermissionMonitorConstructionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Package(error) | Self::User(error) => Some(error),
            Self::SystemConfig(error) => Some(error),
        }
    }
}

/// Same object held by ConnectivityService and queried in listenForNetwork. The synchronized
/// SparseIntArray starts empty; its systemReady producer has not run at phase 500.
pub struct PermissionMonitor {
    package_manager: Option<NativeContextPackageManager>,
    user_manager: Option<NativeContextUserManager>,
    system_config_manager: SystemConfigManager,
    netd: Option<SpIBinder>,
    context: NativeApplicationContext,
    bpf_net_maps: Arc<BpfNetMaps>,
    thread: Arc<HandlerThread>,
    monitor: Monitor,
    uid_to_network_permission: Mutex<BTreeMap<i32, i32>>,
    state: Mutex<PermissionState>,
    user_package_managers: Mutex<BTreeMap<i32, Arc<NativeContextPackageManager>>>,
    settings_client: Mutex<Option<NativeSettingsIntClient>>,
    netd_client: Mutex<Option<Arc<NetdClient>>>,
    registrations: Mutex<Option<Registrations>>,
    permission_update_logs: LocalLog,
    vpn_interface_uid_ranges: Mutex<BTreeMap<Option<String>, Vec<(i32, i32)>>>,
    vpn_lockdown_uid_ranges: Mutex<BTreeMap<(i32, i32), usize>>,
}

impl PermissionMonitor {
    /// Original constructor's three manager fetches precede field assignment. Nullable
    /// PackageManager/UserManager values are retained as null, not converted to success stubs.
    pub fn new(
        context: NativeApplicationContext,
        netd: Option<SpIBinder>,
        bpf_net_maps: Arc<BpfNetMaps>,
        thread: Arc<HandlerThread>,
    ) -> Result<Self, PermissionMonitorConstructionError> {
        let package_manager = context
            .package_manager()
            .map_err(PermissionMonitorConstructionError::Package)?;
        let user_manager = context
            .user_manager()
            .map_err(PermissionMonitorConstructionError::User)?;
        let system_config_manager = context
            .system_config_manager()
            .map_err(PermissionMonitorConstructionError::SystemConfig)?;
        Ok(Self {
            package_manager,
            user_manager,
            system_config_manager,
            netd,
            context,
            bpf_net_maps,
            thread,
            monitor: Monitor::new(),
            uid_to_network_permission: Mutex::new(BTreeMap::new()),
            state: Mutex::new(PermissionState::default()),
            user_package_managers: Mutex::new(BTreeMap::new()),
            settings_client: Mutex::new(None),
            netd_client: Mutex::new(None),
            registrations: Mutex::new(None),
            permission_update_logs: LocalLog::new(40),
            vpn_interface_uid_ranges: Mutex::new(BTreeMap::new()),
            vpn_lockdown_uid_ranges: Mutex::new(BTreeMap::new()),
        })
    }

    /// Called once by the original ConnectivityService.systemReady Handler.post, after Job's
    /// phase-500 registration. Earlier accepted AMS/ContentService registrations are never
    /// rolled back if a later original operation throws.
    pub fn start_monitoring(
        self: &Arc<Self>,
        settings: &NativeSettingsIntClient,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        native_log_output::debug(native_log_output::MAIN, TAG, "Monitoring");
        let queue = self.thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        *self.settings_client.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(settings.clone());
        let all_context = self.context.create_system_context_for_all_users()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let receiver_object = NativeBroadcastReceiverObject::new(
            "android.net.connectivity.com.android.server.connectivity.PermissionMonitor$1", Box::new(
            IntentReceiver(Arc::downgrade(self))));

        let mut package_filter = IntentFilter::default();
        package_filter.add_action(PACKAGE_ADDED);
        package_filter.add_action(PACKAGE_REMOVED);
        package_filter.add_data_scheme("package");
        let _sticky = all_context.register_receiver(&receiver_object,
            self.registration(package_filter), Some(&handler))
            .map_err(|error| error.into_callback_failure())?;
        let mut external_filter = IntentFilter::default();
        external_filter.add_action(EXTERNAL_AVAILABLE);
        let _sticky = all_context.register_receiver(&receiver_object,
            self.registration(external_filter), Some(&handler))
            .map_err(|error| error.into_callback_failure())?;
        let mut user_filter = IntentFilter::default();
        user_filter.add_action(USER_ADDED);
        user_filter.add_action(USER_REMOVED);
        let _sticky = all_context.register_receiver(&receiver_object,
            self.registration(user_filter), Some(&handler))
            .map_err(|error| error.into_callback_failure())?;

        let observed = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            handler,
            Arc::new(move |change: ContentObserverChange| {
                for _uri in &change.uris {
                    let owner = observed.upgrade().ok_or_else(|| CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::NotFound,
                            "PermissionMonitor was released before observer delivery")))?;
                    owner.on_setting_changed()?;
                }
                Ok(())
            }),
        ).map_err(|error| error.into_callback_failure())?;
        let resolver = all_context.content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let uri = ContentUri::parse(format!("content://settings/global/{RESTRICTED_SETTING}"))
            .map_err(|error| error.into_callback_failure())?;
        let target_sdk = all_context.application_target_sdk()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let content_service = resolver.retained_service()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        resolver.register_retained_content_observer(&content_service, &uri, false,
            observer.clone(), all_context.registration_user_id(), target_sdk)
            .map_err(|error| error.into_callback_failure())?;
        *self.registrations.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(Registrations { _all_users_context: all_context,
                _receiver_object: receiver_object, _observer: observer });

        let allowed = read_allowed_restricted_uids(settings)?;
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .allowed_restricted_uids = allowed;

        let system = self.system_traffic_permissions()?;
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .users_traffic_permissions.insert(-1, system);
        let users = self.user_manager.as_ref().ok_or_else(|| null_manager("UserManager"))?
            .user_handles(true).map_err(native_context_sdk::Error::into_callback_failure)?;
        for user in users { self.on_user_added(user)?; }
        native_log_output::debug(native_log_output::MAIN, TAG, &format!(
            "Users: {}, UidToNetworkPerm: {}",
            self.state.lock().unwrap_or_else(|error| error.into_inner()).users.len(),
            self.uid_to_network_permission.lock().unwrap_or_else(|error| error.into_inner()).len()));
        Ok(())
    }

    fn registration(&self, filter: IntentFilter)
        -> ReceiverRegistrationSpec {
        ReceiverRegistrationSpec {
            filter,
            required_permission: None,
            flags: 0,
        }
    }

    fn system_traffic_permissions(&self) -> Result<BTreeMap<i32, i32>, CallbackFailure> {
        let mut app_ids = BTreeMap::new();
        for (name, bit) in [(INTERNET, PERMISSION_INTERNET),
            (UPDATE_DEVICE_STATS, PERMISSION_UPDATE_DEVICE_STATS)] {
            let uids = self.system_config_manager.system_permission_uids(Some(name))
                .map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(|| null_manager("SystemConfigManager permission UID array"))?;
            for uid in uids {
                let app_id = app_id(uid);
                let mask = app_ids.get(&app_id).copied().unwrap_or(PERMISSION_NONE) | bit;
                app_ids.insert(app_id, mask);
                if let Some(sandbox) = sandbox_uid(app_id) {
                    app_ids.insert(sandbox, mask);
                }
            }
        }
        Ok(app_ids)
    }

    fn on_user_added(&self, user: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.state.lock().unwrap_or_else(|error| error.into_inner()).users.insert(user);
        let packages = self.package_manager.as_ref().ok_or_else(|| null_manager("PackageManager"))?
            .installed_package_permissions_as_user(GET_PERMISSIONS, user)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let mut network_uids = BTreeMap::new();
        let mut app_ids = BTreeMap::new();
        let allowed = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .allowed_restricted_uids.clone();
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            for package in &packages {
                if package.hasApplicationInfo && package.applicationUid >= 0 {
                    state.all_apps.insert(app_id(package.applicationUid));
                }
            }
        }
        for package in &packages {
            if !package.hasApplicationInfo || package.applicationUid < 0 { continue; }
            let uid = package.applicationUid;
            let app = app_id(uid);

            let permission = package_network_permission(package, &allowed)?;
            if permission > network_uids.get(&uid).copied().unwrap_or(PERMISSION_NONE) {
                network_uids.insert(uid, permission);
                if let Some(sandbox) = sandbox_uid(uid) {
                    network_uids.insert(sandbox, permission);
                }
            }
            let mask = app_ids.get(&app).copied().unwrap_or(PERMISSION_NONE)
                | traffic_permission_mask(package);
            app_ids.insert(app, mask);
            if let Some(sandbox) = sandbox_uid(app) { app_ids.insert(sandbox, mask); }
        }
        {
            let mut live = self.uid_to_network_permission.lock()
                .unwrap_or_else(|error| error.into_inner());
            live.extend(network_uids.iter().map(|(&uid, &permission)| (uid, permission)));
        }
        self.send_uid_network_permissions(&network_uids, true)?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.users_traffic_permissions.insert(user, app_ids.clone());
        let mut all_traffic = BTreeMap::new();
        for entries in state.users_traffic_permissions.values() {
            for (&app_id, &permission) in entries {
                *all_traffic.entry(app_id).or_insert(PERMISSION_NONE) |= permission;
            }
        }
        drop(state);
        self.send_app_id_traffic_permissions(&all_traffic)?;
        self.permission_update_logs.log(&format!(
            "New user({user}) added: nPerm uids={network_uids:?}, tPerm appIds={app_ids:?}"))
            .map_err(CallbackFailure::new)?;
        Ok(())
    }

    fn on_user_removed(&self, user: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.state.lock().unwrap_or_else(|error| error.into_inner()).users.remove(&user);
        let mut removed_uids = BTreeMap::new();
        {
            let mut live = self.uid_to_network_permission.lock()
                .unwrap_or_else(|error| error.into_inner());
            live.retain(|&uid, permission| {
                if uid / PER_USER_RANGE == user {
                    removed_uids.insert(uid, *permission);
                    false
                } else { true }
            });
        }
        self.send_uid_network_permissions(&removed_uids, false)?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let removed_traffic = state.users_traffic_permissions.remove(&user);
        let mut all_traffic = BTreeMap::new();
        for entries in state.users_traffic_permissions.values() {
            for (&app_id, &permission) in entries {
                *all_traffic.entry(app_id).or_insert(PERMISSION_NONE) |= permission;
            }
        }
        drop(state);
        let Some(removed_traffic) = removed_traffic else {
            native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG,
                &format!("onUserRemoved: Receive unknown user={user}"))
                .map_err(CallbackFailure::new)?;
            return Ok(());
        };
        for &app_id in removed_traffic.keys() {
            all_traffic.entry(app_id).or_insert(-1);
        }
        self.send_app_id_traffic_permissions(&all_traffic)?;
        self.permission_update_logs.log(&format!(
            "User({user}) removed: nPerm uids={removed_uids:?}, tPerm appIds={removed_traffic:?}"))
            .map_err(CallbackFailure::new)?;
        Ok(())
    }

    fn traffic_permission_for_uid(&self, uid: i32) -> Result<i32, CallbackFailure> {
        let names = self.package_manager.as_ref().ok_or_else(|| null_manager("PackageManager"))?
            .packages_for_uid(uid).map_err(native_context_sdk::Error::into_callback_failure)?;
        let Some(names) = names.filter(|names| !names.is_empty()) else { return Ok(-1); };
        let user = uid / PER_USER_RANGE;
        let manager = self.package_manager_as_user(user)?;
        let mut permission = PERMISSION_NONE;
        for name in names {
            if let Some(package) = manager.package_permissions_as_user(&name, user)
                .map_err(native_context_sdk::Error::into_callback_failure)? {
                permission |= traffic_permission_mask(&package);
            } else {
                native_log_output::error(native_log_output::MAIN, TAG,
                    &format!("NameNotFoundException {name}"));
            }
        }
        Ok(permission)
    }

    fn update_app_id_traffic_permission(&self, uid: i32) -> Result<(), CallbackFailure> {
        let permission = self.traffic_permission_for_uid(uid)?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let Some(user_apps) = state.users_traffic_permissions.get_mut(&(uid / PER_USER_RANGE))
        else {
            drop(state);
            native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG,
                &format!("Can't get user traffic permission from uid={uid}"))
                .map_err(CallbackFailure::new)?;
            return Ok(());
        };
        let app = app_id(uid);
        if permission == -1 { user_apps.remove(&app); }
        else { user_apps.insert(app, permission); }
        Ok(())
    }

    fn app_id_traffic_permission(&self, app: i32) -> i32 {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let mut mask = PERMISSION_NONE;
        let mut installed = false;
        for entries in state.users_traffic_permissions.values() {
            if let Some(permission) = entries.get(&app) {
                mask |= permission;
                installed = true;
            }
        }
        if installed { mask } else { -1 }
    }

    fn send_package_traffic_permission(&self, app: i32, permission: i32)
        -> Result<(), CallbackFailure> {
        let mut apps = BTreeMap::new();
        apps.insert(app, permission);
        if let Some(sandbox) = sandbox_uid(app) { apps.insert(sandbox, permission); }
        self.send_app_id_traffic_permissions(&apps)
    }

    fn has_restricted_network_permission(&self, uid: i32) -> bool {
        self.uid_to_network_permission.lock().unwrap_or_else(|error| error.into_inner())
            .get(&uid).copied() == Some(PERMISSION_SYSTEM)
    }

    // The original maps start empty. CS onVpnUidRangesAdded/Removed and setRequireVpnForUids
    // have not yet supplied nonempty ranges; do not silently claim their BPF/netd rule side
    // effects if a future caller populates either table before its narrow producer is paired.
    fn update_vpn_uid(&self, uid: i32) -> Result<(), CallbackFailure> {
        if self.has_restricted_network_permission(uid) { return Ok(()); }
        let ranges = self.vpn_interface_uid_ranges.lock()
            .unwrap_or_else(|error| error.into_inner());
        if ranges.values().any(|entries| entries.iter().any(|&(start, end)|
            start <= uid && uid <= end)) {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "PermissionMonitor nonempty VPN UID interface rules are not yet paired")));
        }
        Ok(())
    }

    fn update_lockdown_uid(&self, uid: i32) -> Result<(), CallbackFailure> {
        if self.has_restricted_network_permission(uid) { return Ok(()); }
        let ranges = self.vpn_lockdown_uid_ranges.lock()
            .unwrap_or_else(|error| error.into_inner());
        if ranges.keys().any(|&(start, end)| start <= uid && uid <= end) {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "PermissionMonitor nonempty VPN lockdown rules are not yet paired")));
        }
        Ok(())
    }

    fn on_package_added(&self, name: Option<&str>, uid: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.update_app_id_traffic_permission(uid)?;
        let app = app_id(uid);
        let traffic = self.app_id_traffic_permission(app);
        self.send_package_traffic_permission(app, traffic)?;
        let current = self.uid_to_network_permission.lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&uid).copied().unwrap_or(PERMISSION_NONE);
        let name = name.ok_or_else(|| null_manager("package URI scheme-specific part"))?;
        let permission = self.highest_permission_for_uid(uid, current, name)?;
        if permission != current {
            let mut changed = BTreeMap::new();
            changed.insert(uid, permission);
            if let Some(sandbox) = sandbox_uid(uid) { changed.insert(sandbox, permission); }
            self.uid_to_network_permission.lock().unwrap_or_else(|error| error.into_inner())
                .extend(changed.iter().map(|(&uid, &permission)| (uid, permission)));
            self.send_uid_network_permissions(&changed, true)?;
        }
        self.update_vpn_uid(uid)?;
        self.update_lockdown_uid(uid)?;
        self.state.lock().unwrap_or_else(|error| error.into_inner()).all_apps.insert(app);
        self.permission_update_logs.log(&format!(
            "Package add: uid={uid}, nPerm=({permission}/{current}), tPerm={traffic}"))
            .map_err(CallbackFailure::new)?;
        Ok(())
    }

    fn on_package_removed(&self, uid: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.update_app_id_traffic_permission(uid)?;
        let app = app_id(uid);
        let traffic = self.app_id_traffic_permission(app);
        self.send_package_traffic_permission(app, traffic)?;
        self.update_vpn_uid(uid)?;
        self.update_lockdown_uid(uid)?;
        if self.package_manager.as_ref().ok_or_else(|| null_manager("PackageManager"))?
            .name_for_uid(uid).map_err(native_context_sdk::Error::into_callback_failure)?.is_none() {
            self.state.lock().unwrap_or_else(|error| error.into_inner()).all_apps.remove(&app);
        }
        let current = self.uid_to_network_permission.lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&uid).copied().unwrap_or(PERMISSION_NONE);
        let permission = self.highest_uid_network_permission(uid)?;
        self.permission_update_logs.log(&format!(
            "Package remove: uid={uid}, nPerm=({permission}/{current}), tPerm={traffic}"))
            .map_err(CallbackFailure::new)?;
        if permission != current {
            let mut changed = BTreeMap::new();
            changed.insert(uid, if permission == PERMISSION_NONE {
                PERMISSION_NETWORK
            } else { permission });
            if let Some(sandbox) = sandbox_uid(uid) {
                changed.insert(sandbox, if permission == PERMISSION_NONE {
                    PERMISSION_NETWORK
                } else { permission });
            }
            let mut live = self.uid_to_network_permission.lock()
                .unwrap_or_else(|error| error.into_inner());
            if permission == PERMISSION_NONE {
                live.remove(&uid);
                if let Some(sandbox) = sandbox_uid(uid) { live.remove(&sandbox); }
            } else {
                live.insert(uid, permission);
                if let Some(sandbox) = sandbox_uid(uid) { live.insert(sandbox, permission); }
            }
            drop(live);
            self.send_uid_network_permissions(&changed, permission != PERMISSION_NONE)?;
        }
        Ok(())
    }

    fn on_external_applications_available(&self, packages: Option<&[Option<String>]>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let Some(packages) = packages.filter(|packages| !packages.is_empty()) else {
            native_log_output::error(native_log_output::MAIN, TAG,
                "No available external application.");
            return Ok(());
        };
        let users: Vec<i32> = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .users.iter().copied().collect();
        for name in packages {
            let name = name.as_deref().ok_or_else(|| null_manager("external package name"))?;
            for user in &users {
                let package = self.package_manager_as_user(*user)?
                    .package_permissions_as_user(name, *user).map_err(native_context_sdk::Error::into_callback_failure)?;
                if let Some(package) = package {
                    if package.hasApplicationInfo {
                        self.on_package_added(Some(name), package.applicationUid)?;
                    }
                } else {
                    native_log_output::error(native_log_output::MAIN, TAG,
                        &format!("NameNotFoundException {name}"));
                }
            }
        }
        Ok(())
    }

    fn netd_client(&self) -> Result<Arc<NetdClient>, CallbackFailure> {
        let mut slot = self.netd_client.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(client) = slot.as_ref() { return Ok(client.clone()); }
        let binder = self.netd.as_ref().ok_or_else(|| null_manager("INetd"))?.clone();
        let client = Arc::new(NetdClient::from_binder(binder)
            .map_err(|error| status_failure(error.into_status()))?);
        *slot = Some(client.clone());
        Ok(client)
    }

    fn ensure_handler_thread(&self) -> Result<(), CallbackFailure> {
        if self.thread.thread_id() == current_thread_tid() { return Ok(()); }
        Err(CallbackFailure::new(binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE,
            Some("Not running on Handler thread"))))
    }

    fn send_uid_network_permissions(&self, uids: &BTreeMap<i32, i32>, add: bool)
        -> Result<(), CallbackFailure> {
        self.ensure_handler_thread()?;
        let mut network = Vec::new();
        let mut system = Vec::new();
        for (&uid, &permission) in uids {
            if permission == PERMISSION_NONE { continue; }
            if permission == PERMISSION_SYSTEM { system.push(uid); }
            else { network.push(uid); }
        }
        let netd = self.netd_client()?;
        let calls: Result<(), NetdCallError> = (|| {
            if add {
                netd.network_set_permission_for_user(PERMISSION_NETWORK, &network)?;
                netd.network_set_permission_for_user(PERMISSION_SYSTEM, &system)
            } else {
                netd.network_clear_permission_for_user(&network)?;
                netd.network_clear_permission_for_user(&system)
            }
        })();
        match calls {
            Ok(()) => Ok(()),
            Err(error) if error.is_remote() => {
                native_log_output::error(native_log_output::MAIN, TAG,
                    &format!("Exception when updating permissions: {error}"));
                Ok(())
            }
            Err(error) => Err(status_failure(error.into_status())),
        }
    }

    fn send_app_id_traffic_permissions(&self, app_ids: &BTreeMap<i32, i32>)
        -> Result<(), CallbackFailure> {
        self.ensure_handler_thread()?;
        let mut all = Vec::new();
        let mut internet = Vec::new();
        let mut update = Vec::new();
        let mut none = Vec::new();
        let mut uninstalled = Vec::new();
        for (&app_id, &permission) in app_ids {
            match permission {
                12 => all.push(app_id),
                PERMISSION_INTERNET => internet.push(app_id),
                PERMISSION_UPDATE_DEVICE_STATS => update.push(app_id),
                PERMISSION_NONE => none.push(app_id),
                -1 => uninstalled.push(app_id),
                other => { native_log_output::error(native_log_output::MAIN, TAG,
                    &format!("unknown permission type: {other}for uid: {app_id}")); },
            }
        }
        for (permission, uids) in [(12, all), (PERMISSION_INTERNET, internet),
            (PERMISSION_UPDATE_DEVICE_STATS, update), (PERMISSION_NONE, none), (-1, uninstalled)] {
            if !uids.is_empty() { self.bpf_net_maps.set_net_perm_for_uids(permission, &uids); }
        }
        Ok(())
    }

    fn on_setting_changed(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let mut to_update = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .allowed_restricted_uids.clone();
        let settings = self.settings_client.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().cloned().ok_or_else(|| null_manager("Connectivity Settings client"))?;
        let allowed = read_allowed_restricted_uids(&settings)?;
        to_update.extend(allowed.iter().copied());
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .allowed_restricted_uids = allowed;
        let mut updated = BTreeMap::new();
        let mut removed = BTreeMap::new();
        for uid in to_update {
            let permission = self.highest_uid_network_permission(uid)?;
            let mut live = self.uid_to_network_permission.lock()
                .unwrap_or_else(|error| error.into_inner());
            if permission == PERMISSION_NONE {
                live.remove(&uid);
                removed.insert(uid, PERMISSION_NETWORK);
                if let Some(sandbox) = sandbox_uid(uid) {
                    live.remove(&sandbox);
                    removed.insert(sandbox, PERMISSION_NETWORK);
                }
            } else {
                live.insert(uid, permission);
                updated.insert(uid, permission);
                if let Some(sandbox) = sandbox_uid(uid) {
                    live.insert(sandbox, permission);
                    updated.insert(sandbox, permission);
                }
            }
        }
        self.send_uid_network_permissions(&updated, true)?;
        self.send_uid_network_permissions(&removed, false)?;
        self.permission_update_logs.log(&format!(
            "Setting change: update={updated:?}, remove={removed:?}"))
            .map_err(CallbackFailure::new)?;
        Ok(())
    }

    fn package_manager_as_user(&self, user: i32)
        -> Result<Arc<NativeContextPackageManager>, CallbackFailure> {
        if let Some(manager) = self.user_package_managers.lock()
            .unwrap_or_else(|error| error.into_inner()).get(&user).cloned() {
            return Ok(manager);
        }
        let context = self.context.create_system_context_as_user(user as u32)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let manager = Arc::new(context.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(|| null_manager("PackageManager as user"))?);
        self.user_package_managers.lock().unwrap_or_else(|error| error.into_inner())
            .insert(user, manager.clone());
        Ok(manager)
    }

    fn highest_permission_for_uid(&self, uid: i32, current: i32, name: &str)
        -> Result<i32, CallbackFailure> {
        if current == PERMISSION_SYSTEM { return Ok(current); }
        let user = uid / PER_USER_RANGE;
        let package = self.package_manager_as_user(user)?
            .package_permissions_as_user(name, user).map_err(native_context_sdk::Error::into_callback_failure)?;
        let Some(package) = package else {
            native_log_output::error(native_log_output::MAIN, TAG,
                &format!("NameNotFoundException {name}"));
            return Ok(current);
        };
        let allowed = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .allowed_restricted_uids.clone();
        Ok(current.max(package_network_permission(&package, &allowed)?))
    }

    fn highest_uid_network_permission(&self, uid: i32) -> Result<i32, CallbackFailure> {
        let names = self.package_manager.as_ref().ok_or_else(|| null_manager("PackageManager"))?
            .packages_for_uid(uid).map_err(native_context_sdk::Error::into_callback_failure)?;
        let mut permission = PERMISSION_NONE;
        if let Some(names) = names {
            for name in names {
                permission = self.highest_permission_for_uid(uid, permission, &name)?;
                if permission == PERMISSION_SYSTEM { break; }
            }
        }
        Ok(permission)
    }

    /// `hasUseBackgroundNetworksPermission`: read the *real* synchronized mUidToNetworkPerm.
    /// Before systemReady's startMonitoring, its original empty state yields false.
    pub fn has_use_background_networks_permission(&self, uid: i32) -> bool {
        let _monitor = self.monitor.enter();
        self.uid_to_network_permission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&uid)
            .copied()
            .unwrap_or(PERMISSION_NONE)
            != PERMISSION_NONE
    }
}
