// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! TrustManagerService's device-lock and listener paths for the basic SystemUI configuration.

use android_security_authorization::aidl::android::security::authorization::{
    IKeystoreAuthorization::IKeystoreAuthorization, LockScreenEvent::LockScreenEvent,
};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, FIRST_CALL_TRANSACTION};
use binder::{DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, StatusCode};
use crate::native_activity_manager_runtime::user_controller::{ActivityManagerIncomingUserError, UserControllerAuthority};
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use native_framework::native_binder_death::{failure::{callback_failure_to_status, status_to_callback_failure}, proxy};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    ObjectToken, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::Intent;
use native_framework::native_lock_pattern_utils_constructor::LockPatternUtils;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser,
    PHASE_SYSTEM_SERVICES_READY, PHASE_THIRD_PARTY_APPS_CAN_START};
use crate::native_user_client::UserSnapshotAuthority;
use crate::window_manager::WindowManagerService;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError, Weak, atomic::{AtomicI32, Ordering}};

const REPORT_PERMISSION: &str = "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE";
const LISTENER_PERMISSION: &str = "android.permission.TRUST_LISTENER";
const LISTENER_DESCRIPTOR: &str = "android.app.trust.ITrustListener";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn original(message: &str) -> CallbackFailure {
    native_framework::native_throwable_sdk::illegal_state_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error { HandlerError::CallbackFailed(failure) => failure, other => CallbackFailure::new(other) }
}

struct RegisteredListener {
    id: ObjectToken,
    binder: SpIBinder,
    death: Option<DeathRecipient>,
}

impl Drop for RegisteredListener {
    fn drop(&mut self) {
        if let Some(mut death) = self.death.take() {
            let _ = self.binder.unlink_to_death(&mut death);
        }
    }
}

enum Message {
    RegisterListener(SpIBinder),
    UnregisterListener(SpIBinder),
    ListenerDied(ObjectToken),
    UnlockAttempt { user: i32, successful: bool },
    UnlockLockout { user: i32, timeout_ms: i32 },
    EnabledAgentsChanged(i32),
    KeyguardShowingChanged,
    RefreshUser(i32),
    SwitchUser(i32),
    RemoveUser(i32),
}

struct Dispatch(Weak<TrustManagerService>);
impl TypedEventDispatcher<Message> for Dispatch {
    fn dispatch(&self, message: Message) {
        self.try_dispatch(message).expect("TrustManagerService MAIN dispatch failed");
    }

    fn try_dispatch(&self, message: Message) -> Result<(), CallbackFailure> {
        match self.0.upgrade() { Some(owner) => owner.handle(message), None => Ok(()) }
    }
}

pub(crate) struct TrustManagerService {
    context: NativeApplicationContext,
    lock_pattern: LockPatternUtils,
    window_manager: Arc<WindowManagerService>,
    user_snapshot: UserSnapshotAuthority,
    activity_users: Arc<UserControllerAuthority>,
    handler: TypedHandler<Message>,
    safe_mode: bool,
    current_user: AtomicI32,
    device_locked: Mutex<BTreeMap<i32, bool>>,
    listeners: Mutex<Vec<RegisteredListener>>,
}

impl TrustManagerService {
    pub(crate) fn new(context: NativeApplicationContext, handler: &Handler,
        window_manager: Arc<WindowManagerService>, user_snapshot: UserSnapshotAuthority,
        activity_users: Arc<UserControllerAuthority>, safe_mode: bool)
        -> Result<Arc<Self>, CallbackFailure> {
        let lock_pattern = LockPatternUtils::new(&context.native_reference())?;
        Ok(Arc::new_cyclic(|same| Self {
            context, lock_pattern, window_manager, user_snapshot, activity_users,
            handler: handler.typed(Arc::new(Dispatch(same.clone()))), safe_mode,
            current_user: AtomicI32::new(0), device_locked: Mutex::new(BTreeMap::new()),
            listeners: Mutex::new(Vec::new()),
        }))
    }

    fn queue(&self, message: Message) -> Result<(), CallbackFailure> {
        self.handler.send(message, MessageOptions::default()).map_err(handler_failure)
    }

    fn alive_users(&self) -> Result<Vec<i32>, CallbackFailure> {
        self.user_snapshot.queried_user_ids(true, true).map(|users|
            users.into_iter().map(|id| id as i32).collect())
            .map_err(|error| original(&error))
    }

    // The basic product path admits an empty real agent set. Safe mode independently
    // disables all agents. Never publish an untrusted aggregate for an unpaired agent.
    fn require_empty_agents(&self, user: i32) -> Result<(), CallbackFailure> {
        if self.safe_mode { return Ok(()); }
        let package = self.context.package_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let intent = Intent { action: Some("android.service.trust.TrustAgentService".into()),
            ..Intent::default() };
        const MATCH_DIRECT_BOOT_AWARE_UNAWARE_AND_METADATA: i64 = 0x000c_0080;
        for candidate in package.query_intent_services_as_user(&intent,
            MATCH_DIRECT_BOOT_AWARE_UNAWARE_AND_METADATA, user)? {
            if package.check_permission(Some("android.permission.PROVIDE_TRUST_AGENT"),
                Some(&candidate.service.packageName)).map_err(status_to_callback_failure)? == 0 {
                return Err(original("TrustAgent binding is required for this user"));
            }
        }
        Ok(())
    }

    fn handle(&self, message: Message) -> Result<(), CallbackFailure> {
        match message {
            Message::RegisterListener(listener) => self.register_listener(listener),
            Message::UnregisterListener(binder) => {
                self.remove_listener(|listener| listener.binder == binder);
                Ok(())
            }
            Message::ListenerDied(id) => {
                self.remove_listener(|listener| listener.id == id);
                Ok(())
            }
            Message::UnlockAttempt { user, successful } => {
                self.require_empty_agents(user)?;
                if successful {
                    self.notify_user(2, user)?;
                    self.notify_user(1, user)?;
                    // Keyguard can still be visible while the authenticated exit is queued.
                    self.refresh_device_locked(user, Some(user))?;
                }
                Ok(())
            }
            Message::UnlockLockout { user, timeout_ms } => {
                // No TrustAgent callback exists after the real empty-set check. The
                // timeout itself remains in LockSettings and the credential view.
                let _ = timeout_ms;
                self.require_empty_agents(user)
            }
            Message::EnabledAgentsChanged(user) => {
                self.require_empty_agents(user)?;
                self.notify_user(0, user)
            }
            Message::KeyguardShowingChanged => {
                let user = self.current_user.load(Ordering::Acquire);
                self.refresh_device_locked(user, None)
            }
            Message::RefreshUser(user) => self.refresh_device_locked(user, None),
            Message::SwitchUser(user) => {
                self.current_user.store(user, Ordering::Release);
                self.refresh_all()
            }
            Message::RemoveUser(user) => {
                lock(&self.device_locked).remove(&user);
                Ok(())
            }
        }
    }

    fn refresh_all(&self) -> Result<(), CallbackFailure> {
        for user in self.alive_users()? { self.refresh_device_locked(user, None)?; }
        Ok(())
    }

    fn refresh_device_locked(&self, user: i32, unlocked_user: Option<i32>) -> Result<(), CallbackFailure> {
        let Some(info) = self.user_snapshot.user_info(user).map_err(|error| original(&error))? else {
            return Ok(());
        };
        if info.partial || !info.is_enabled() || info.guest_to_remove { return Ok(()); }
        let secure = self.lock_pattern.is_secure(user)?;
        if !info.is_full() {
            if info.is_managed_profile() && !secure { self.set_locked(user, false)?; }
            return Ok(());
        }
        self.require_empty_agents(user)?;
        let foreground = self.current_user.load(Ordering::Acquire) == user;
        let keyguard_showing = !foreground || self.window_manager.is_keyguard_locked()?;
        let locked = secure && keyguard_showing;
        if locked && foreground && unlocked_user == Some(user) { return Ok(()); }
        self.set_locked(user, locked)
    }

    fn set_locked(&self, user: i32, locked: bool) -> Result<(), CallbackFailure> {
        let previous = lock(&self.device_locked).insert(user, locked).unwrap_or(true);
        if previous == locked { return Ok(()); }
        self.update_keystore(user, locked)?;
        for profile in self.user_snapshot.profile_ids_signed(user, true).map_err(|error| original(&error))? {
            if self.user_snapshot.user_info(profile).map_err(|error| original(&error))?
                .is_some_and(|info| info.is_managed_profile())
                && !self.lock_pattern.is_separate_profile_challenge_enabled(profile)? {
                self.update_keystore(profile, locked)?;
            }
        }
        Ok(())
    }

    fn update_keystore(&self, user: i32, locked: bool) -> Result<(), CallbackFailure> {
        let ids = match self.context.biometric_manager().map_err(status_to_callback_failure)? {
            Some(manager) => manager.get_authenticator_ids(user)?,
            None => None,
        };
        let service = native_framework::native_framework_service_manager::check_service_original(
            "android.security.authorization")?;
        let Some(service) = service else {
            native_framework::native_log_output::warning(native_framework::native_log_output::MAIN,
                "KeystoreAuthorization", "Can not connect to keystore");
            return Ok(());
        };
        let service = service.into_interface::<dyn IKeystoreAuthorization>()
            .map_err(Status::from).map_err(status_to_callback_failure)?;
        let event = if locked { LockScreenEvent::LOCK } else { LockScreenEvent::UNLOCK };
        match service.onLockScreenEvent(event, user, None, ids.as_deref()) {
            Ok(()) => Ok(()),
            Err(error) if error.exception_code() == ExceptionCode::SERVICE_SPECIFIC => Ok(()),
            Err(error) if error.exception_code() == ExceptionCode::NULL_POINTER
                || native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::MAIN,
                    "KeystoreAuthorization", &format!("Can not connect to keystore: {error}"));
                Ok(())
            }
            Err(error) => Err(status_to_callback_failure(error)),
        }
    }

    fn register_listener(&self, mut binder: SpIBinder) -> Result<(), CallbackFailure> {
        if lock(&self.listeners).iter().any(|listener| listener.binder == binder) { return Ok(()); }
        let users = self.alive_users()?;
        for &user in &users { self.require_empty_agents(user)?; }
        let id = ObjectToken::new();
        let death = if binder.is_remote() {
            let handler = self.handler.clone();
            let mut death = DeathRecipient::new(move || {
                let _ = handler.send(Message::ListenerDied(id), MessageOptions::default());
            });
            match binder.link_to_death(&mut death) {
                Ok(()) => Some(death),
                Err(StatusCode::DEAD_OBJECT) => return Ok(()),
                Err(error) => return Err(status_to_callback_failure(Status::from(error))),
            }
        } else { None };
        lock(&self.listeners).push(RegisteredListener { id, binder, death });
        for user in users {
            // Subsumes the permitted no-agent branch of updateTrustAll on registration.
            self.notify_user(2, user)?;
            self.notify_user(1, user)?;
        }
        Ok(())
    }

    fn remove_listener(&self, predicate: impl Fn(&RegisteredListener) -> bool) {
        let retired = {
            let mut registered = lock(&self.listeners);
            registered.iter().position(predicate).map(|index| registered.remove(index))
        };
        drop(retired);
    }

    fn notify_user(&self, offset: u32, user: i32) -> Result<(), CallbackFailure> {
        let descriptor: Vec<_> = LISTENER_DESCRIPTOR.encode_utf16().collect();
        let registered: Vec<_> = lock(&self.listeners).iter()
            .map(|listener| (listener.id, listener.binder.clone())).collect();
        for (id, binder) in registered {
            let result = proxy::transact_with_descriptor(&binder, &descriptor,
                FIRST_CALL_TRANSACTION + offset, binder::binder_impl::FLAG_ONEWAY, false, |mut parcel| {
                    match offset {
                        0 => parcel.write(&user),
                        1 => {
                            // No configured agent can contribute granted trust or messages.
                            parcel.write(&false)?;
                            parcel.write(&false)?;
                            parcel.write(&user)?;
                            parcel.write(&0i32)?;
                            parcel.write(&0i32)
                        }
                        2 => { parcel.write(&false)?; parcel.write(&user) }
                        _ => unreachable!(),
                    }
                });
            match result {
                Ok(_) => (),
                Err(error) if error.transaction_error() == StatusCode::DEAD_OBJECT =>
                    self.remove_listener(|listener| listener.id == id),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        "TrustManagerService", &format!("Exception while notifying TrustListener: {error}"));
                }
                Err(error) => return Err(status_to_callback_failure(error)),
            }
        }
        Ok(())
    }

    fn refresh_keyguard_synchronously(&self) -> Result<(), CallbackFailure> {
        self.queue(Message::KeyguardShowingChanged)?;
        // The reporting Binder caller must observe the state after the original MAIN refresh.
        self.handler.handler().run_with_scissors(|| Ok(()), 0).map_err(handler_failure)?;
        Ok(())
    }

    fn query_user(&self, caller: &BinderTransactionContext, user: i32, operation: &str)
        -> binder::Result<i32> {
        self.activity_users.handle_incoming_user_for_activity_manager(caller.calling_pid(),
            caller.calling_uid(), user, false, true, Some(operation), None).map_err(|error| {
                let exception = match error {
                    ActivityManagerIncomingUserError::Security(_) => ExceptionCode::SECURITY,
                    ActivityManagerIncomingUserError::IllegalArgument(_) => ExceptionCode::ILLEGAL_ARGUMENT,
                    ActivityManagerIncomingUserError::Unavailable(_) => ExceptionCode::ILLEGAL_STATE,
                };
                Status::new_exception_str(exception, Some(&error.to_string()))
            })
    }
}

pub(crate) struct TrustManagerLifecycle(pub(crate) Arc<TrustManagerService>);

impl SystemService for TrustManagerLifecycle {
    fn name(&self) -> &'static str { "com.android.server.trust.TrustManagerService" }

    fn on_start(&self) -> Result<(), String> {
        let service = Binder::new(TrustBinder(self.0.clone()));
        native_framework::native_framework_service_manager::add_service("trust", service.as_binder())
            .map_err(|failure| failure.to_string())
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        let result = match phase {
            PHASE_SYSTEM_SERVICES_READY => self.0.alive_users().and_then(|users|
                users.into_iter().try_for_each(|user| self.0.require_empty_agents(user))),
            PHASE_THIRD_PARTY_APPS_CAN_START => self.0.refresh_all(),
            _ => Ok(()),
        };
        result.map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_starting_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.0.queue(Message::RefreshUser(user.user_id() as i32)).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_unlocking_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.0.queue(Message::RefreshUser(user.user_id() as i32)).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_switching_typed(&self, _: Option<&TargetUser>, to: &TargetUser)
        -> Result<(), SystemServicePhaseFailure> {
        self.0.queue(Message::SwitchUser(to.user_id() as i32)).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_stopped_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.0.queue(Message::RemoveUser(user.user_id() as i32)).map_err(SystemServicePhaseFailure::Original)
    }
}

struct TrustBinder(Arc<TrustManagerService>);

fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("reportUnlockAttempt", "AIDL::java::ITrustManager::reportUnlockAttempt::server"),
        3 => ("reportUnlockLockout", "AIDL::java::ITrustManager::reportUnlockLockout::server"),
        4 => ("reportEnabledTrustAgentsChanged", "AIDL::java::ITrustManager::reportEnabledTrustAgentsChanged::server"),
        5 => ("registerTrustListener", "AIDL::java::ITrustManager::registerTrustListener::server"),
        6 => ("unregisterTrustListener", "AIDL::java::ITrustManager::unregisterTrustListener::server"),
        7 => ("reportKeyguardShowingChanged", "AIDL::java::ITrustManager::reportKeyguardShowingChanged::server"),
        9 => ("isDeviceLocked", "AIDL::java::ITrustManager::isDeviceLocked::server"),
        10 => ("isDeviceSecure", "AIDL::java::ITrustManager::isDeviceSecure::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.app.trust.ITrustManager$Stub", method_name,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}

// ABI-INTEROP: JavaBBinder::onTransact
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void,
    flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}

enum Request {
    Report(Message),
    Listener(Message),
    Refresh,
    Query { secure: bool, user: i32, display: i32 },
}

impl TrustBinder {
    fn decode(offset: u32, data: &BorrowedParcel<'_>) -> Result<Request, StatusCode> {
        let request = match offset {
            0 => Request::Report(Message::UnlockAttempt { successful: data.read()?, user: data.read()? }),
            3 => Request::Report(Message::UnlockLockout { timeout_ms: data.read()?, user: data.read()? }),
            4 => Request::Report(Message::EnabledAgentsChanged(data.read()?)),
            5 => Request::Listener(Message::RegisterListener(data.read()?)),
            6 => Request::Listener(Message::UnregisterListener(data.read()?)),
            7 => return Ok(Request::Refresh),
            9 | 10 => Request::Query { secure: offset == 10, user: data.read()?, display: data.read()? },
            _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
        };
        if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
        Ok(request)
    }

    fn transact(&self, request: Request, caller: &BinderTransactionContext) -> binder::Result<Option<bool>> {
        match request {
            Request::Report(message) => {
                self.0.context.enforce_calling_or_self_permission(REPORT_PERMISSION, Some("reporting trust events"))?;
                self.0.queue(message).map(|()| None).map_err(callback_failure_to_status)
            }
            Request::Listener(message) => {
                self.0.context.enforce_calling_or_self_permission(LISTENER_PERMISSION, Some("register trust listener"))?;
                self.0.queue(message).map(|()| None).map_err(callback_failure_to_status)
            }
            Request::Refresh => {
                self.0.context.enforce_calling_or_self_permission(REPORT_PERMISSION, Some("reporting trust events"))?;
                self.0.refresh_keyguard_synchronously().map(|()| None).map_err(callback_failure_to_status)
            }
            Request::Query { secure, user, display } => {
                // The basic configuration has no VirtualDeviceManager publication.
                // A non-default display owned by that service needs its original check.
                if display != 0 && caller.calling_uid() % 100_000 >= 10_000
                    && native_framework::native_framework_service_manager::check_service_original("virtualdevice")
                        .map_err(callback_failure_to_status)?.is_some() {
                    return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                        Some("Trust query requires the VirtualDevice display owner")));
                }
                let operation = if secure { "isDeviceSecure" } else { "isDeviceLocked" };
                let mut user = self.0.query_user(caller, user, operation)?;
                let _identity = BinderCallingIdentity::clear();
                if !self.0.lock_pattern.is_separate_profile_challenge_enabled(user)
                    .map_err(callback_failure_to_status)? {
                    user = self.0.user_snapshot.profile_parent_id(user).map_err(|error|
                        Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
                }
                if secure { self.0.lock_pattern.is_secure(user).map(Some).map_err(callback_failure_to_status) }
                else { Ok(Some(lock(&self.0.device_locked).get(&user).copied().unwrap_or(true))) }
            }
        }
    }
}

impl Remotable for TrustBinder {
    fn get_descriptor() -> &'static str { "android.app.trust.ITrustManager" }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        // INIT publishes the immutable class before any Binder is constructed.
        unsafe { CLASS.expect("TrustManager Binder class initialized") }
    }

    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = match Self::decode(code - FIRST_CALL_TRANSACTION, data) {
            Ok(request) => match self.transact(request, &BinderTransactionContext::capture()) {
                Ok(value) => reply.write(&Status::ok()).and_then(|()| {
                    if let Some(value) = value { reply.write(&value)?; }
                    Ok(())
                }),
                Err(error) => dispatch.recover_service_failure(&error, reply),
            },
            Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
        };
        dispatch.finish(data, reply);
        result
    }
}
