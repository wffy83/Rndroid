// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The same declared ServiceConnection object passed to Context.bindService.
//! These are finite callback/lifetime declarations, not another Android object.
use binder::{unstable_api::new_spibinder, SpIBinder};
use native_application_abi::{LocalFieldValue, Reference, SharedReference};
use native_component_name_sdk::ComponentName;
use native_handler_runtime::{CallbackFailure, Looper, LooperError};
use native_view_client::MainValueFactory;
use std::{ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}, rc::Rc};

/// The original ServiceConnection callbacks with their actual component and Binder values.
pub enum ServiceConnectionEvent {
    /// A service connection and its original endpoint.
    Connected(ComponentName, Option<SpIBinder>),
    /// The existing service disconnected.
    Disconnected(ComponentName),
    /// The binding can no longer reconnect automatically.
    BindingDied(ComponentName),
    /// The service returned an empty binding.
    NullBinding(ComponentName),
}

/// Implementation of one original ServiceConnection object.
pub trait ServiceConnectionCallbacks: 'static {
    /// Original declaring class used by the inherited Object.toString.
    const CLASS_NAME: &'static str;
    /// Dispatches the original callback on its owner.
    fn on_connection_event(&self, event: ServiceConnectionEvent) -> Result<(), CallbackFailure>;
}

type Notify = unsafe extern "C" fn(*const Reference, u32, *const Reference, *mut c_void) -> *mut c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;
type ToString = unsafe extern "C" fn(*const Reference, *mut c_void, TextReceiver) -> *mut c_void;

/// Original ServiceConnection's concrete callbacks and constructor-issued MAIN
/// field capability. The caller never stores this strong capability back into
/// the object itself. LoadedApk retains it only at the original registration.
#[repr(C)]
#[derive(Clone)]
pub struct ServiceConnection {
    /// Constructor-issued original connection object and its live MAIN field capability.
    value: LocalFieldValue,
    /// kind 0 connected, 1 disconnected, 2 binding died, 3 null binding.
    /// Component and nonnull Binder are synchronous original-object loans.
    notify: Notify,
    /// Original virtual connection toString, delivering its UTF-16 text synchronously.
    to_string: ToString,
}

impl ServiceConnection {
    /// Declares the original connection on the owner used by Context's ServiceDispatcher.
    pub fn new<T: ServiceConnectionCallbacks>(factory: MainValueFactory, value: Rc<T>)
        -> Result<Self, CallbackFailure> {
        let value = factory.create_typed(value)?.into_field_value();
        Ok(Self { value, notify: notify::<T>, to_string: diagnostic_text::<T> })
    }

    /// Retains this connection's original complete source for an accepted callback.
    pub fn rooted_source(&self) -> Result<SharedReference, CallbackFailure> {
        if !Looper::is_current_main_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        // The existing owning carrier already retires the payload on MAIN.
        Ok(self.value.owner().clone())
    }

    /// Same-cohort admission metadata for the resident LoadedApk owner.
    #[doc(hidden)]
    pub fn resident_parts(&self) -> (&LocalFieldValue, Notify, ToString) {
        (&self.value, self.notify, self.to_string)
    }
}

// API: M:android.content.ServiceConnection#onServiceConnected(android.content.ComponentName,android.os.IBinder), M:android.content.ServiceConnection#onServiceDisconnected(android.content.ComponentName), M:android.content.ServiceConnection#onBindingDied(android.content.ComponentName), M:android.content.ServiceConnection#onNullBinding(android.content.ComponentName)
unsafe extern "C" fn notify<T: ServiceConnectionCallbacks>(reference: *const Reference,
    kind: u32, component: *const Reference, endpoint: *mut c_void) -> *mut c_void {
    callback(|| {
        let reference = unsafe { reference.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = unsafe { reference.as_ptr().cast::<T>().as_ref() }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = unsafe { component.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = unsafe { ComponentName::from_borrowed_reference(component) };
        let event = match kind {
            0 => {
                let service = if endpoint.is_null() { None } else {
                    extern "C" { fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder); }
                    unsafe { AIBinder_incStrong(endpoint.cast()); new_spibinder(endpoint.cast()) }
                };
                ServiceConnectionEvent::Connected(component, service)
            }
            1 => ServiceConnectionEvent::Disconnected(component),
            2 => ServiceConnectionEvent::BindingDied(component),
            3 => ServiceConnectionEvent::NullBinding(component),
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        target.on_connection_event(event)
    })
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn diagnostic_text<T: ServiceConnectionCallbacks>(reference: *const Reference,
    output: *mut c_void, receive: TextReceiver) -> *mut c_void {
    callback(|| {
        let reference = unsafe { reference.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let identity = reference.as_ptr() as usize as u32 as i32;
        let units = native_object_sdk::default_to_string(T::CLASS_NAME, identity)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        complete(unsafe { receive(output, units.as_ptr(), units.len()) })
    })
}

fn callback(call: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other("ServiceConnection callback panicked")))
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Context calls on either the existing Context SDK or the same
/// constructor-issued Activity/themed Context, never an Application substitute.
pub trait ContextServiceCalls {
    /// Binds the original connection through this Context and its LoadedApk.
    fn bind_original_service(&self, intent: Option<&native_intent_sdk::Intent>,
        connection: Option<&ServiceConnection>, flags: i32) -> Result<bool, CallbackFailure>;
    /// Unbinds the original connection through the same Context.
    fn unbind_original_service(&self, connection: Option<&ServiceConnection>)
        -> Result<(), CallbackFailure>;
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl super::Context {
    /// Original explicit-user bind through this Context's LoadedApk and AMS.
    pub fn bind_original_service_as_user(&self, intent: Option<&native_intent_sdk::Intent>,
        connection: Option<&ServiceConnection>, flags: i32, user: i32)
        -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_bind_service_as_user(context: *const c_void,
                intent: *const Reference, connection: *const ServiceConnection, flags: i32,
                user: i32, output: *mut bool) -> *mut c_void;
        }
        let mut output = false;
        complete(unsafe { native_context_sdk_bind_service_as_user(self.base.object.as_ptr(),
            intent.map_or(std::ptr::null(), |value| value.as_reference()),
            connection.map_or(std::ptr::null(), |value| value), flags, user, &mut output) })?;
        Ok(output)
    }

    /// Start a service with the supplied UserHandle identifier, using this Context.
    pub fn start_service_as_user(&self, intent: &native_intent_sdk::Intent, user_id: i32)
        -> Result<Option<native_component_name_sdk::ComponentName>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_start_service_as_user(context: *const c_void, intent: *const Reference,
                user_id: i32, output: *mut Reference, present: *mut bool) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            complete(native_context_sdk_start_service_as_user(self.base.object.as_ptr(),
                intent.as_reference(), user_id, output.as_mut_ptr(), &mut present))?;
            Ok(present.then(|| native_component_name_sdk::ComponentName::from_owned_reference(
                output.assume_init())))
        }
    }
}
impl ContextServiceCalls for super::Context {
    fn bind_original_service(&self, intent: Option<&native_intent_sdk::Intent>,
        connection: Option<&ServiceConnection>, flags: i32) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_context_sdk_bind_service(context: *const c_void, intent: *const Reference,
            connection: *const ServiceConnection, flags: i32, output: *mut bool) -> *mut c_void; }
        let mut output = false;
        complete(unsafe { native_context_sdk_bind_service(self.base.object.as_ptr(),
            intent.map_or(std::ptr::null(), |value| value.as_reference()),
            connection.map_or(std::ptr::null(), |value| value), flags, &mut output) })?;
        Ok(output)
    }
    fn unbind_original_service(&self, connection: Option<&ServiceConnection>)
        -> Result<(), CallbackFailure> {
        extern "C" { fn native_context_sdk_unbind_service(context: *const c_void,
            connection: *const ServiceConnection) -> *mut c_void; }
        complete(unsafe { native_context_sdk_unbind_service(self.base.object.as_ptr(),
            connection.map_or(std::ptr::null(), |value| value)) })
    }
}
impl ContextServiceCalls for native_view_client::ConstructorContext {
    fn bind_original_service(&self, intent: Option<&native_intent_sdk::Intent>,
        connection: Option<&ServiceConnection>, flags: i32) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_view_context_sdk_bind_service(context: *const native_view_client::ConstructorContext,
            intent: *const Reference, connection: *const ServiceConnection, flags: i32,
            output: *mut bool) -> *mut c_void; }
        let mut output = false;
        complete(unsafe { native_view_context_sdk_bind_service(self,
            intent.map_or(std::ptr::null(), |value| value.as_reference()),
            connection.map_or(std::ptr::null(), |value| value), flags, &mut output) })?;
        Ok(output)
    }
    fn unbind_original_service(&self, connection: Option<&ServiceConnection>)
        -> Result<(), CallbackFailure> {
        extern "C" { fn native_view_context_sdk_unbind_service(context: *const native_view_client::ConstructorContext,
            connection: *const ServiceConnection) -> *mut c_void; }
        complete(unsafe { native_view_context_sdk_unbind_service(self,
            connection.map_or(std::ptr::null(), |value| value)) })
    }
}
