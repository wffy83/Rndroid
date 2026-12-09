// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Registration portion of API-34 com.android.internal.content.PackageMonitor.
//!
//! One monitor uses one LoadedApk receiver dispatcher for its package, non-data and optional
//! external-storage filters. This owner creates no thread. The caller supplies the original
//! Context identity and existing Handler; event interpretation remains a separate part of this
//! same Core owner, not an Integration broadcast bus.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeApplicationContext,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverRegistrationSpec,
};
use native_handler_runtime::Handler;
use crate::native_intent::IntentFilter;
use std::sync::{Arc, Mutex};

mod events;
pub use events::{PackageEvents,PackageCallbacks};

const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_UID: u32 = 10_000;
const SYSTEM_HIGH_PRIORITY: i32 = 1000;

/// Context identity supplied by the original PackageMonitor consumer.
#[derive(Clone)]
pub struct PackageMonitorContext {
    /// The real Context, retained while its receiver dispatcher remains registered.
    pub application_context: NativeApplicationContext,
    /// Context.getPackageName(), not the identity of the package being observed.
    pub package_name: String,
    /// Context attribution tag.
    pub feature_id: Option<String>,
    /// Current user of this Context, used when register's user argument is absent.
    pub user_id: i32,
}

/// PackageMonitor's retained registration state. Dropping a handle does not unregister, matching
/// Context's strong receiver map; consumers must explicitly unregister when releasing a Context.
pub struct PackageMonitorRegistration {
    package_filter: IntentFilter,
    non_data_filter: IntentFilter,
    external_filter: IntentFilter,
    state: Mutex<RegistrationState>,
}
struct RegistrationState {
    receiver: Option<Arc<NativeRegisteredReceiver>>,
    context: Option<PackageMonitorContext>,
    handler: Option<Handler>,
}

impl PackageMonitorRegistration {
    /// Original Context.registerReceiverAsUser path on this Context's actual mMainThread.
    /// This typed entry retains the existing single monitor/receiver/filter state; no host
    /// ActivityThread substitution, extra queue or duplicate registration authority is used.
    pub fn register_in_context(&self, context: &PackageMonitorContext,
        receiver_class: &str, receiver: Box<dyn NativeBroadcastReceiver>, handler: &Handler,
        user_id: Option<i32>, external_storage: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.register_receiver_in_context(context, receiver_class, || NativeBroadcastReceiverObject::new_with_class(
            receiver_class, Box::new(ContextReceiver { receiver, _context: context.clone() })),
            handler, user_id, external_storage)
    }

    /// Same original PackageMonitor object when a consumer retains its inner receiver across
    /// unregister/register. This is not a second registration or dispatcher authority.
    pub fn register_object_in_context(&self, context: &PackageMonitorContext,
        receiver_class: &str, receiver: &NativeBroadcastReceiverObject, handler: &Handler, user_id: Option<i32>,
        external_storage: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.register_receiver_in_context(context, receiver_class, || receiver.clone(), handler, user_id, external_storage)
    }

    fn register_receiver_in_context(&self, context: &PackageMonitorContext,
        receiver_class: &str, receiver: impl FnOnce() -> NativeBroadcastReceiverObject, handler: &Handler,
        user_id: Option<i32>, external_storage: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.context.is_some() {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"Already registered".to_utf16_vec())));
            }
            // Original fields commit before each register. This memory guard never spans
            // ActivityThread/Binder/user callbacks; the original caller supplies ImfLock.
            state.context = Some(context.clone());
            state.handler = Some(handler.clone());
        }
        let receiver = receiver();
        let registered = crate::native_activity_thread_runtime::platform_receiver_in_context(
            &context.application_context, &receiver, Some(handler))?;
        // LoadedApk has already published the outward same-owner Record.
        // The original member retains the same body/Context/identity, never
        // its enclosing source back into the enclosing owner's member graph.
        let registered=Arc::new(unsafe{registered.into_inward()});
        let previous = self.state.lock().unwrap_or_else(|e| e.into_inner()).receiver.replace(registered.clone());
        drop(previous);
        let mut filters = vec![&self.package_filter, &self.non_data_filter];
        if external_storage { filters.push(&self.external_filter); }
        for filter in filters {
            let _ = registered.register_filter(ReceiverRegistrationSpec {
                filter: filter.clone(), package_name: context.package_name.clone(),
                feature_id: context.feature_id.clone(),
                receiver_id: Some(format!("{}@{}", receiver_class, receiver.identity_hash_code())),
                required_permission: None, user_id: user_id.unwrap_or(context.user_id), flags: 0,
            }).map_err(|error| error.into_callback_failure())?;
        }
        Ok(())
    }

    /// Original unregister on the same inner receiver, retaining Context's actual Throwable.
    /// Partial register failures leave mRegisteredContext committed; Context still owns its
    /// original local-forget/remote-unregister order and any not-registered exception.
    pub fn unregister_object_in_context(&self, receiver: &NativeBroadcastReceiverObject)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let context = self.state.lock().unwrap_or_else(|error| error.into_inner()).context.clone()
            .ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                &"Not registered".to_utf16_vec())))?;
        crate::native_activity_thread_runtime::platform_unregister_receiver(&context.application_context, receiver)?;
        let (receiver, context) = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            (state.receiver.take(), state.context.take())
        };
        drop(receiver);
        drop(context);
        Ok(())
    }
    /// Mirrors the three constructor filters and UserHandle.isCore(Process.myUid()).
    pub fn new(process_uid: u32) -> Self {
        let mut package_filter = IntentFilter::default();
        for action in [
            "android.intent.action.PACKAGE_ADDED",
            "android.intent.action.PACKAGE_REMOVED",
            "android.intent.action.PACKAGE_CHANGED",
            "android.intent.action.QUERY_PACKAGE_RESTART",
            "android.intent.action.PACKAGE_RESTARTED",
            "android.intent.action.PACKAGE_DATA_CLEARED",
        ] {
            package_filter.add_action(action);
        }
        package_filter.add_data_scheme("package");
        let mut non_data_filter = IntentFilter::default();
        for action in [
            "android.intent.action.UID_REMOVED",
            "android.intent.action.USER_STOPPED",
            "android.intent.action.PACKAGES_SUSPENDED",
            "android.intent.action.PACKAGES_UNSUSPENDED",
        ] {
            non_data_filter.add_action(action);
        }
        let mut external_filter = IntentFilter::default();
        for action in [
            "android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE",
            "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE",
        ] {
            external_filter.add_action(action);
        }
        if process_uid % PER_USER_RANGE < FIRST_APPLICATION_UID {
            package_filter.priority = SYSTEM_HIGH_PRIORITY;
            non_data_filter.priority = SYSTEM_HIGH_PRIORITY;
            external_filter.priority = SYSTEM_HIGH_PRIORITY;
        }
        Self {
            package_filter, non_data_filter, external_filter,
            state: Mutex::new(RegistrationState { receiver: None, context: None, handler: None }),
        }
    }

    /// Registers the original filters, in order, using one receiver and one fixed scheduler.
    /// Like PackageMonitor.register, a partial failure remains registered until unregister.
    pub fn register(
        &mut self,
        activity_thread: &NativeSystemActivityThread,
        context: &PackageMonitorContext,
        receiver: Box<dyn NativeBroadcastReceiver>,
        handler: &Handler,
        user_id: Option<i32>,
        external_storage: bool,
    ) -> Result<(), String> {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.receiver.is_some() { return Err("Already registered".to_owned()); }
            state.context = Some(context.clone());
            state.handler = Some(handler.clone());
        }
        let receiver = NativeBroadcastReceiverObject::new(
            Box::new(ContextReceiver { receiver, _context: context.clone() }));
        let registered = activity_thread.broadcast_receiver_in_context(
            &context.application_context, &receiver, Some(handler),
        ).map_err(|error| error.to_string())?;
        let registered=Arc::new(unsafe{registered.into_inward()});
        let previous = self.state.lock().unwrap_or_else(|e| e.into_inner()).receiver.replace(registered.clone());
        drop(previous);
        let receiver = registered.as_ref();
        let mut filters = vec![&self.package_filter, &self.non_data_filter];
        if external_storage { filters.push(&self.external_filter); }
        for filter in filters {
            // PackageMonitor ignores the returned sticky Intent. AMS still schedules its normal
            // initial sticky delivery through this exact receiver dispatcher.
            let _ = activity_thread.register_additional_receiver_filter(
                receiver,
                ReceiverRegistrationSpec {
                    filter: filter.clone(),
                    package_name: context.package_name.clone(),
                    feature_id: context.feature_id.clone(),
                    receiver_id: None,
                    required_permission: None,
                    user_id: user_id.unwrap_or(context.user_id),
                    flags: 0,
                },
            ).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// PackageMonitor.getRegisteredHandler retains the last scheduler even after unregister.
    pub fn registered_handler(&self) -> Option<Handler> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).handler.clone()
    }

    /// Removes all filters for the same Binder. A failed unregister does not clear the original
    /// PackageMonitor registered state; Context itself has already performed its local forget.
    pub fn unregister(&mut self) -> Result<(), String> {
        let receiver = self.state.lock().unwrap_or_else(|e| e.into_inner()).receiver.clone()
            .ok_or_else(|| "Not registered".to_owned())?;
        receiver.unregister()?;
        let (receiver, context) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (state.receiver.take(), state.context.take())
        };
        drop(receiver);
        drop(context);
        Ok(())
    }
}

// LoadedApk's receiver map must keep the real Context alive even if a caller drops its explicit
// monitor-registration handle without unregistering. No Context state or authority is copied.
struct ContextReceiver {
    receiver: Box<dyn NativeBroadcastReceiver>,
    _context: PackageMonitorContext,
}

impl NativeBroadcastReceiver for ContextReceiver {
    fn on_receive(
        &mut self, delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), crate::native_activity_thread_runtime::ReceiverCallbackError> {
        self.receiver.on_receive(delivery, pending)
    }
}
