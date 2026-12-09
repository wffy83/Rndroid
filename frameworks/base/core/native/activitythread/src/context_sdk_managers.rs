// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached Telephony, Subscription and PAC API calls on their same Context-cached owners.
use super::{complete, reference_result, Error};
use native_context_sdk_abi::{Complete, Reference, ReferenceResult};
use native_application_abi::SharedReference;
use native_handler_runtime::Handler;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use native_context_sdk_abi::{DeviceStateCallbackDispatch, DeviceStateExecutorDispatch, FoldStateConsumerDispatch};
use native_handler_runtime::CallbackFailure;

#[derive(Clone)]
enum DeviceSource {
    Retained(SharedReference),
    Bound(native_application_abi::SourceBinding),
}

impl DeviceSource {
    fn acquire(&self) -> Option<SharedReference> {
        match self {
            Self::Retained(source) => Some(source.clone()),
            Self::Bound(source) => source.rooted_shared(),
        }
    }
}

struct DeviceCallback {
    dispatch: Option<DeviceStateCallbackDispatch>,
    // Last: supplying callback release has returned before the source can retire.
    _source: DeviceSource,
}
impl DeviceCallback {
    fn call(&self, operation: impl FnOnce(&DeviceStateCallbackDispatch) -> *mut c_void)
        -> Result<(), CallbackFailure> {
        let dispatch = self.dispatch.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let failure = operation(dispatch);
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl crate::native_device_state_framework::DeviceStateCallback for DeviceCallback {
    fn sdk_identity(&self) -> Option<usize> { Some(self.dispatch.as_ref().map_or(0, |value| value.object.as_ptr() as usize)) }
    fn on_supported_states_changed_original(&self, states: Vec<i32>) -> Result<(), CallbackFailure> {
        self.call(|value| unsafe { (value.supported)(value.object.as_ptr(), states.as_ptr(), states.len()) })
    }
    fn on_base_state_changed_original(&self, state: i32) -> Result<(), CallbackFailure> {
        self.call(|value| unsafe { (value.base)(value.object.as_ptr(), state) })
    }
    fn on_state_changed_original(&self, state: i32) -> Result<(), CallbackFailure> {
        self.call(|value| unsafe { (value.current)(value.object.as_ptr(), state) })
    }
}
struct DeviceExecutor { dispatch: Option<DeviceStateExecutorDispatch>, source: DeviceSource }
type DeviceTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
struct DeviceRunnable { task: Mutex<Option<DeviceTask>>, _source: SharedReference }
impl crate::native_device_state_framework::CallbackExecutor for DeviceExecutor {
    fn execute(&self, task: DeviceTask) -> Result<(), CallbackFailure> {
        let dispatch = self.dispatch.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(source) = self.source.acquire() else { return Ok(()) };
        let command = Arc::new(DeviceRunnable { task: Mutex::new(Some(task)), _source: source.clone() });
        let failure = unsafe { (dispatch.execute)(dispatch.object.as_ptr(),
            Reference::from_raw_parts( Arc::into_raw(command).cast(), retain_device_runnable,
                release_device_runnable ), run_device_runnable) };
        // This independent Frame lease covers the complete foreign execute return/release.
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn retain_device_runnable(value: *const c_void) { Arc::increment_strong_count(value.cast::<DeviceRunnable>()); }
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn release_device_runnable(value: *const c_void) { drop(Arc::from_raw(value.cast::<DeviceRunnable>())); }
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn run_device_runnable(value: *const c_void) -> *mut c_void {
    let value = &*value.cast::<DeviceRunnable>();
    let task = value.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let result = match task { Some(task) => task(), None => Err(CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData,
            "NativeBoundary: concrete DeviceState Shell executor repeated a once-accepted Runnable"))) };
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original DeviceStateManager delegates its actual callback and Executor to the shared Global.
/// # Safety
/// manager is its issued Frame object, dispatch tables are borrowed, and source
/// is the same complete APP/callback graph root retained before registration/replay.
// API: M:android.hardware.devicestate.DeviceStateManager#registerCallback(java.util.concurrent.Executor,android.hardware.devicestate.DeviceStateManager.DeviceStateCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_state_register(manager: *const c_void,
    executor: *const DeviceStateExecutorDispatch, callback: *const DeviceStateCallbackDispatch,
    source: *const Reference) -> *mut c_void {
    let source = DeviceSource::Retained(SharedReference::from_owned(
        source.as_ref().expect("paired registration-source transport").clone(),
    ));
    register_device_state(manager, executor, callback, source)
}

/// Same original callback registration, with a resident weak issuer and one work lease per post.
/// # Safety
/// All pointers are same-image, live issuer/manager/table borrows during registration.
// API: M:android.hardware.devicestate.DeviceStateManager#registerCallback(java.util.concurrent.Executor,android.hardware.devicestate.DeviceStateManager.DeviceStateCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_state_register_bound(manager: *const c_void,
    executor: *const DeviceStateExecutorDispatch, callback: *const DeviceStateCallbackDispatch,
    source: *const native_application_abi::SourceBinding) -> *mut c_void {
    let source = source.as_ref().expect("paired DeviceState callback source");
    let Some(_registration) = source.rooted() else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    register_device_state(manager, executor, callback, DeviceSource::Bound(source.clone()))
}

unsafe fn register_device_state(manager: *const c_void,
    executor: *const DeviceStateExecutorDispatch, callback: *const DeviceStateCallbackDispatch,
    source: DeviceSource) -> *mut c_void {
    let callback = Arc::new(DeviceCallback { dispatch: callback.as_ref().cloned(), _source: source.clone() });
    let executor = Arc::new(DeviceExecutor { dispatch: executor.as_ref().cloned(), source });
    (*manager.cast::<super::super::NativeContextDeviceStateManager>())
        .register_callback_with_executor(callback, executor).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original unregisterCallback on the same Global wrapper registration.
/// # Safety
/// The manager and callback identity must come from the paired registration API.
// API: M:android.hardware.devicestate.DeviceStateManager#unregisterCallback(android.hardware.devicestate.DeviceStateManager.DeviceStateCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_state_unregister(
    manager: *const c_void, identity: usize,
) {
    (*manager.cast::<super::super::NativeContextDeviceStateManager>())
        .unregister_sdk_callback(identity);
}
struct FoldConsumer { dispatch: Option<FoldStateConsumerDispatch>, source: SharedReference }
impl FoldConsumer {
    fn accept(&self, folded: bool) -> Result<(), CallbackFailure> {
        let dispatch = self.dispatch.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let failure = unsafe { (dispatch.accept)(dispatch.object.as_ptr(), folded) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
// API: C:android.hardware.devicestate.DeviceStateManager.FoldStateListener#<init>(android.content.Context,java.util.function.Consumer<Boolean>)
unsafe extern "C" fn retain_fold(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<crate::native_device_state_framework::FoldStateListener>());
}
// API: C:android.hardware.devicestate.DeviceStateManager.FoldStateListener#<init>(android.content.Context,java.util.function.Consumer<Boolean>)
unsafe extern "C" fn release_fold(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<crate::native_device_state_framework::FoldStateListener>()));
}
// API: M:android.hardware.devicestate.DeviceStateManager.DeviceStateCallback#onSupportedStatesChanged(int[])
unsafe extern "C" fn fold_supported(value: *const c_void, states: *const i32, len: usize) -> *mut c_void {
    use crate::native_device_state_framework::DeviceStateCallback;
    (*value.cast::<crate::native_device_state_framework::FoldStateListener>())
        .on_supported_states_changed_original(if len == 0 { Vec::new() } else { std::slice::from_raw_parts(states, len).to_vec() })
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.hardware.devicestate.DeviceStateManager.DeviceStateCallback#onBaseStateChanged(int)
unsafe extern "C" fn fold_base(value: *const c_void, state: i32) -> *mut c_void {
    use crate::native_device_state_framework::DeviceStateCallback;
    (*value.cast::<crate::native_device_state_framework::FoldStateListener>()).on_base_state_changed_original(state)
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.hardware.devicestate.DeviceStateManager.DeviceStateCallback#onStateChanged(int)
unsafe extern "C" fn fold_current(value: *const c_void, state: i32) -> *mut c_void {
    use crate::native_device_state_framework::DeviceStateCallback;
    (*value.cast::<crate::native_device_state_framework::FoldStateListener>()).on_state_changed_original(state)
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// The original hidden FoldStateListener constructor, retaining its Frame state.
/// # Safety
/// context is the original issued Context, optional consumer is borrowed; output
/// is written only on success and source is the complete real caller/image root.
// API: C:android.hardware.devicestate.DeviceStateManager.FoldStateListener#<init>(android.content.Context,java.util.function.Consumer<Boolean>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_fold_state_listener_new(context: *const c_void,
    consumer: *const FoldStateConsumerDispatch, source: *const Reference,
    output: *mut DeviceStateCallbackDispatch) -> *mut c_void {
    let source = source.as_ref().expect("paired FoldStateListener source transport");
    let delegate = FoldConsumer { dispatch: consumer.as_ref().cloned(), source: SharedReference::from_owned(source.clone()) };
    let result = crate::native_device_state_framework::FoldStateListener::new_original(|id| {
        let context = context.cast::<super::super::NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        context.context_int_array(id).map_err(|error| error.into_callback_failure())
    }, move |folded| delegate.accept(folded));
    match result {
        Ok(value) => { output.write(DeviceStateCallbackDispatch {
            object: SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(value).cast(), retain_fold, release_fold,
            )),
            supported: fold_supported, base: fold_base, current: fold_current }); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Same Context-cached original MediaSessionManager, including its legal nullable service field.
/// # Safety
/// Original Context and synchronous result sink are live; result retains actual fields/Context.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_media_session_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    reference_result((*context.cast::<super::super::NativeApplicationContext>()).media_session_manager()
        .map(Some).map_err(Error::Original), receive, output);
}

/// Original newly constructed packaged action Intent getBroadcast with UPDATE_CURRENT|IMMUTABLE.
/// # Safety
/// Same Context, selected plain action/package strings and synchronous result sink remain live.
// API: M:android.app.PendingIntent#getBroadcast(android.content.Context,int,android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pending_intent_get_broadcast_update_current(
    context: *const native_application_abi::Context, request: i32, action: super::Text, package: super::Text,
    receive: ReferenceResult, output: *mut c_void) {
    let intent = crate::native_intent::Intent { action: super::text(action).map(str::to_owned),
        package_name: super::text(package).map(str::to_owned), ..Default::default() };
    reference_result(crate::native_pending_intent_client::get_broadcast_notification_update_current(
        &*context, request, intent).map_err(Error::Original), receive, output);
}

/// The same Context-cached DeviceStateManager; construction and its Global
/// registration remain in their original Framework owner.
/// # Safety
/// Context is its allocating ContextImpl's live issuer and receive is synchronous.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_state_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    reference_result((*context.cast::<super::super::NativeApplicationContext>()).device_state_manager()
        .map(Some).map_err(Error::Original), receive, output);
}

// API: M:android.os.DropBoxManager#addText(String,String)
#[no_mangle]
/// Original addText UTF-16 encoding and target-SDK/RemoteException/logging behavior.
/// # Safety
/// Original manager, String units, tag and completion sink are borrowed live.
pub unsafe extern "C" fn native_context_sdk_dropbox_add_text(owner: *const c_void,
    tag: super::Text, units: *const u16, len: usize, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextDropBoxManager>())
        .add_text_utf16(super::text(tag).expect("non-null tag"),
            if len == 0 { &[] } else { std::slice::from_raw_parts(units, len) })
        .map_err(|error| match error {
            super::super::DropBoxAddError::Service(status) => Error::Framework(status),
            super::super::DropBoxAddError::Encoding(error) => {
                let cause = error.into_cause();
                Error::Original(native_handler_runtime::CallbackFailure::from_uncaught(
                    native_thread_client::UncaughtFailure {
                        error: native_thread_client::Failure { payload: cause.context,
                            destroy: cause.release, describe: cause.describe },
                        print_stack: cause.print_stack, readout: cause.readout, thread_death: false,
                    }))
            }
            error => Error::Original(native_handler_runtime::CallbackFailure::new(error)),
        });
    complete(result, receive, output);
}

// API: M:android.app.PendingIntent#getBroadcast(android.content.Context,int,android.content.Intent,int)
#[no_mangle]
/// Original immutable action getBroadcast, including resolver and authority lookup timing.
/// # Safety
/// Context table, action and completion are borrowed live through synchronous creation.
pub unsafe extern "C" fn native_context_sdk_pending_intent_get_broadcast(
    context: *const native_application_abi::Context, request: i32, action: super::Text,
    receive: ReferenceResult, output: *mut c_void) {
    let result = crate::native_pending_intent_client::get_broadcast_immutable_action(&*context, request,
        super::text(action)).map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original PendingIntent.getBroadcast with a real Intent and its original extras.
/// # Safety
/// Context, nullable Intent, and synchronous result sink are borrowed through return.
// API: M:android.app.PendingIntent#getBroadcast(android.content.Context,int,android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pending_intent_get_broadcast_intent(
    context: *const native_application_abi::Context, request: i32, intent: *const Reference, flags: u32,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (|| {
        let reference = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_pending_intent_client::get_broadcast_intent(&*context, request, reference, flags)
    })().map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original exact PendingIntent alarm, including service validation of a null operation.
/// # Safety
/// The manager and optional operation are their actual Frame-issued references.
// API: M:android.app.AlarmManager#setExactAndAllowWhileIdle(int,long,android.app.PendingIntent)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_alarm_set_exact_and_allow_while_idle(owner: *const c_void,
    alarm_type: i32, trigger: i64, operation: *const Reference, receive: Complete, output: *mut c_void) {
    let operation = operation.as_ref().map(|reference|
        &*reference.as_ptr().cast::<crate::native_pending_intent_client::NativePendingIntent>());
    let result = (*owner.cast::<super::super::NativeContextAlarmManager>())
        .set_exact_and_allow_while_idle(alarm_type, trigger, operation).map_err(Error::Framework);
    complete(result, receive, output);
}
// API: M:android.app.AlarmManager#setInexactRepeating(int,long,long,android.app.PendingIntent)
#[no_mangle]
/// Original AlarmManager operation borrowing the same PendingIntent object.
/// # Safety
/// Operation is null or a live getBroadcast result; manager and sink remain live.
pub unsafe extern "C" fn native_context_sdk_alarm_set_inexact_repeating(owner: *const c_void,
    alarm_type: i32, trigger: i64, interval: i64, operation: *const Reference,
    receive: Complete, output: *mut c_void) {
    let operation = operation.as_ref().map(|reference|
        &*reference.as_ptr().cast::<crate::native_pending_intent_client::NativePendingIntent>());
    complete((*owner.cast::<super::super::NativeContextAlarmManager>())
        .set_inexact_repeating(alarm_type, trigger, interval, operation)
        .map_err(Error::Framework), receive, output);
}
// API: M:android.app.AlarmManager#set(int,long,String,android.app.AlarmManager.OnAlarmListener,android.os.Handler)
#[no_mangle]
/// Original listener overload with its constructor-captured target SDK and executor.
/// # Safety
/// Listener is borrowed; non-null Handler transfers one canonical owner lease.
pub unsafe extern "C" fn native_context_sdk_alarm_set_listener_legacy(owner: *const c_void,
    alarm_type: i32, trigger: i64, tag: super::Text, listener: *const c_void,
    handler: *const c_void, receive: Complete, output: *mut c_void) {
    let listener = native_alarm_listener_sdk::OnAlarmListener::from_borrowed_handle(listener);
    let handler = (!handler.is_null()).then(|| Handler::from_owned_native_handle(handler));
    complete((*owner.cast::<super::super::NativeContextAlarmManager>())
        .set_listener_legacy(alarm_type, trigger, super::text(tag), &listener, handler.as_ref())
        .map_err(Error::Framework), receive, output);
}

/// Original AlarmManager's cached delegate for the selected user's alarm. The
/// caller reads only AlarmClockInfo.getTriggerTime; null remains separate.
/// # Safety
/// Owner, result sink and caller-owned output slots stay live through return.
// API: M:android.app.AlarmManager#getNextAlarmClock(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_alarm_next_clock(
    owner: *const c_void, user: i32, present: *mut bool, trigger: *mut i64,
    receive: Complete, output: *mut c_void,
) {
    let result = (*owner.cast::<super::super::NativeContextAlarmManager>())
        .next_alarm_clock_time(user).map_err(alarm_framework_error).map(|alarm| {
            present.write(alarm.is_some());
            if let Some(time) = alarm { trigger.write(time); }
        });
    complete(result, receive, output);
}

/// Original listener setExact selects WINDOW_EXACT and zero interval.
/// # Safety
/// Manager/listener are borrowed; a non-null Handler transfers one owner lease.
// API: M:android.app.AlarmManager#setExact(int,long,String,android.app.AlarmManager.OnAlarmListener,android.os.Handler)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_alarm_set_listener_exact(
    owner: *const c_void, alarm_type: i32, trigger: i64, tag: super::Text,
    listener: *const c_void, handler: *const c_void, receive: Complete, output: *mut c_void,
) {
    let listener = native_alarm_listener_sdk::OnAlarmListener::from_borrowed_handle(listener);
    let handler = (!handler.is_null()).then(|| Handler::from_owned_native_handle(handler));
    complete((*owner.cast::<super::super::NativeContextAlarmManager>())
        .set_listener(alarm_type, trigger, 0, 0, super::text(tag), &listener, handler.as_ref(), None)
        .map_err(alarm_framework_error), receive, output);
}

/// Cancels the same original listener through the shared ListenerWrapper map.
/// # Safety
/// The manager/listener and synchronous sink are borrowed for this call.
// API: M:android.app.AlarmManager#cancel(android.app.AlarmManager.OnAlarmListener)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_alarm_cancel_listener(
    owner: *const c_void, listener: *const c_void, receive: Complete, output: *mut c_void,
) {
    let listener = native_alarm_listener_sdk::OnAlarmListener::from_borrowed_handle(listener);
    complete((*owner.cast::<super::super::NativeContextAlarmManager>())
        .cancel_listener(&listener).map_err(alarm_framework_error), receive, output);
}

fn alarm_framework_error(error: binder::Status) -> Error {
    let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error };
    Error::Framework(error)
}
// API: M:android.telephony.TelephonyManager#createForSubscriptionId(int)
#[no_mangle]
/// Original derived manager, retaining the constructor-selected Context.
/// # Safety
/// Original owner and result sink remain live during this synchronous call.
pub unsafe extern "C" fn native_context_sdk_telephony_create_for_subscription_id(
    owner: *const c_void, id: i32, receive: ReferenceResult, output: *mut c_void) {
    reference_result(Ok(Some((*owner.cast::<super::super::NativeContextTelephonyManager>())
        .create_for_subscription_id(id))), receive, output);
}

/// Projects the subscription and slot identifiers from the complete active records received
/// by KeyguardUpdateMonitor. Null records retain their presence marker.
/// # Safety
/// Original manager, output Parcel and completion sink remain live.
// API: M:android.telephony.SubscriptionManager#getCompleteActiveSubscriptionInfoList()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_subscription_complete_active_slots(
    owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>())
        .complete_active_subscription_slots().map_err(Error::Framework)
        .and_then(|records| {
            let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
                .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
            parcel.write(&(records.len() as i32)).map_err(|error| Error::Framework(error.into()))?;
            for record in records {
                parcel.write(&record.is_some()).map_err(|error| Error::Framework(error.into()))?;
                if let Some((subscription, slot)) = record {
                    parcel.write(&subscription).and_then(|()| parcel.write(&slot))
                        .map_err(|error| Error::Framework(error.into()))?;
                }
            }
            Ok(())
        });
    complete(result, receive, output);
}

// API: M:android.telephony.SubscriptionManager#getActiveSubscriptionInfoList()
#[no_mangle]
/// Projects only the reached subscription ID and carrier ID immutable values.
/// # Safety
/// Original manager, output Parcel and completion sink remain live.
pub unsafe extern "C" fn native_context_sdk_subscription_active_info(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>())
        .active_subscription_info_list().map_err(Error::Framework)
        .and_then(|value| {
            let value = value.map(|items| items.into_iter()
                .map(|item| (item.subscription_id, item.carrier_id)).collect::<Vec<_>>());
            let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
                .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
            parcel.write(&value.is_some()).map_err(|error| Error::Framework(error.into()))?;
            if let Some(items) = value {
                parcel.write(&(items.len() as i32)).map_err(|error| Error::Framework(error.into()))?;
                for (id, carrier) in items {
                    parcel.write(&id).and_then(|()| parcel.write(&carrier))
                        .map_err(|error| Error::Framework(error.into()))?;
                }
            }
            Ok(())
        });
    complete(result, receive, output);
}

unsafe fn write_subscription_infos(parcel: *mut c_void,
    values: &[Option<crate::native_subscription_manager_client::ActiveSubscriptionInfo>]) -> Result<(), Error> {
    let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
        .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
    parcel.write(&(values.len() as i32)).map_err(|error| Error::Framework(error.into()))?;
    for value in values {
        parcel.write(&value.is_some()).map_err(|error| Error::Framework(error.into()))?;
        if let Some(value) = value {
            parcel.write(&value.subscription_id).and_then(|()| parcel.write(&value.icc_id))
                .map_err(|error| Error::Framework(error.into()))?;
        }
    }
    Ok(())
}
/// Original getAllSubscriptionInfoList, through its real owner and selected Context.
/// # Safety
/// owner, output Parcel and completion are live for this synchronous call.
// API: M:android.telephony.SubscriptionManager#getAllSubscriptionInfoList()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_subscription_all_infos(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>()).all_subscription_info_list()
        .map_err(Error::Framework).and_then(|values| write_subscription_infos(parcel, &values));
    complete(result, receive, output);
}
/// Original getActiveSubscriptionInfo, including invalid ID and null/Remote branches.
/// # Safety
/// owner, output Parcel and completion are live for this synchronous call.
// API: M:android.telephony.SubscriptionManager#getActiveSubscriptionInfo(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_subscription_one_info(owner: *const c_void, id: i32,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>()).active_subscription_info(id)
        .map_err(Error::Framework).and_then(|value| write_subscription_infos(parcel, &[value]));
    complete(result, receive, output);
}

// API: M:android.telephony.SubscriptionManager#addOnSubscriptionsChangedListener(java.util.concurrent.Executor,android.telephony.SubscriptionManager.OnSubscriptionsChangedListener)
#[no_mangle]
/// Original listener operation; accepted registrations are never undone by temporary lease Drop.
/// # Safety
/// Listener is borrowed or null only for remove; any Handler transfers one lease.
pub unsafe extern "C" fn native_context_sdk_subscription_add_direct(owner: *const c_void,
    listener: *const native_subscription_listener_sdk::SubscriptionListenerReference,
    receive: Complete, output: *mut c_void) {
    let listener = listener.as_ref().map(native_subscription_listener_sdk::OnSubscriptionsChangedListener::from_reference);

    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>())
        .add_on_subscriptions_changed_listener_direct(listener.as_ref().expect("original non-null listener"));
    complete(result.map_err(Error::Framework), receive, output);
}

// API: M:android.telephony.SubscriptionManager#addOnSubscriptionsChangedListener(java.util.concurrent.Executor,android.telephony.SubscriptionManager.OnSubscriptionsChangedListener)
#[no_mangle]
/// Original listener operation; accepted registrations are never undone by temporary lease Drop.
/// # Safety
/// Listener is borrowed or null only for remove; any Handler transfers one lease.
pub unsafe extern "C" fn native_context_sdk_subscription_add_post(owner: *const c_void,
    handler: *const c_void, listener: *const native_subscription_listener_sdk::SubscriptionListenerReference,
    receive: Complete, output: *mut c_void) {
    let listener = listener.as_ref().map(native_subscription_listener_sdk::OnSubscriptionsChangedListener::from_reference);
    let handler = Handler::from_owned_native_handle(handler);
    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>())
        .add_on_subscriptions_changed_listener_with_handler_post(&handler, listener.as_ref().expect("original non-null listener"));
    complete(result.map_err(Error::Framework), receive, output);
}

// API: M:android.telephony.SubscriptionManager#removeOnSubscriptionsChangedListener(android.telephony.SubscriptionManager.OnSubscriptionsChangedListener)
#[no_mangle]
/// Original listener operation; accepted registrations are never undone by temporary lease Drop.
/// # Safety
/// Listener is borrowed or null only for remove; any Handler transfers one lease.
pub unsafe extern "C" fn native_context_sdk_subscription_remove(owner: *const c_void,
    listener: *const native_subscription_listener_sdk::SubscriptionListenerReference,
    receive: Complete, output: *mut c_void) {
    let listener = listener.as_ref().map(native_subscription_listener_sdk::OnSubscriptionsChangedListener::from_reference);

    let result = (*owner.cast::<super::super::NativeContextSubscriptionManager>())
        .remove_on_subscriptions_changed_listener(listener.as_ref());
    complete(result.map_err(Error::Framework), receive, output);
}

// API: M:android.net.PacProxyManager#addPacProxyInstalledListener(java.util.concurrent.Executor,android.net.PacProxyManager.PacProxyInstalledListener)
#[no_mangle]
/// Adds the same listener; manager map insertion/duplicate/remote failures remain original.
/// # Safety
/// Original PAC owner and listener are borrowed live.
pub unsafe extern "C" fn native_context_sdk_pac_add_listener(owner: *const c_void,
    listener: *const c_void, receive: Complete, output: *mut c_void) {
    let listener = native_pac_proxy_manager_client::PacProxyInstalledListener::from_borrowed_handle(listener);
    complete((*owner.cast::<super::super::NativeContextPacProxyManager>())
        .add_pac_proxy_installed_listener(&listener).map_err(Error::Original), receive, output);
}
