// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TelecomLoaderService construction, default-permission callbacks and change notifications.
//! The phase-550 bind uses the original Context/LoadedApk ServiceConnection path. Connected
//! Telecom queries remain unfinished; this is not a replacement selection authority.

#[cfg(target_os = "android")]
use native_framework::native_role_client;

use binder::{FromIBinder, SpIBinder, Strong};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    BindServiceRequest, NativeApplicationContext, NativeBroadcastReceiver,
    NativeServiceConnection, NativeServiceConnectionCallbacks, NativeSystemActivityThread,
    ReceiverRegistrationSpec};
use crate::native_device_idle::DeviceIdleInternal;
use native_telecom_internal_service_aidl::aidl::com::android::internal::telecom::
    IInternalServiceRetriever::IInternalServiceRetriever;
use native_telecom_loader_aidl::aidl::com::android::internal::telecom::
    ITelecomLoader::ITelecomLoader;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_user_client::UserSnapshotAuthority;
use crate::native_permission_manager::legacy_service::DefaultPermissionPackagesProviderKind;
use crate::native_permission_manager::LegacyPermissionServices;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use crate::native_system_service::{SystemService, PHASE_ACTIVITY_MANAGER_READY};
use std::sync::{Arc, Mutex, Weak};

pub mod internal_service_repository;

#[derive(Default)]
struct State {
    service_connection: Option<NativeServiceConnection>,
    default_sim_call_manager_requests: Option<Vec<u32>>,
    service_repository: Option<binder::Strong<dyn IInternalServiceRetriever>>,
}

/// Original TelecomLoader owner, constructed before TelephonyRegistry and retained by SSM.
pub struct NativeTelecomLoaderService {
    context: NativeApplicationContext,
    state: Mutex<State>,
    permission: Weak<LegacyPermissionServices>,
    main_executor: HandlerExecutor,
    weak_self: Weak<Self>,
    activity_thread: Arc<NativeSystemActivityThread>,
    users: UserSnapshotAuthority,
}

const CARRIER_CONFIG_CHANGED: &str = "android.telephony.action.CARRIER_CONFIG_CHANGED";
struct CarrierConfigChangedReceiver(Weak<NativeTelecomLoaderService>);
impl NativeBroadcastReceiver for CarrierConfigChangedReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        // The source dereferences Intent.getAction(), then ignores other non-null actions.
        let action = delivery.intent.action.as_deref().ok_or_else(|| "Intent action is null".to_owned())?;
        if action != CARRIER_CONFIG_CHANGED { return Ok(()); }
        let owner = self.0.upgrade()
            .ok_or_else(|| "TelecomLoader no longer retained by SystemServiceManager".to_owned())?;
        // UserManagerService's cached IDs are read afresh on each broadcast. Removal does not
        // filter a user before the original final cleanup updates this cache. Stop on failure.
        for user in owner.users.get_user_ids()? {
            owner.update_sim_call_manager_permissions(user as i32).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

#[derive(Debug)]
struct LoaderFailure(String);
impl std::fmt::Display for LoaderFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}
impl std::error::Error for LoaderFailure {}

struct DefaultAppNotifier(Weak<NativeTelecomLoaderService>);
impl native_role_client::RoleHoldersChangedListener for DefaultAppNotifier {
    fn on_role_holders_changed(&self, role: &str, user: i32) {
        // Production registration below always uses HandlerExecutor's fallible dispatch.
        self.try_on_role_holders_changed(role, user).expect("Telecom Role notification failed");
    }
    fn try_on_role_holders_changed(&self, _role: &str, user: i32) -> Result<(), CallbackFailure> {
        // The original listener deliberately reacts to every role, not only the dialer role.
        self.0.upgrade().ok_or_else(|| CallbackFailure::new(
            LoaderFailure("TelecomLoader no longer retained by SystemServiceManager".to_owned())))?
            .update_sim_call_manager_permissions(user)
    }
}

impl NativeTelecomLoaderService {
    /// Original constructor registers SMS, dialer, then SIM callbacks without querying apps,
    /// connecting Telecom, or posting work. Policy holds this same owner, not cached answers.
    pub fn new(activity_thread: Arc<NativeSystemActivityThread>,
        permission: &Arc<LegacyPermissionServices>,
        users: UserSnapshotAuthority,
        ) -> Result<Arc<Self>, String> {
        let context = activity_thread.application_context();
        let main_executor = activity_thread.main_executor();
        // LocalServices and SSM retain the real owners for process lifetime. Weak reverse
        // references avoid a new RC cycle through permission providers / Context's Role cache.
        let owner = Arc::new_cyclic(|weak| Self { context, state: Mutex::new(State::default()),
            permission: Arc::downgrade(permission), main_executor, weak_self: weak.clone(),
            activity_thread, users });
        for kind in [DefaultPermissionPackagesProviderKind::Sms,
            DefaultPermissionPackagesProviderKind::Dialer,
            DefaultPermissionPackagesProviderKind::SimCallManager] {
            let callback_owner = Arc::clone(&owner);
            permission.set_default_permission_packages_provider(kind,
                Some(Arc::new(move |user| callback_owner.default_app_packages(kind, user))))?;
        }
        Ok(owner)
    }

    fn register_default_app_notifier(&self) -> Result<(), String> {
        let role = self.context.role_manager().map_err(|error| error.to_string())?
            .ok_or_else(|| "RoleManager is null".to_owned())?;
        role.add_holders_changed_listener_on_handler(self.main_executor.clone(),
            Arc::new(DefaultAppNotifier(self.weak_self.clone())), -1)
            .map_err(|error| error.to_string())
    }

    fn register_carrier_config_changed_receiver(&self) -> Result<(), String> {
        let receiver = Box::new(CarrierConfigChangedReceiver(self.weak_self.clone()));
        // This ordinary receiver is registered once; the ID is retained by its registration.
        // Use an opaque native value, not an exported heap address or an ART object-header map.
        extern "C" { fn arc4random() -> u32; }
        let identity = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        let receiver_id = native_framework::native_appops_framework_client::receiver_id_for_object(
            "com.android.server.telecom.TelecomLoaderService$1", identity);
        let mut filter = native_framework::native_intent::IntentFilter::default();
        filter.add_action(CARRIER_CONFIG_CHANGED);
        // Null scheduler selects the same ActivityThread main Handler. Dispatcher retention,
        // sticky delivery and registration failure cleanup remain with Context/ActivityThread.
        // The Java method ignores the returned sticky Intent; do not invoke a second callback.
        let _ = self.activity_thread.register_receiver(Some(receiver), ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name(), feature_id: None,
            receiver_id: Some(receiver_id), required_permission: None, user_id: -1, flags: 0,
        }).map_err(|error| error.to_string())?;
        Ok(())
    }

    fn setup_service_repository(&self) {
        // Original phase-550 nullable LocalServices lookup, not a constructor-time snapshot.
        let repository = internal_service_repository::create(DeviceIdleInternal::get());
        let previous = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .service_repository.replace(repository);
        drop(previous); // Release Binder references outside the Loader state lock.
    }

    /// Mirrors TelecomLoaderService.connectToTelecom: the system Context owns the
    /// ServiceDispatcher and callbacks run on ActivityThread's existing main Handler.
    fn connect_to_telecom(&self) -> Result<(), String> {
        if let Some(connection) = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .service_connection.clone() {
            self.activity_thread.unbind_service_from_context(&self.context, &connection)
                .map_err(|error| error.to_string())?;
            self.state.lock().unwrap_or_else(|error| error.into_inner()).service_connection = None;
        }
        let callbacks = Arc::new(TelecomServiceConnection { owner: self.weak_self.clone() });
        let connection = self.activity_thread.service_connection(callbacks);
        let mut intent = Intent::with_action("com.android.ITelecomService");
        intent.component = Some(ComponentName::new(
            "com.android.server.telecom", "com.android.server.telecom.components.TelecomService"));
        // BIND_IMPORTANT | BIND_FOREGROUND_SERVICE | BIND_AUTO_CREATE.
        let bound = self.activity_thread.bind_service_from_context(&self.context, &connection,
            BindServiceRequest { intent, user_id: 0, flags: 0x0400_0041, instance_name: None })
            .map_err(|error| error.to_string())?;
        if !bound {
            return Err("TelecomLoader bindService returned false".to_owned());
        }
        self.state.lock().unwrap_or_else(|error| error.into_inner()).service_connection = Some(connection);
        Ok(())
    }

    fn update_sim_call_manager_permissions(&self, user: i32) -> Result<(), CallbackFailure> {
        let permission = self.permission.upgrade();
        // Loader's System Context and its default system Application have the same package
        // and null attribution tag. Use that real Context name, never a Binder caller's package.
        let account = native_framework::native_telecom_manager_client::sim_call_manager_for_user(
            &self.context.package_name(), user).map_err(CallbackFailure::new)?;
        if let Some(account) = account {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "TelecomLoaderService",
                &format!("updating sim call manager permissions for userId:{user}"));
            let package = String::from_utf16(&account.package).map_err(CallbackFailure::new)?;
            permission.ok_or_else(|| CallbackFailure::new(
                LoaderFailure("LegacyPermissionManagerInternal is null".to_owned())))?
                .grant_default_permissions_to_default_sim_call_manager(Some(&package), user as u32)
                .map_err(|error| CallbackFailure::new(LoaderFailure(error)))?;
        }
        Ok(())
    }

    fn default_app_packages(&self, kind: DefaultPermissionPackagesProviderKind, user: u32)
        -> binder::Result<Option<Vec<String>>> {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.service_connection.is_none() {
                if matches!(kind, DefaultPermissionPackagesProviderKind::SimCallManager) {
                    // Original nullable IntArray: preserve order and duplicate requests. The
                    // connection callback must later consume them in reverse order under mLock.
                    state.default_sim_call_manager_requests.get_or_insert_with(Vec::new).push(user);
                }
                return Ok(None);
            }
        }
        if matches!(kind, DefaultPermissionPackagesProviderKind::Dialer) {
            return native_framework::native_default_dialer_manager::default_dialer_application(&self.context)
                .map(|package| package.map(|package| vec![package]));
        }
        // This cannot be reached before phase 550; do not substitute Role/Package facts for
        // SmsApplication, DefaultDialerManager or SubscriptionManager/TelecomManager here.
        Err(binder::Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("TelecomLoader connected Framework queries are not yet Native")))
    }
}

impl SystemService for NativeTelecomLoaderService {
    fn name(&self) -> &'static str { "com.android.server.telecom.TelecomLoaderService" }

    fn on_start(&self) -> Result<(), String> { Ok(()) }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_ACTIVITY_MANAGER_READY {
            self.register_default_app_notifier()?;
            self.register_carrier_config_changed_receiver()?;
            self.setup_service_repository();
            self.connect_to_telecom()?;
        }
        Ok(())
    }
}

/// Callback projection for the original TelecomLoaderService connection. It never creates a
/// second service authority: the returned Telecom binder is published under the framework's
/// existing "telecom" name only after ITelecomLoader.createTelecomService succeeds.
struct TelecomServiceConnection { owner: Weak<NativeTelecomLoaderService> }

impl NativeServiceConnectionCallbacks for TelecomServiceConnection {
    fn on_service_connected(&self, _component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), String> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let loader: Strong<dyn ITelecomLoader> = FromIBinder::try_from(endpoint.clone())
            .map_err(|error| format!("ITelecomLoader conversion failed: {error}"))?;
        let repository = owner.state.lock().unwrap_or_else(|error| error.into_inner())
            .service_repository.clone()
            .ok_or_else(|| "TelecomLoader repository is unavailable".to_owned())?;
        let telecom = loader.r#createTelecomService(&repository.as_binder())
            .map_err(|error| format!("ITelecomLoader.createTelecomService failed: {error}"))?;
        native_framework::native_framework_service_manager::add_service("telecom", telecom)
            .map_err(|error| error.to_string())?;
        let requests = owner.state.lock().unwrap_or_else(|error| error.into_inner())
            .default_sim_call_manager_requests.take().unwrap_or_default();
        for user in requests.into_iter().rev() {
            owner.update_sim_call_manager_permissions(user as i32)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn on_service_disconnected(&self, _component: &ComponentName) -> Result<(), String> {
        if let Some(owner) = self.owner.upgrade() { owner.connect_to_telecom()?; }
        Ok(())
    }

    fn on_binding_died(&self, _component: &ComponentName) -> Result<(), String> {
        if let Some(owner) = self.owner.upgrade() { owner.connect_to_telecom()?; }
        Ok(())
    }

    fn on_null_binding(&self, _component: &ComponentName) -> Result<(), String> {
        // LoadedApk's onNullBinding unbinds the exact ServiceConnection and does not publish a
        // fake Telecom binder. Keep the connection slot consistent; the owner remains unfinished
        // until a subsequent explicit bind request.
        if let Some(owner) = self.owner.upgrade() {
            let connection = owner.state.lock().unwrap_or_else(|error| error.into_inner())
                .service_connection.take();
            if let Some(connection) = connection {
                owner.activity_thread.unbind_service_from_context(&owner.context, &connection)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}
