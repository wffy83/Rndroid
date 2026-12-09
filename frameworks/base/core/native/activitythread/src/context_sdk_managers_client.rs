// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin SDK operations; callback identities and owner maps remain in their original providers.
use super::{parcel_call, receive_reference, void_call, Error, PacProxyManager, SubscriptionManager, TelephonyManager};
use native_application_abi::SharedReference;
use native_context_sdk_abi::{Complete, Reference, ReferenceResult};
use native_handler_runtime::{CallbackFailure, Handler};
use std::ffi::c_void;

/// Same Context-cached MediaSessionManager object; no session service or listener is copied here.
#[derive(Clone)]
pub struct MediaSessionManager { _object: SharedReference }
impl super::Context {
    /// Original MediaFrameworkPlatformInitializer Context-aware constructor wrapper.
    pub fn media_session_manager(&self) -> Result<MediaSessionManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_media_session_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous original MediaSessionManager result")
            .and_then(|value| value.map(|object| MediaSessionManager {
                    _object: unsafe { SharedReference::from_owned(object) },
                })
                .ok_or_else(|| Error::Original(super::null_pointer_failure())))
    }
}
/// Same getBroadcast overload for the caller's newly constructed action/package-only Intent.
/// Other Intent fields cannot be discarded by this finite constructor input form.
pub fn get_broadcast_update_current_packaged_action(context: &native_application_abi::Context,
    request: i32, action: Option<&str>, package: Option<&str>)
    -> Result<Option<NativePendingIntent>, native_handler_runtime::CallbackFailure> {
    let mut result: Option<Result<Option<Reference>, Error>> = None;
    unsafe { native_context_sdk_pending_intent_get_broadcast_update_current(context, request,
        native_context_sdk_abi::Text::optional(action), native_context_sdk_abi::Text::optional(package),
        receive_reference, (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
    result.expect("synchronous original packaged PendingIntent")
        .map(|value| value.map(NativePendingIntent::from_owner)).map_err(Error::into_callback_failure)
}
extern "C" {
    fn native_context_sdk_media_session_manager(context: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_pending_intent_get_broadcast_update_current(context: *const native_application_abi::Context,
        request: i32, action: native_context_sdk_abi::Text, package: native_context_sdk_abi::Text,
        receive: ReferenceResult, output: *mut c_void);
}

/// Opaque same Context-cached DeviceStateManager, not an APP copy of its Global.
#[derive(Clone)]
pub struct DeviceStateManager {
    object: SharedReference,
}
impl DeviceStateManager {
    /// Same allocating manager lease; no peer or Foreign Rust layout is exposed.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
    /// Same callback and actual executor, with the complete source rooted before
    /// synchronous replay, acceptance, registration failure or later queued work.
    pub fn register_callback<E: DeviceStateExecutor, T: DeviceStateCallback>(&self,
        executor: Arc<E>, callback: Arc<T>, source: &Reference) -> Result<(), native_handler_runtime::CallbackFailure> {
        let executor = executor_dispatch(executor);
        let callback = callback_dispatch(callback);
        let failure = unsafe { native_context_sdk_device_state_register(self.object.as_ptr(), &executor, &callback, source) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original callback registration with owner retirement and accepted work protected separately.
    pub fn register_bound_callback<E: DeviceStateExecutor, T: DeviceStateCallback>(&self,
        executor: Arc<E>, callback: Arc<T>, source: &native_application_abi::SourceBinding)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let executor = executor_dispatch(executor);
        let callback = callback_dispatch(callback);
        let failure = unsafe { native_context_sdk_device_state_register_bound(
            self.object.as_ptr(), &executor, &callback, source) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Removes the same callback allocation passed to the original registerCallback.
    pub fn unregister_callback<T: DeviceStateCallback>(&self, callback: &Arc<T>) {
        unsafe { native_context_sdk_device_state_unregister(self.object.as_ptr(), Arc::as_ptr(callback) as usize) };
    }
    /// Registers the exact Frame FoldStateListener identity returned by its constructor.
    pub fn register_fold_callback<E: DeviceStateExecutor>(&self, executor: Arc<E>,
        callback: &FoldStateListener, source: &Reference) -> Result<(), native_handler_runtime::CallbackFailure> {
        let executor = executor_dispatch(executor);
        let failure = unsafe { native_context_sdk_device_state_register(self.object.as_ptr(), &executor, &callback.0, source) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
}
use std::sync::Arc;

fn executor_dispatch<E: DeviceStateExecutor>(executor: Arc<E>) -> native_context_sdk_abi::DeviceStateExecutorDispatch {
    native_context_sdk_abi::DeviceStateExecutorDispatch {
        object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(executor).cast(), retain_device::<E>, release_device::<E>,
        )) },
        execute: execute_device::<E>,
    }
}

fn callback_dispatch<T: DeviceStateCallback>(callback: Arc<T>) -> native_context_sdk_abi::DeviceStateCallbackDispatch {
    native_context_sdk_abi::DeviceStateCallbackDispatch {
        object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(callback).cast(), retain_device::<T>, release_device::<T>,
        )) },
        supported: supported_device::<T>, base: base_device::<T>, current: current_device::<T>,
    }
}
/// Actual hidden Frame FoldStateListener; no folded-state array or lastResult lives in the APP.
#[derive(Clone)]
pub struct FoldStateListener(native_context_sdk_abi::DeviceStateCallbackDispatch);
/// Original Consumer<Boolean> implemented by StageCoordinator, not a second fold policy.
pub trait FoldStateConsumer: Send + Sync + 'static {
    /// Invoked after the Frame FoldStateListener has committed its original lastResult.
    fn accept_folded(&self, folded: bool) -> Result<(), native_handler_runtime::CallbackFailure>;
}
impl FoldStateListener {
    /// Original Context+Consumer constructor at the StageCoordinator call site.
    pub fn new<T: FoldStateConsumer>(context: &super::Context, consumer: Arc<T>, source: &Reference)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let consumer = native_context_sdk_abi::FoldStateConsumerDispatch {
            object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(consumer).cast(), retain_fold_consumer::<T>, release_fold_consumer::<T>,
            )) },
            accept: accept_fold_consumer::<T> };
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_fold_state_listener_new(context.base.object.as_ptr(), &consumer, source, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
}
// API: C:android.hardware.devicestate.DeviceStateManager.FoldStateListener#<init>(android.content.Context,java.util.function.Consumer<Boolean>)
unsafe extern "C" fn retain_fold_consumer<T>(value: *const c_void) { Arc::increment_strong_count(value.cast::<T>()); }
// API: C:android.hardware.devicestate.DeviceStateManager.FoldStateListener#<init>(android.content.Context,java.util.function.Consumer<Boolean>)
unsafe extern "C" fn release_fold_consumer<T>(value: *const c_void) { drop(Arc::from_raw(value.cast::<T>())); }
// API: M:java.util.function.Consumer#accept(T)
unsafe extern "C" fn accept_fold_consumer<T: FoldStateConsumer>(value: *const c_void, folded: bool) -> *mut c_void {
    (*value.cast::<T>()).accept_folded(folded).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Original DeviceStateCallback virtuals. FoldStateListener overrides only current-state.
pub trait DeviceStateCallback: Send + Sync + 'static {
    /// Original default method is empty.
    fn on_supported_states_changed(&self, _states: &[i32]) -> Result<(), native_handler_runtime::CallbackFailure> { Ok(()) }
    /// Original default method is empty.
    fn on_base_state_changed(&self, _state: i32) -> Result<(), native_handler_runtime::CallbackFailure> { Ok(()) }
    /// Original abstract current-state callback.
    fn on_state_changed(&self, state: i32) -> Result<(), native_handler_runtime::CallbackFailure>;
}
/// Concrete original Executor input, retaining its own inline/post/rejection semantics.
pub trait DeviceStateExecutor: Send + Sync + 'static {
    /// Executes the original queued Runnable, never a second manager/Handler.
    fn execute_device_state(&self, task: DeviceStateRunnable) -> Result<(), native_handler_runtime::CallbackFailure>;
}
/// Original Frame Runnable and supplying code; the consumer cannot read its private state.
pub struct DeviceStateRunnable { object: SharedReference, run: unsafe extern "C" fn(*const c_void) -> *mut c_void }
impl DeviceStateRunnable {
    /// Original Runnable.run, preserving the actual producer's owned failure.
    pub fn run(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { (self.run)(self.object.as_ptr()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
}
// API: M:android.hardware.devicestate.DeviceStateManager#registerCallback(java.util.concurrent.Executor,android.hardware.devicestate.DeviceStateManager.DeviceStateCallback)
unsafe extern "C" fn retain_device<T>(value: *const c_void) { Arc::increment_strong_count(value.cast::<T>()); }
// API: M:android.hardware.devicestate.DeviceStateManager#registerCallback(java.util.concurrent.Executor,android.hardware.devicestate.DeviceStateManager.DeviceStateCallback)
unsafe extern "C" fn release_device<T>(value: *const c_void) { drop(Arc::from_raw(value.cast::<T>())); }
// API: M:java.util.concurrent.Executor#execute(Runnable)
unsafe extern "C" fn execute_device<E: DeviceStateExecutor>(value: *const c_void, object: Reference,
    run: unsafe extern "C" fn(*const c_void) -> *mut c_void) -> *mut c_void {
    (*value.cast::<E>()).execute_device_state(DeviceStateRunnable {
        object: SharedReference::from_owned(object),
        run,
    }).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// API: M:android.hardware.devicestate.DeviceStateManager.DeviceStateCallback#onSupportedStatesChanged(int[])
unsafe extern "C" fn supported_device<T: DeviceStateCallback>(value: *const c_void, states: *const i32, len: usize) -> *mut c_void {
    (*value.cast::<T>()).on_supported_states_changed(if len == 0 { &[] } else { std::slice::from_raw_parts(states, len) }).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// API: M:android.hardware.devicestate.DeviceStateManager.DeviceStateCallback#onBaseStateChanged(int)
unsafe extern "C" fn base_device<T: DeviceStateCallback>(value: *const c_void, state: i32) -> *mut c_void {
    (*value.cast::<T>()).on_base_state_changed(state).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
// API: M:android.hardware.devicestate.DeviceStateManager.DeviceStateCallback#onStateChanged(int)
unsafe extern "C" fn current_device<T: DeviceStateCallback>(value: *const c_void, state: i32) -> *mut c_void {
    (*value.cast::<T>()).on_state_changed(state).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
extern "C" {
    fn native_context_sdk_fold_state_listener_new(context: *const c_void,
        consumer: *const native_context_sdk_abi::FoldStateConsumerDispatch, source: *const Reference,
        output: *mut native_context_sdk_abi::DeviceStateCallbackDispatch) -> *mut c_void;
    fn native_context_sdk_device_state_register(manager: *const c_void,
        executor: *const native_context_sdk_abi::DeviceStateExecutorDispatch,
        callback: *const native_context_sdk_abi::DeviceStateCallbackDispatch, source: *const Reference) -> *mut c_void;
    fn native_context_sdk_device_state_register_bound(manager: *const c_void,
        executor: *const native_context_sdk_abi::DeviceStateExecutorDispatch,
        callback: *const native_context_sdk_abi::DeviceStateCallbackDispatch,
        source: *const native_application_abi::SourceBinding) -> *mut c_void;
    fn native_context_sdk_device_state_unregister(manager: *const c_void, identity: usize);
}
impl super::Context {
    /// Performs the original non-null Context constructor/lookup at this call.
    pub fn device_state_manager(&self) -> Result<DeviceStateManager, Error> {
        self.device_state_manager_or_none()?
            .ok_or_else(|| Error::Original(super::null_pointer_failure()))
    }

    /// Original nullable Context.getSystemService(DeviceStateManager.class) lookup.
    pub fn device_state_manager_or_none(&self) -> Result<Option<DeviceStateManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_device_state_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous Context DeviceStateManager")
            .map(|manager| manager.map(|object| DeviceStateManager { object: unsafe { SharedReference::from_owned(object) } }))
    }
}
extern "C" {
    fn native_context_sdk_device_state_manager(context: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
}
impl super::DropBoxManager {
    /// Original String UTF-16 addText overload; preserves the original encoding Throwable.
    pub fn add_text_utf16(&self, tag: &str, units: &[u16]) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_dropbox_add_text(self.0.as_ptr(),
            native_context_sdk_abi::Text::required(tag), units.as_ptr(), units.len(), receive, output) })
    }
}
extern "C" {
    fn native_context_sdk_dropbox_add_text(owner: *const c_void, tag: native_context_sdk_abi::Text,
        units: *const u16, len: usize, receive: Complete, output: *mut c_void);
}
extern "C" {
    fn native_context_sdk_telephony_create_for_subscription_id(owner: *const c_void, id: i32,
        receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_subscription_active_info(owner: *const c_void, parcel: *mut c_void,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_subscription_add_direct(owner: *const c_void,
        listener: *const native_subscription_listener_sdk::SubscriptionListenerReference,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_subscription_add_post(owner: *const c_void, handler: *const c_void,
        listener: *const native_subscription_listener_sdk::SubscriptionListenerReference,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_subscription_remove(owner: *const c_void,
        listener: *const native_subscription_listener_sdk::SubscriptionListenerReference,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_pac_add_listener(owner: *const c_void, listener: *const c_void,
        receive: Complete, output: *mut c_void);
}
impl TelephonyManager {
    /// The original derived instance, never a client-local manager cache.
    pub fn create_for_subscription_id(&self, id: i32) -> Self {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_telephony_create_for_subscription_id(self.0.as_ptr(), id,
            receive_reference, (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let manager = result.expect("synchronous original derived manager")
            .expect("original non-throwing constructor").expect("non-null original manager");
        Self(unsafe { SharedReference::from_owned(manager) })
    }
    /// Borrows the original TelephonyManager issued by the Framework SDK.
    #[doc(hidden)]
    pub fn borrowed_instance_handle(&self) -> *const c_void { self.0.as_ptr() }
}
/// Immutable values actually consumed from SubscriptionInfo, without platform query state.
pub struct ActiveSubscriptionInfo {
    /// Original subscription ID.
    pub subscription_id: i32,
    /// Original carrier ID.
    pub carrier_id: i32,
}
/// Immutable fields actually read by PhoneAccountHandleMigrationUtils. A real null list
/// element and a nullable ICC ID are not converted to invented subscriptions or empty IDs.
pub struct SubscriptionInfo {
    /// Original getSubscriptionId value.
    pub subscription_id: i32,
    /// Original getIccId value.
    pub icc_id: Option<Vec<u16>>,
}
impl SubscriptionManager {
    /// Subscription and logical-slot IDs from the original complete active list.
    pub fn complete_active_subscription_slots(&self) -> Result<Vec<Option<(i32, i32)>>, Error> {
        extern "C" {
            fn native_context_sdk_subscription_complete_active_slots(owner: *const c_void,
                parcel: *mut c_void, receive: Complete, output: *mut c_void);
        }
        let parcel = parcel_call(|parcel, receive, output| unsafe {
            native_context_sdk_subscription_complete_active_slots(self.0.as_ptr(), parcel, receive, output)
        })?;
        let count: i32 = parcel.read().map_err(Error::Parcel)?;
        if count < 0 { return Err(Error::Parcel(binder::StatusCode::BAD_VALUE)); }
        (0..count).map(|_| {
            if !parcel.read::<bool>().map_err(Error::Parcel)? { return Ok(None); }
            let subscription = parcel.read().map_err(Error::Parcel)?;
            let slot = parcel.read().map_err(Error::Parcel)?;
            Ok(Some((subscription, slot)))
        }).collect()
    }

    fn subscription_infos(&self, id: Option<i32>) -> Result<Vec<Option<SubscriptionInfo>>, Error> {
        extern "C" {
            fn native_context_sdk_subscription_all_infos(owner: *const c_void,
                parcel: *mut c_void, receive: Complete, output: *mut c_void);
            fn native_context_sdk_subscription_one_info(owner: *const c_void, id: i32,
                parcel: *mut c_void, receive: Complete, output: *mut c_void);
        }
        let parcel = parcel_call(|parcel, receive, output| unsafe {
            match id {
                None => native_context_sdk_subscription_all_infos(self.0.as_ptr(), parcel, receive, output),
                Some(id) => native_context_sdk_subscription_one_info(self.0.as_ptr(), id, parcel, receive, output),
            }
        })?;
        let count: i32 = parcel.read().map_err(Error::Parcel)?;
        if count < 0 { return Err(Error::Parcel(binder::StatusCode::BAD_VALUE)); }
        (0..count).map(|_| {
            if !parcel.read::<bool>().map_err(Error::Parcel)? { return Ok(None); }
            Ok(Some(SubscriptionInfo { subscription_id: parcel.read().map_err(Error::Parcel)?,
                icc_id: parcel.read().map_err(Error::Parcel)? }))
        }).collect()
    }
    /// Original non-null all-info list; permission/runtime failures are not caught as empty.
    pub fn all_subscription_info_list(&self) -> Result<Vec<Option<SubscriptionInfo>>, Error> {
        self.subscription_infos(None)
    }
    /// Original nullable active info, not a client-side list lookup or cache.
    pub fn active_subscription_info(&self, id: i32) -> Result<Option<SubscriptionInfo>, Error> {
        let mut values = self.subscription_infos(Some(id))?;
        if values.len() != 1 { return Err(Error::Parcel(binder::StatusCode::BAD_VALUE)); }
        Ok(values.pop().unwrap())
    }
    /// Original nullable active-list query and its two reached value projections.
    pub fn active_subscription_info_list(&self) -> Result<Option<Vec<ActiveSubscriptionInfo>>, Error> {
        let parcel = parcel_call(|parcel, receive, output| unsafe {
            native_context_sdk_subscription_active_info(self.0.as_ptr(), parcel, receive, output) })?;
        if !parcel.read::<bool>().map_err(Error::Parcel)? { return Ok(None); }
        let count: i32 = parcel.read().map_err(Error::Parcel)?;
        if count < 0 { return Err(Error::Parcel(binder::StatusCode::BAD_VALUE)); }
        (0..count).map(|_| Ok(ActiveSubscriptionInfo {
            subscription_id: parcel.read().map_err(Error::Parcel)?,
            carrier_id: parcel.read().map_err(Error::Parcel)?,
        })).collect::<Result<Vec<_>, Error>>().map(Some)
    }
    /// Original direct Executor; constructing the listener on a background Looper does not post.
    pub fn add_on_subscriptions_changed_listener_direct(&self,
        listener: &native_subscription_listener_sdk::OnSubscriptionsChangedListener) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_subscription_add_direct(
            self.0.as_ptr(), listener.reference(), receive, output) })
    }
    /// Original Handler.post Executor with its accepted-registration lifetime.
    pub fn add_on_subscriptions_changed_listener_with_handler_post(&self, handler: &Handler,
        listener: &native_subscription_listener_sdk::OnSubscriptionsChangedListener) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_subscription_add_post(
            self.0.as_ptr(), handler.clone().into_owned_native_handle(), listener.reference(), receive, output) })
    }
    /// Original null-listener early return and remove-after-success behavior.
    pub fn remove_on_subscriptions_changed_listener(&self,
        listener: Option<&native_subscription_listener_sdk::OnSubscriptionsChangedListener>) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_subscription_remove(
            self.0.as_ptr(), listener.map_or(std::ptr::null(), |value| value.reference()), receive, output) })
    }
}
impl PacProxyManager {
    /// Original PAC listener API, retaining its real Handler/callback object.
    pub fn add_pac_proxy_installed_listener(&self,
        listener: &native_pac_proxy_manager_client::PacProxyInstalledListener) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_pac_add_listener(
            self.0.as_ptr(), listener.as_native_handle(), receive, output) })
    }
}

impl super::NetworkPolicyManager {
    /// Original callback API through the canonical stateless SDK, preserving its identity.
    pub fn register_network_policy_callback(&self,
        callback: std::sync::Arc<dyn native_network_policy_manager_client::NetworkPolicyCallback>)
        -> Result<(), Error> {
        let _context = &self.1;
        native_network_policy_manager_client::NetworkPolicyManager::from_reference(self.0.as_reference())
            .register_network_policy_callback(callback).map_err(Error::Framework)
    }
}
impl super::StatsManager {
    /// Original queued pull callback with the canonical C executor/work ownership contract.
    pub fn set_pull_atom_callback_queued(&self, atom: i32,
        metadata: Option<&native_stats_manager_client::PullAtomMetadata>,
        executor: std::sync::Arc<dyn native_stats_manager_client::StatsPullExecutor>,
        callback: std::sync::Arc<dyn native_stats_manager_client::StatsPullAtomCallback>)
        -> Result<(), Error> {
        let _context = &self.1;
        native_stats_manager_client::StatsManager::from_reference(self.0.as_reference())
            .set_pull_atom_callback_queued(atom, metadata, executor, callback)
            .map_err(|error| Error::Original(error.into_callback_failure()))
    }
}

/// The actual PendingIntent returned by its original getBroadcast API; no class state here.
#[derive(Clone)]
pub struct NativePendingIntent(SharedReference);
impl NativePendingIntent {
    fn from_owner(reference: Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(reference) })
    }

    /// Borrows the same allocating producer's operation object for RemoteAction construction.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original getBroadcast, retaining the same Context-selected sender and original extras.
    pub fn get_broadcast(context: &native_application_abi::Context, request: i32,
        intent: &native_intent_sdk::Intent, flags: u32) -> Result<Option<Self>, CallbackFailure> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe {
            native_context_sdk_pending_intent_get_broadcast_intent(context, request,
                intent.as_reference(), flags, receive_reference,
                (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast());
        }
        result.expect("synchronous original PendingIntent result")
            .map(|value| value.map(Self::from_owner)).map_err(Error::into_callback_failure)
    }
}
/// Original selected getBroadcast overload, retaining the same Context and operation object.
pub fn get_broadcast_immutable_action(context: &native_application_abi::Context,
    request: i32, action: Option<&str>) -> Result<Option<NativePendingIntent>, native_handler_runtime::CallbackFailure> {
    let mut result: Option<Result<Option<Reference>, Error>> = None;
    unsafe { native_context_sdk_pending_intent_get_broadcast(context, request,
        native_context_sdk_abi::Text::optional(action), receive_reference,
        (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
    result.expect("synchronous original PendingIntent result").map(|value| value.map(NativePendingIntent::from_owner))
        .map_err(Error::into_callback_failure)
}
extern "C" {
    fn native_context_sdk_pending_intent_get_broadcast_intent(context: *const native_application_abi::Context,
        request: i32, intent: *const Reference, flags: u32, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_alarm_set_exact_and_allow_while_idle(owner: *const c_void, alarm_type: i32,
        trigger: i64, operation: *const Reference, receive: Complete, output: *mut c_void);
    fn native_context_sdk_pending_intent_get_broadcast(context: *const native_application_abi::Context,
        request: i32, action: native_context_sdk_abi::Text, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_alarm_set_inexact_repeating(owner: *const c_void, alarm_type: i32,
        trigger: i64, interval: i64, operation: *const Reference, receive: Complete, output: *mut c_void);
    fn native_context_sdk_alarm_set_listener_legacy(owner: *const c_void, alarm_type: i32,
        trigger: i64, tag: native_context_sdk_abi::Text, listener: *const c_void,
        handler: *const c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_alarm_next_clock(owner: *const c_void, user: i32,
        present: *mut bool, trigger: *mut i64, receive: Complete, output: *mut c_void);
    fn native_context_sdk_alarm_set_listener_exact(owner: *const c_void, alarm_type: i32,
        trigger: i64, tag: native_context_sdk_abi::Text, listener: *const c_void,
        handler: *const c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_alarm_cancel_listener(owner: *const c_void, listener: *const c_void,
        receive: Complete, output: *mut c_void);
}
impl super::AlarmManager {
    /// Original AlarmManager.setExactAndAllowWhileIdle PendingIntent overload.
    pub fn set_exact_and_allow_while_idle(&self, alarm_type: i32, trigger: i64,
        operation: Option<&NativePendingIntent>) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_alarm_set_exact_and_allow_while_idle(self.0.as_ptr(), alarm_type,
                trigger, operation.map_or(std::ptr::null(), |value| value.as_reference()),
                receive, output)
        })
    }
    /// Original nullable PendingIntent overload with the original same operation identity.
    pub fn set_inexact_repeating(&self, alarm_type: i32, trigger: i64, interval: i64,
        operation: Option<&NativePendingIntent>) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_alarm_set_inexact_repeating(
            self.0.as_ptr(), alarm_type, trigger, interval, operation.map_or(std::ptr::null(), |value| value.as_reference()),
            receive, output) })
    }
    /// Original legacy exact-length selection, retaining its explicit/null Handler semantics.
    pub fn set_listener_legacy(&self, alarm_type: i32, trigger: i64, tag: Option<&str>,
        listener: &native_alarm_listener_sdk::OnAlarmListener, handler: Option<&Handler>) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_alarm_set_listener_legacy(
            self.0.as_ptr(), alarm_type, trigger, native_context_sdk_abi::Text::optional(tag),
            listener.as_native_handle(), handler.map_or(std::ptr::null(), |handler|
                handler.clone().into_owned_native_handle()), receive, output) })
    }

    /// Trigger time of the original nullable getNextAlarmClock result.
    pub fn next_alarm_clock_time(&self, user: i32) -> Result<Option<i64>, Error> {
        let mut present = false;
        let mut trigger = 0;
        void_call(|receive, output| unsafe {
            native_context_sdk_alarm_next_clock(self.0.as_ptr(), user, &mut present, &mut trigger,
                receive, output)
        })?;
        Ok(present.then_some(trigger))
    }

    /// Original setExact(type, time, tag, listener, target Handler).
    pub fn set_listener_exact(&self, alarm_type: i32, trigger: i64, tag: Option<&str>,
        listener: &native_alarm_listener_sdk::OnAlarmListener, handler: Option<&Handler>,
    ) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_alarm_set_listener_exact(self.0.as_ptr(), alarm_type, trigger,
                native_context_sdk_abi::Text::optional(tag), listener.as_native_handle(),
                handler.map_or(std::ptr::null(), |handler| handler.clone().into_owned_native_handle()),
                receive, output)
        })
    }

    /// Cancels the same OnAlarmListener identity registered with this manager.
    pub fn cancel_listener(&self, listener: &native_alarm_listener_sdk::OnAlarmListener)
        -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_alarm_cancel_listener(self.0.as_ptr(), listener.as_native_handle(),
                receive, output)
        })
    }
}
