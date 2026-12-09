// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Application Context receiver registration over its actual ActivityThread/LoadedApk.
//! The image sees only a retained C lease; AMS remains the sole registration authority.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ActivityThreadDispatcher, BroadcastDelivery, BroadcastPendingResult,
    ContextReceiverError, NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, ReceiverCallbackError,
    ReceiverRegistrationSpec, RegisteredReceiverDispatch};
use crate::native_context_impl::ContextReceiverRegistrar;
use native_application_abi::{ReceiverCallback,
    RegisteredReceiver, Reference};
use crate::native_intent::IntentFilter;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};

struct ImageActionReceiver(ReceiverCallback);
impl NativeBroadcastReceiver for ImageActionReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let action = delivery.intent.action.as_ref().map(|text|
            text.to_utf16_vec());
        let (ptr, len, present) = action.as_ref().map_or((std::ptr::null(), 0, false),
            |units| (units.as_ptr(), units.len(), true));
        let failure = unsafe { (self.0.on_receive)(self.0.object.as_ptr(), ptr, len, present) };
        if failure.is_null() { Ok(()) } else {
            Err(ReceiverCallbackError::Original(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(failure)
            }))
        }
    }
}

unsafe extern "C" fn retain_receiver(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ImageActionReceiverLease>());
}
unsafe extern "C" fn release_receiver(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ImageActionReceiverLease>()));
}
unsafe extern "C" fn unregister_receiver(data: *const c_void) -> *mut c_void {
    match (*data.cast::<ImageActionReceiverLease>()).unregister() {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

struct ImageActionReceiverLease {
    context: NativeApplicationContext,
    dispatcher: Weak<ActivityThreadDispatcher>,
    receiver: NativeBroadcastReceiverObject,
    class: String,
    // LoadedApk stores the dispatcher before AMS.registerReceiver. A failed remote call must
    // leave this exact receiver identity available to a later unregisterReceiver attempt.
    registered: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
}
impl ImageActionReceiverLease {
    fn register(&self, action: &[u16]) -> Result<(), ContextReceiverError> {
        let action = String::from_utf16(action).map_err(|_| ContextReceiverError::Native(
            "unpaired UTF-16 receiver action".into()))?;
        let dispatcher = self.dispatcher.upgrade().ok_or_else(|| ContextReceiverError::Native(
            "Application ActivityThread receiver dispatcher is no longer live".into()))?;
        let handler = self.context.main_thread_handler().map_err(|error|
            ContextReceiverError::Native(error.to_string()))?;
        let registered = dispatcher.receiver_dispatcher(&self.context, &self.receiver, &handler,
            RegisteredReceiverDispatch::Handler(native_handler_runtime::HandlerExecutor::new(&handler)))?;
        let registered = Arc::new(registered);
        // Publish before Binder. No APP/LoadedApk receiver identity is lost on remote failure.
        *self.registered.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(registered.clone());
        let mut filter = IntentFilter::default();
        filter.add_action(action);
        let registration = ReceiverRegistrationSpec {
            filter,
            package_name: self.context.package_name(),
            feature_id: self.context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("{}@{}", self.class, self.receiver.identity_hash_code())),
            required_permission: None,
            user_id: self.context.registration_user_id(),
            flags: 0,
        };
        let _sticky = registered.register_filter(registration)?;
        Ok(())
    }
    fn unregister(&self) -> Result<(), ContextReceiverError> {
        let registered = self.registered.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(registered) = registered else {
            return Err(ContextReceiverError::Native(format!("Receiver not registered: {}@{}",
                self.class, self.receiver.identity_hash_code())));
        };
        registered.unregister_typed()
    }
}
unsafe extern "C" fn register_receiver(data: *const c_void,
    action: *const u16, action_len: usize) -> *mut c_void {
    let action = if action_len == 0 { &[] } else {
        std::slice::from_raw_parts(action, action_len)
    };
    match (*data.cast::<ImageActionReceiverLease>()).register(action) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

struct ReceiverRegistrar { dispatcher: Weak<ActivityThreadDispatcher> }
impl ReceiverRegistrar {
    fn dispatcher(&self) -> Result<Arc<ActivityThreadDispatcher>, native_handler_runtime::CallbackFailure> {
        self.dispatcher.upgrade().ok_or_else(|| ContextReceiverError::Native(
            "Application ActivityThread receiver dispatcher is no longer live".into())
            .into_callback_failure())
    }
}
impl ContextReceiverRegistrar for ReceiverRegistrar {
    fn query_sticky(&self, context: &NativeApplicationContext,
        input: native_context_sdk_abi::ReceiverRegistrationSpec)
        -> Result<Option<Reference>, native_handler_runtime::CallbackFailure> {
        let dispatcher = self.dispatcher()?;
        let caller = super::context::ActivityThreadContext::application_thread(&*dispatcher)?;
        let user_id = context.registration_user_id();
        let sticky = super::register_receiver_with_feature(
            &dispatcher.manager.require("registerReceiver"), caller, None, ReceiverRegistrationSpec {
                filter: context_filter(input.filter),
                package_name: context.package_name(),
                feature_id: context.attribution_tag().map(str::to_owned),
                receiver_id: None,
                required_permission: input.required_permission,
                user_id,
                flags: input.flags,
            },
        ).map_err(ContextReceiverError::into_callback_failure)?;
        let Some(sticky) = sticky else { return Ok(None); };
        let args = Arc::new(super::receiver_delivery::RegisteredReceiverArgs::received(BroadcastDelivery {
            intent: sticky.intent, owner_payload: sticky.owner_payload, received_state: None,
            result: super::BroadcastResult::default(), ordered: false, initial_sticky: true,
            assume_delivered: false, sending_user_id: user_id, sending_uid: None, sending_package: None,
        })?);
        Ok(Some(args.reference()))
    }
    unsafe fn start_service_as_user(&self, context: &NativeApplicationContext,
        intent: &Reference, user_id: i32)
        -> Result<Option<crate::native_intent::ComponentName>, native_handler_runtime::CallbackFailure> {
        super::context_service_integration::start_as_user(self.dispatcher()?.as_ref(), context, intent, user_id)
    }
    unsafe fn bind_service(&self, context: &NativeApplicationContext,
        intent: Option<&Reference>, connection: Option<&native_context_sdk::ServiceConnection>, flags: i32,
        user: Option<i32>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        super::context_service_integration::bind(&self.dispatcher()?, context, intent, connection, flags, user)
    }
    unsafe fn unbind_service(&self, context: &NativeApplicationContext,
        connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        super::context_service_integration::unbind(&self.dispatcher()?, context, connection)
    }
    fn accounts_changed_receiver(&self, manager: Weak<crate::native_account_client::AccountManager>)
        -> Arc<dyn crate::native_account_client::AccountsChangedReceiver> {
        Arc::new(AccountsReceiver {
            receiver: NativeBroadcastReceiverObject::new_with_class("android.accounts.AccountManager$19",
                Box::new(AccountsReceiverBody { manager })),
        })
    }
    fn remove_context_registrations(&self, context: &NativeApplicationContext,
        who: &[u16], what: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.dispatcher()?.remove_context_registrations(context, who, what)
    }
    unsafe fn schedule_context_cleanup(&self, context: &NativeApplicationContext,
        who: &[u16], what: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.dispatcher()?.schedule_context_cleanup(context, who, what)
    }
    fn on_system_ui_context_cleanup(&self, context: &NativeApplicationContext)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.dispatcher()?.on_system_ui_context_cleanup(context);
        Ok(())
    }
    fn dispatcher_owner(&self)
        -> Result<Arc<dyn std::any::Any + Send + Sync>, native_handler_runtime::CallbackFailure> {
        Ok(self.dispatcher()?)
    }
    unsafe fn create(&self, context: &NativeApplicationContext, class: &str,
        callback: ReceiverCallback) -> Result<RegisteredReceiver, native_handler_runtime::CallbackFailure> {
        let receiver = NativeBroadcastReceiverObject::new(Box::new(ImageActionReceiver(callback)));
        let created = ImageActionReceiverLease { context: context.clone(),
            dispatcher: self.dispatcher.clone(), receiver, class: class.to_owned(),
            registered: Mutex::new(None) };
        Ok(RegisteredReceiver {
            object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(created)).cast(), retain_receiver, release_receiver,
            )) },
            register: register_receiver, unregister: unregister_receiver,
        })
    }
    unsafe fn register(&self, context: &NativeApplicationContext, reference: &Reference,
        input: native_context_sdk_abi::ReceiverRegistrationSpec,
        scheduler: Option<&native_handler_runtime::Handler>, user_id: i32, return_sticky: bool)
        -> Result<Option<native_context_sdk_abi::Intent>, native_handler_runtime::CallbackFailure> {
        let dispatcher = self.dispatcher()?;
        let receiver = sdk_receiver(reference)?;
        let filter = context_filter(input.filter);
        let handler = match scheduler {
            Some(handler) => handler.clone(),
            None => context.main_thread_handler().map_err(|message|
                ContextReceiverError::Native(message.to_string()).into_callback_failure())?,
        };
        let registered = dispatcher.receiver_dispatcher(context, receiver, &handler,
            RegisteredReceiverDispatch::Handler(
                native_handler_runtime::HandlerExecutor::new(&handler)))
            .map_err(ContextReceiverError::into_callback_failure)?;
        // getReceiverDispatcher stores this exact Record before registerReceiverWithFeature.
        // Context, not the APP, fills mBasePackageName, attribution, receiver id and mUser.
        let class = receiver.sdk_class().expect("SDK constructor receiver metadata");
        let registration = ReceiverRegistrationSpec {
            filter, package_name: context.package_name(),
            feature_id: context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("{}@{}", class, receiver.identity_hash_code())),
            required_permission: input.required_permission,
            user_id, flags: input.flags,
        };
        let sticky = registered.register_filter(registration)
            .map_err(ContextReceiverError::into_callback_failure)?;
        if !return_sticky { return Ok(None); }
        sticky.map(|sticky| {
            if !sticky.owner_payload.is_empty() {
                return Err(ContextReceiverError::Native(
                    "sticky Intent owner Bundle SDK projection is unfinished".into())
                    .into_callback_failure());
            }
            Ok(sdk_intent(&sticky.intent))
        }).transpose()
    }
    unsafe fn unregister(&self, context: &NativeApplicationContext, reference: &Reference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let dispatcher = self.dispatcher()?;
        let receiver = sdk_receiver(reference)?;
        // Local removal and mForgotten=true commit before IPC. In-flight Args retain Record.
        let token = context.forget_receiver_dispatcher_or_error(&receiver.identity,
            || super::unregistered_receiver_failure(receiver))?;
        dispatcher.manager.require("unregisterReceiver").r#unregisterReceiver(&token)
            .map_err(|status| ContextReceiverError::from(status).into_callback_failure())
    }
}

fn context_filter(input: native_context_sdk_abi::IntentFilter) -> IntentFilter {
    let mut filter = IntentFilter::default();
    for action in input.actions { filter.add_action(action); }
    for scheme in input.schemes { filter.add_data_scheme(scheme); }
    for value in input.literal_scheme_specific_parts {
        filter.scheme_specific_parts.push(crate::native_intent::DataPattern { value, kind: crate::native_intent::PatternKind::Literal });
    }
    filter.priority = input.priority;
    filter
}

struct AccountsReceiver { receiver: NativeBroadcastReceiverObject }
struct AccountsReceiverBody { manager: Weak<crate::native_account_client::AccountManager> }
impl NativeBroadcastReceiver for AccountsReceiverBody {
    fn on_receive(&mut self, _delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let manager = self.manager.upgrade().ok_or_else(|| ReceiverCallbackError::Original(
            super::context::context_broadcasts::context_failure(
                "AccountManager receiver lost its actual enclosing object root".into())))?;
        manager.accounts_changed().map_err(ReceiverCallbackError::Original)
    }
}
impl crate::native_account_client::AccountsChangedReceiver for AccountsReceiver {
    fn register(&self, context: &Reference) -> Result<(), native_handler_runtime::CallbackFailure> {
        // Only ContextImpl's own native_reference is admitted at this same-platform seam.
        let context = unsafe { NativeApplicationContext::retain_api_reference(context)? };
        let receiver = platform_receiver(&context, &self.receiver, None)?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.accounts.action.VISIBLE_ACCOUNTS_CHANGED");
        filter.add_action("android.intent.action.DEVICE_STORAGE_OK");
        let input = ReceiverRegistrationSpec { filter, package_name: context.package_name(),
            feature_id: context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("android.accounts.AccountManager$19@{}", self.receiver.identity_hash_code())),
            required_permission: None, user_id: context.registration_user_id(), flags: 0 };
        receiver.register_filter(input).map(|_| ()).map_err(ContextReceiverError::into_callback_failure)
    }
    fn unregister(&self, context: &Reference) -> Result<(), native_handler_runtime::CallbackFailure> {
        let context = unsafe { NativeApplicationContext::retain_api_reference(context)? };
        platform_unregister(&context, &self.receiver)
    }
}
pub(super) fn registrar(dispatcher: &Arc<ActivityThreadDispatcher>)
    -> Arc<dyn ContextReceiverRegistrar> {
    Arc::new(ReceiverRegistrar { dispatcher: Arc::downgrade(dispatcher) })
}

/// ContextImpl's original mMainThread.getReceiverDispatcher for resident platform receivers.
/// The opaque lease was produced by this class; downcast checks its actual resident type and
/// never reads a foreign callback/APP layout or creates another ActivityThread instance.
pub(super) fn platform_receiver(context: &NativeApplicationContext,
    receiver: &NativeBroadcastReceiverObject, scheduler: Option<&native_handler_runtime::Handler>)
    -> Result<super::NativeRegisteredReceiver, native_handler_runtime::CallbackFailure> {
    let dispatcher = context.activity_thread_receiver_owner()?.downcast::<ActivityThreadDispatcher>()
        .map_err(|_| ContextReceiverError::Native(
            "Context mMainThread receiver allocation has the wrong resident type".into())
            .into_callback_failure())?;
    let handler = match scheduler {
        Some(handler) => handler.clone(),
        None => context.main_thread_handler()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?,
    };
    dispatcher.receiver_dispatcher(context, receiver, &handler,
        RegisteredReceiverDispatch::Handler(native_handler_runtime::HandlerExecutor::new(&handler)))
        .map_err(ContextReceiverError::into_callback_failure)
}
pub(super) fn platform_unregister(context: &NativeApplicationContext,
    receiver: &NativeBroadcastReceiverObject) -> Result<(), native_handler_runtime::CallbackFailure> {
    // Keep the real enclosing receiver and Context across local-forget and
    // the remote unregister; retire receiver before Context, without a wrapper allocation.
    let _owner=if receiver.resident_enclosing.is_some(){
        let receiver=receiver.for_registration()?;
        let context=context.outer_context_reference()?;
        Some((receiver, context))
    }else{None};
    let dispatcher = context.activity_thread_receiver_owner()?.downcast::<ActivityThreadDispatcher>()
        .map_err(|_| ContextReceiverError::Native(
            "Context mMainThread receiver allocation has the wrong resident type".into())
            .into_callback_failure())?;
    let token = context.forget_receiver_dispatcher_or_error(&receiver.identity,
        || super::unregistered_receiver_failure(receiver))?;
    dispatcher.manager.require("unregisterReceiver").r#unregisterReceiver(&token)
        .map_err(|status| ContextReceiverError::from(status).into_callback_failure())
}

fn sdk_intent(intent: &crate::native_intent::Intent) -> native_context_sdk_abi::Intent {
    native_context_sdk_abi::Intent {
        received_state: None,
        action: intent.action.clone(), flags: intent.flags,
        data: native_context_sdk_abi::IntentData {
            scheme_specific_part: intent.data.scheme_specific_part.clone() },
        extra_uid: intent.extra_uid, extra_user_handle: intent.extra_user_handle,
        extra_user: intent.extra_user, extra_subscription_index: intent.extra_subscription_index,
        extra_slot_index: intent.extra_slot_index,
        extra_changed_package_list: intent.extra_changed_package_list.clone(),
        extra_device_type: intent.extra_device_type, extra_is_active: intent.extra_is_active,
        extra_realtime_ns: intent.extra_realtime_ns,
        extra_input_method_id: intent.extra_input_method_id.clone(),
        extra_changed_component_name: intent.extra_changed_component_name.clone(),
        extra_changed_component_name_list: intent.extra_changed_component_name_list.clone(),
        extra_dont_kill_app: intent.extra_dont_kill_app,
        extra_reason: intent.extra_reason.clone(),
        extra_replacing: intent.extra_replacing,
        extra_from_foreground_app: intent.extra_from_foreground_app,
        extra_app_widget_ids: intent.extra_app_widget_ids.clone(),
        extra_app_widget_id: intent.extra_app_widget_id,
        extra_resource_type: intent.extra_resource_type,
        extra_account_name: intent.extra_account_name.clone(),
        extra_account_type: intent.extra_account_type.clone(),
        extra_dock_state: intent.extra_dock_state,
    }
}

// The Record's final mContext field holds the actual component/image outside this call.
pub(super) fn sdk_receiver_delivery(dispatch: &native_context_sdk_abi::ReceiverDispatch,
    delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult, actual_outer: &Reference,
    receiver: &NativeBroadcastReceiverObject)
    -> Result<(), ReceiverCallbackError> {
    use binder::{binder_impl::Parcel, unstable_api::AsNative};
    let value = sdk_intent(&delivery.intent);
    let mut parcel = Parcel::new();
    value.write_to(&mut parcel.borrowed()).map_err(|error|
        ReceiverCallbackError::Original(
            native_binder_failure_sdk::status_to_callback_failure(error.into())))?;
    // The original PendingResult is borrowed, not a fabricated result or Drop-finish action.
    // API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
    unsafe extern "C" fn retain_pending(owner: *const c_void) {
        Arc::increment_strong_count(owner.cast::<SdkPendingDelivery>());
    }
    // API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
    unsafe extern "C" fn release_pending(owner: *const c_void) {
        drop(Arc::from_raw(owner.cast::<SdkPendingDelivery>()));
    }
    let sending_user_id = pending.sending_user_id();
    let pending = unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(SdkPendingDelivery {
        inner: pending.inner.clone(), class: pending.callback_class_name.clone() })).cast(),
        retain_pending, release_pending ) };
    // The same retained Record receiver is the callback's original `this`.
    // Its new reference envelope owns the original identity/body/source. A
    // client clone remains valid after unregister removes this dispatcher.
    let receiver = receiver_reference(receiver);
    let failure = unsafe { (dispatch.on_receive)(dispatch.object.as_ptr(),
        parcel.as_native_mut().cast(), &pending, sending_user_id, actual_outer,
        delivery.received_state.as_ref().map_or(std::ptr::null(), |state| state), &receiver) };
    if failure.is_null() { Ok(()) } else {
        Err(ReceiverCallbackError::Original(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure)
        }))
    }
}

// Same PendingResult and receiver's per-delivery detachment flag; no raw stack borrow or
// second delivery/ordered-result state is kept in the APP-facing projection.
struct SdkPendingDelivery {
    inner: Arc<super::BroadcastPendingResultInner>,
    class: Option<Arc<str>>,
}
/// # Safety
/// pending is this delivery's resident SDK projection; output receives one same-result root.
// API: M:android.content.BroadcastReceiver#goAsync()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_receiver_go_async(pending: *const c_void,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    present.write(false);
    let pending = &*pending.cast::<SdkPendingDelivery>();
    let mut original = BroadcastPendingResult { inner: pending.inner.clone(),
        callback_class_name: pending.class.clone() };
    match original.go_async() {
        Ok(Some(result)) => {
            // API: M:android.content.BroadcastReceiver#goAsync()
            unsafe extern "C" fn retain(owner: *const c_void) {
                Arc::increment_strong_count(owner.cast::<super::BroadcastPendingResultInner>());
            }
            // API: M:android.content.BroadcastReceiver#goAsync()
            unsafe extern "C" fn release(owner: *const c_void) {
                drop(Arc::from_raw(owner.cast::<super::BroadcastPendingResultInner>()));
            }
            output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(result.inner).cast(), retain, release) });
            present.write(true);
            std::ptr::null_mut()
        },
        Ok(None) => std::ptr::null_mut(),
        Err(message) => native_handler_runtime::CallbackFailure::new(
            ReceiverCallbackError::Diagnostic(message)).into_owned_handle(),
    }
}
/// # Safety
/// result is the same original goAsync result, kept live through this explicit finish.
// API: M:android.content.BroadcastReceiver.PendingResult#finish()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_receiver_async_finish(result: *const c_void) -> *mut c_void {
    Arc::increment_strong_count(result.cast::<super::BroadcastPendingResultInner>());
    let inner = Arc::from_raw(result.cast::<super::BroadcastPendingResultInner>());
    inner.finish().err().map_or(std::ptr::null_mut(), |error| error.into_callback_failure().into_owned_handle())
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn retain_sdk_receiver(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<NativeBroadcastReceiverObject>());
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn release_sdk_receiver(owner: *const c_void) {
    drop(Arc::from_raw(owner.cast::<NativeBroadcastReceiverObject>()));
}
// Pure same-Framework projection for Instrumentation's original object argument.
// All envelopes retain the same ReceiverIdentity/body; no new receiver is constructed.
pub(super) fn receiver_reference(receiver: &NativeBroadcastReceiverObject) -> Reference {
    unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(receiver.clone())).cast(),
        retain_sdk_receiver, release_sdk_receiver, SDK_RECEIVER_REFERENCE_CLASS.identity()) }
}
/// Original BroadcastReceiver constructor binds one client subclass to one Framework identity.
///
/// # Safety
/// The subclass C dispatch is borrowed, cloned and retained for the original receiver lifetime.
// API: C:android.content.BroadcastReceiver#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_receiver_new(
    dispatch: *const native_context_sdk_abi::ReceiverDispatch,
    class_name: *const u8, class_name_length: usize, source: *const Reference) -> Reference {
    // The SDK str is valid UTF-8 and borrowed only until this constructor returns.
    let name = std::str::from_utf8(if class_name_length == 0 { &[] } else {
        std::slice::from_raw_parts(class_name, class_name_length)
    }).expect("receiver constructor class metadata");
    // Take the resident root before retaining the foreign subclass callback.
    let source = source.as_ref().map(|source|
        native_application_abi::SharedReference::from_owned(source.clone()));
    let receiver = NativeBroadcastReceiverObject {
        identity: Default::default(),
        outward_root: None,
        native_class_name: None,
        resident_enclosing: None, resident_outward: None,
        receiver: super::RegisteredReceiverBody::Sdk {
            dispatch: (*dispatch).clone(), class_name: Arc::from(name),
            _source: source,
        },
    };
    receiver_reference(&receiver)
}
unsafe fn sdk_receiver(reference: &Reference)
    -> Result<&NativeBroadcastReceiverObject, native_handler_runtime::CallbackFailure> {
    // Explain only the real resident constructor object, never an APP Rust receiver layout.
    if !reference.has_class(SDK_RECEIVER_REFERENCE_CLASS.identity()) {
        return Err(ContextReceiverError::Native(
            "foreign BroadcastReceiver SDK reference".into()).into_callback_failure());
    }
    Ok(&*reference.as_ptr().cast::<NativeBroadcastReceiverObject>())
}

static SDK_RECEIVER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
