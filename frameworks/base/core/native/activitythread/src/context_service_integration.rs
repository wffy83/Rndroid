// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original declared ServiceConnection facets at LoadedApk's real binding.
//! The native facet is not the Android object and is never used as its key.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ActivityThreadDispatcher, BindServiceRequest, ContextBindError, NativeApplicationContext,
    NativeServiceConnection, NativeServiceConnectionCallbacks, ServiceConnectionDispatch,
    StartServiceRequest};
use native_application_abi::{LocalFieldValue, Reference};
use crate::native_context_impl::context_broadcasts::context_failure;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

struct DeclaredConnection {
    value: LocalFieldValue,
    // The owning carrier keeps the original Rc allocation and retires it on MAIN.
    identity: usize,
    notify: unsafe extern "C" fn(*const Reference, u32, *const Reference, *mut c_void) -> *mut c_void,
    to_string: unsafe extern "C" fn(*const Reference, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void,
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
impl DeclaredConnection {
    unsafe fn new(input: &native_context_sdk::ServiceConnection) -> Result<Arc<Self>, CallbackFailure> {
        let (value, notify, to_string) = input.resident_parts();
        crate::native_view::local_field_value::require_owned(value)?;
        let mut object = std::ptr::null();
        checked((value.borrow_operation())(value.owner().as_ptr(), &mut object))?;
        let object: &Reference = object.as_ref().ok_or_else(|| boundary("declared ServiceConnection lost its original object"))?;
        if object.as_ptr().is_null() { return Err(boundary("declared ServiceConnection has null original identity")); }
        Ok(Arc::new(Self { value: value.clone(),
            identity: object.as_ptr().addr(),
            notify, to_string }))
    }
    fn original(&self) -> Result<&Reference, CallbackFailure> {
        let mut object = std::ptr::null();
        checked(unsafe { (self.value.borrow_operation())(self.value.owner().as_ptr(), &mut object) })?;
        unsafe { object.as_ref() }.ok_or_else(|| boundary("declared ServiceConnection original loan is absent"))
    }
    fn call(&self, kind: u32, component: &Arc<crate::native_intent::ComponentName>, endpoint: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        use binder::unstable_api::AsNative;
        // Incoming Binder component is the actual newly unmarshalled value.
        // One canonical ComponentName is passed to this callback; no APP DTO.
        let component = crate::native_intent::component_reference::ComponentReference::from_component(component.clone());
        let result = unsafe { checked((self.notify)(self.original()?, kind, component.as_reference(),
            endpoint.map_or(std::ptr::null_mut(), |value| value.as_native().cast_mut().cast()))) };
        result
    }
}
impl NativeServiceConnectionCallbacks for DeclaredConnection {
    fn original_identity(&self) -> Option<usize> { Some(self.identity) }
    fn to_string_units(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(out: *mut c_void, units: *const u16, length: usize) -> *mut c_void {
            let out = &mut *out.cast::<Vec<u16>>();
            if out.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
            if length != 0 { out.extend_from_slice(std::slice::from_raw_parts(units, length)); }
            std::ptr::null_mut()
        }
        let mut output = Vec::new();
        checked(unsafe { (self.to_string)(self.original()?, (&mut output as *mut Vec<u16>).cast(), receive) })?;
        Ok(output)
    }
    fn retain_owner_for_dispatch(&self) -> Result<Option<Arc<dyn std::any::Any + Send + Sync>>, CallbackFailure> {
        Ok(Some(Arc::new(self.value.owner().clone())))
    }
    fn on_service_connected(&self, component: &crate::native_intent::ComponentName, endpoint: &binder::SpIBinder) -> Result<(), String> {
        self.call(0, &Arc::new(component.clone()), Some(endpoint)).map_err(|failure| failure.to_string())
    }
    fn on_service_disconnected(&self, component: &crate::native_intent::ComponentName) -> Result<(), String> {
        self.call(1, &Arc::new(component.clone()), None).map_err(|failure| failure.to_string())
    }
    fn on_binding_died(&self, component: &crate::native_intent::ComponentName) -> Result<(), String> {
        self.call(2, &Arc::new(component.clone()), None).map_err(|failure| failure.to_string())
    }
    fn on_null_binding(&self, component: &crate::native_intent::ComponentName) -> Result<(), String> {
        self.call(3, &Arc::new(component.clone()), None).map_err(|failure| failure.to_string())
    }
    fn on_service_connected_original(&self, component: &Arc<crate::native_intent::ComponentName>, endpoint: &binder::SpIBinder) -> Result<(), CallbackFailure> { self.call(0, component, Some(endpoint)) }
    fn on_service_disconnected_original(&self, component: &Arc<crate::native_intent::ComponentName>) -> Result<(), CallbackFailure> { self.call(1, component, None) }
    fn on_binding_died_original(&self, component: &Arc<crate::native_intent::ComponentName>) -> Result<(), CallbackFailure> { self.call(2, component, None) }
    fn on_null_binding_original(&self, component: &Arc<crate::native_intent::ComponentName>) -> Result<(), CallbackFailure> { self.call(3, component, None) }
}

/// Plain bindService's actual H/getUser arguments are evaluated before its
/// common body. LoadedApk stores the same connection before validating Intent.
pub(super) unsafe fn bind(owner: &Arc<ActivityThreadDispatcher>, context: &NativeApplicationContext,
    intent: Option<&Reference>, connection: Option<&native_context_sdk::ServiceConnection>, flags: i32,
    user: Option<i32>)
    -> Result<bool, CallbackFailure> {
    // The original warning is diagnostic, not a bind-admission policy. Reuse
    // ContextImpl's existing Native callers/logging path and then continue.
    if user.is_none() { context.warn_if_calling_from_system_process()?; }
    let handler = context.main_thread_handler().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let user_id = user.unwrap_or_else(|| context.registration_user_id());
    let connection = connection.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
        &"connection is null".to_utf16_vec())))?;
    let callbacks = DeclaredConnection::new(connection)?;
    let connection = NativeServiceConnection::new(callbacks);
    let flags = u64::from(flags as u32);
    let dispatcher = owner.service_dispatcher_in_context(context,
        super::context::ServiceDispatcherTarget::Handler(handler.clone()),
        ServiceConnectionDispatch::Handler(handler), &connection, flags)
        .map_err(ContextBindError::into_callback_failure)?;
    // validateServiceIntent first dereferences service only AFTER the same
    // connection has been admitted to LoadedApk.mServices. A null service does
    // not erase that accepted registration, including both-null error order.
    let intent = intent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let value = canonical_intent(intent)?;
    owner.bind_service_with_dispatcher(context, dispatcher,
        BindServiceRequest { intent: value, user_id, flags, instance_name: None }, || {
            // The selected canonical constructor has no Extras/selector/Uri or
            // unsafe launch flags. setAllowFds and recursive prepare are thus
            // original no-ops, NOT omitted nonempty operations. Still evaluate
            // this ContextImpl's package getter and resolver in their positions.
            let _ = context.package_name();
            let _ = context.content_resolver().map_err(ContextBindError::Local)?;
            Ok(())
        }).map_err(|error| bind_failure(error, intent))
}
pub(super) unsafe fn unbind(owner: &Arc<ActivityThreadDispatcher>, context: &NativeApplicationContext,
    connection: Option<&native_context_sdk::ServiceConnection>) -> Result<(), CallbackFailure> {
    let connection = connection.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
        &"connection is null".to_utf16_vec())))?;
    let connection = NativeServiceConnection::new(DeclaredConnection::new(connection)?);
    let endpoint = context.forget_service_dispatcher_sdk(&connection)?;
    owner.manager.require("unbindService").r#unbindService(&endpoint)
        .map(|_| ()).map_err(binder_failure)
}

pub(super) unsafe fn start_as_user(owner: &ActivityThreadDispatcher, context: &NativeApplicationContext,
    intent: &Reference, user_id: i32) -> Result<Option<crate::native_intent::ComponentName>, CallbackFailure> {
    let value = canonical_intent(intent)?;
    if value.component.is_none() && value.package_name.is_none() {
        let (target_sdk, _) = context.application_info().map_err(context_failure)?;
        if target_sdk >= 21 {
            let mut message = "Service Intent must be explicit: ".to_utf16_vec();
            message.extend(crate::native_intent_sdk_owner::component_constructor_text(intent)?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        log::warn!("Implicit intents with startService are not safe: {:?}\n{}", value,
            std::backtrace::Backtrace::force_capture());
    }
    // The selected Intent has no Uri, Bundle, selector or ClipData to prepare.
    // With a null data Uri resolveTypeIfNeeded returns the existing MIME type.
    let _ = context.package_name();
    let _ = context.content_resolver().map_err(context_failure)?;
    let component = owner.start_service(StartServiceRequest {
        intent: value,
        owner_payload: Vec::new(),
        calling_package: context.op_package_name().map_err(binder_failure)?,
        calling_feature_id: context.attribution_tag().map(str::to_owned),
        user_id,
        require_foreground: false,
    }).map_err(binder_failure)?;
    let Some(component) = component else { return Ok(None); };
    let (prefix, separator) = match component.package_name() {
        "!" => ("Not allowed to start service ", " without permission "),
        "!!" => ("Unable to start service ", ": "),
        "?" => ("Not allowed to start service ", ": "),
        _ => return Ok(Some(component)),
    };
    let mut message = prefix.to_utf16_vec();
    message.extend(crate::native_intent_sdk_owner::component_constructor_text(intent)?);
    message.extend(separator.encode_utf16());
    message.extend(component.class_name().encode_utf16());
    let failure = if component.package_name() == "?" {
        native_throwable_sdk::runtime_exception_declared_message(
            "android.app.BackgroundServiceStartNotAllowedException", Some(&message))
    } else {
        native_throwable_sdk::security_message(Some(&message))
    };
    Err(failure)
}

fn binder_failure(status: binder::Status) -> CallbackFailure {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_failure_sdk::status_to_callback_failure(status)
}
unsafe fn bind_failure(error: ContextBindError, intent: &Reference) -> CallbackFailure {
    match error {
        ContextBindError::Binder(status) => binder_failure(status),
        ContextBindError::IllegalArgument(message) => {
            if message == "Service Intent must be explicit" {
                match crate::native_intent_sdk_owner::component_constructor_text(intent) {
                    Ok(intent) => { let mut message: Vec<u16> = "Service Intent must be explicit: ".to_utf16_vec();
                        message.extend(intent); native_throwable_sdk::illegal_argument_message(Some(&message)) },
                    Err(failure) => failure,
                }
            } else { native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())) }
        },
        ContextBindError::Security(_) => {
            let original = crate::native_intent_sdk_owner::component_constructor_text(intent);
            match original {
                Ok(intent) => { let mut message: Vec<u16> = "Not allowed to bind to service ".to_utf16_vec();
                    message.extend(intent); native_throwable_sdk::security_message(Some(&message)) },
                Err(failure) => failure,
            }
        },
        ContextBindError::Local(message) => CallbackFailure::new(ContextBindError::Local(message)),
    }
}

// The normal TIS caller passes the SAME canonical Intent(Context,Class), not a
// scalar APP Intent. Only its already-selected no-Uri/no-extras leave-process
// branch is paired; other branches retain a Native boundary, never lose data.
unsafe fn canonical_intent(reference: &Reference) -> Result<crate::native_intent::Intent, CallbackFailure> {
    let original = crate::native_intent_sdk_owner::original(reference)?;
    let value = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if value.extras.is_some() || value.selector.is_some() || value.original_intent.is_some()
        || value.source_bounds.is_some() || value.value.data_uri.is_some() || value.local_flags != 0
        || !value.value.categories.is_empty() || value.content_user_hint != -2 {
        return Err(boundary("Context service Intent prepare/URI/extras branch is unpaired"));
    }
    fn text(value: Option<&[u16]>) -> Result<Option<String>, CallbackFailure> {
        value.map(|value| String::from_utf16(value).map_err(|_| boundary(
            "Context service AIDL String wire cannot encode these original UTF16 units"))).transpose()
    }
    let component = value.value.component.as_ref().map(|component| {
        Ok::<_, CallbackFailure>(crate::native_intent::ComponentName::new(
            text(Some(&component.package_utf16()?))?.unwrap(), text(Some(&component.class_utf16()?))?.unwrap()))
    }).transpose()?;
    crate::native_intent_sdk_owner::canonical_match_value(&value, component)
}
