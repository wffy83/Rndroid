// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Broadcast SDK callbacks retain original Framework receiver and PendingResult objects.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Context, Error};
use native_context_sdk_abi::{ReceiverDispatch, Reference};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, sync::{Arc, Mutex}};
use binder::{binder_impl::{BorrowedParcel, Parcel}, unstable_api::AsNative};
pub use native_context_sdk_abi::{Intent, IntentData, IntentFilter, ReceiverRegistrationSpec};
/// Selected real receiver delivery value.
#[derive(Clone, Debug)]
pub struct BroadcastDelivery {
    /// Original immutable Intent/Bundle payload projection.
    pub intent: Intent,
}

/// An Intent issued by the actual Context receiver/AMS sticky-result path.
#[derive(Clone)]
pub struct ReceivedIntent(native_application_abi::SharedReference);
impl ReceivedIntent {
    /// Retains the same original Intent delivered to this receiver.
    pub fn from_delivery(intent: &Intent) -> Option<Self> {
        intent.received_state.as_ref().map(Self::from_received_state)
    }
    /// Retains the same prepared Intent in a Framework-owned receiver delivery.
    pub fn from_received_state(state: &native_context_sdk_abi::ReceivedIntentState) -> Self {
        Self(state.object.clone())
    }
    /// Original Intent.getIntExtra on this Intent and its original Bundle.
    pub fn int_extra(&self, key: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_received_intent_get_int_extra(reference: *const Reference,
                key: *const u8, length: usize, fallback: i32, output: *mut i32) -> *mut c_void;
        }
        let mut result = fallback;
        original(unsafe { native_context_sdk_received_intent_get_int_extra(
            self.0.as_reference(), key.as_ptr(), key.len(), fallback, &mut result) })?;
        Ok(result)
    }
    /// Original Intent.getBooleanExtra on this Intent and its original Bundle.
    pub fn boolean_extra(&self, key: &str, fallback: bool) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_received_intent_get_boolean_extra(reference: *const Reference,
                key: *const u8, length: usize, fallback: bool, output: *mut bool) -> *mut c_void;
        }
        let mut result = fallback;
        original(unsafe { native_context_sdk_received_intent_get_boolean_extra(
            self.0.as_reference(), key.as_ptr(), key.len(), fallback, &mut result) })?;
        Ok(result)
    }
    /// Original Intent.getStringExtra, with the nullable UTF-16 result unchanged.
    pub fn string_extra(&self, key: &str) -> Result<Option<Vec<u16>>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_received_intent_get_string_extra(reference: *const Reference,
                key: *const u8, length: usize, output: *mut c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void) -> *mut c_void;
        }
        // API: M:android.content.Intent#getStringExtra(String)
        unsafe extern "C" fn receive(output: *mut c_void, units: *const u16,
            length: usize, present: bool) -> *mut c_void {
            if !present { return std::ptr::null_mut(); }
            let mut result = Vec::new();
            if result.try_reserve_exact(length).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if length != 0 { result.extend_from_slice(std::slice::from_raw_parts(units, length)); }
            output.cast::<Option<Vec<u16>>>().write(Some(result));
            std::ptr::null_mut()
        }
        let mut result = None;
        original(unsafe { native_context_sdk_received_intent_get_string_extra(
            self.0.as_reference(), key.as_ptr(), key.len(), (&mut result as *mut Option<Vec<u16>>).cast(), receive) })?;
        Ok(result)
    }
}

fn original(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Real PendingResult lease from the original callback, not a fabricated ordered state.
pub struct BroadcastPendingResult { original: Reference, sending_user_id: i32 }
/// Same original detached PendingResult. Drop is not a fabricated finish.
pub struct BroadcastAsyncResult(native_application_abi::SharedReference);
impl BroadcastPendingResult {
    /// The sending user from this delivery's original PendingResult.
    pub fn sending_user_id(&self) -> i32 { self.sending_user_id }

    /// Original one-time goAsync detachment from this actual receiver return path.
    pub fn go_async(&mut self) -> Result<Option<BroadcastAsyncResult>, CallbackFailure> {
        extern "C" { fn native_context_sdk_receiver_go_async(pending: *const c_void,
            output: *mut Reference, present: *mut bool) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_context_sdk_receiver_go_async(self.original.as_ptr(), output.as_mut_ptr(), &mut present) };
        if failure.is_null() { Ok(present.then(|| BroadcastAsyncResult(unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) }))) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl BroadcastAsyncResult {
    /// Explicit original finish with QueuedWork/Remote-only catch and same partial state.
    pub fn finish(&self) -> Result<(), CallbackFailure> {
        extern "C" { fn native_context_sdk_receiver_async_finish(result: *const c_void) -> *mut c_void; }
        let failure = unsafe { native_context_sdk_receiver_async_finish(self.0.as_ptr()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
/// Existing receiver callback failure, retaining actual owned Throwable when supplied.
#[derive(Debug)]
pub enum ReceiverCallbackError {
    /// Existing diagnostic-only unsupported callback branch.
    Diagnostic(String),
    /// Same allocating producer's original failure.
    Original(CallbackFailure),
}
impl std::fmt::Display for ReceiverCallbackError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Diagnostic(value) => out.write_str(value), Self::Original(value) => value.fmt(out) }
    }
}
impl std::error::Error for ReceiverCallbackError {}
/// Client-local receiver subclass; only its C dispatch crosses the artifact boundary.
pub trait NativeBroadcastReceiver: Send + Sync + 'static {
    /// Roots this same subclass's enclosing object before an actual registration
    /// escapes. Resident final receiver fields remain inward, avoiding a parent
    /// strong ring. None means this subclass has no separate enclosing object.
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> { Ok(None) }
    /// Original onReceive on the selected Context's dispatcher Handler.
    fn on_receive(&self, receiver: &NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult,
        actual_outer: &Reference) -> Result<(), ReceiverCallbackError>;
    /// Original inherited Object.hashCode; a real subclass override can replace it.
    fn hash_code(&self, identity_hash: i32) -> i32 { identity_hash }
    /// Original virtual Object.toString, evaluated only when the Framework catch
    /// concatenates this actual receiver. This is not a component-name heuristic.
    fn object_to_string(&self, class_name: &str, identity_hash: i32)
        -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{class_name}@{:x}", self.hash_code(identity_hash) as u32)
            .to_utf16_vec())
    }
}
struct Callback {
    receiver: Box<dyn NativeBroadcastReceiver>,
    source_binding: Arc<Mutex<Option<native_application_abi::SourceBinding>>>,
}
/// Same original Framework BroadcastReceiver identity across repeated Context registrations.
#[derive(Clone)]
pub struct NativeBroadcastReceiverObject(native_application_abi::SharedReference,
    Option<Arc<Mutex<Option<native_application_abi::SourceBinding>>>>);
impl NativeBroadcastReceiverObject {
    /// Binds one subclass and its original Java class metadata to the Framework constructor.
    /// The receiver owner synchronously copies the borrowed name; it is not an APP root.
    pub fn new(class_name: &str, receiver: Box<dyn NativeBroadcastReceiver>) -> Self {
        Self::new_with_source(class_name, receiver, None)
    }
    /// Same BroadcastReceiver constructor with the allocating image's resident code lease.
    /// It is independent of the inward callback owner; registrations retain their actual
    /// outer Context separately, and queued Args retain that same whole component.
    pub fn new_with_source(class_name: &str, receiver: Box<dyn NativeBroadcastReceiver>,
        source: Option<&Reference>) -> Self {
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn retain(owner: *const c_void) {
            Arc::increment_strong_count(owner.cast::<Callback>());
        }
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn release(owner: *const c_void) {
            drop(Arc::from_raw(owner.cast::<Callback>()));
        }
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn outward_reference(owner: *const c_void,
            output: *mut Reference, present: *mut bool, code_output: *mut Reference,
            code_present: *mut bool, code_required: *mut bool) -> *mut c_void {
            let callback = &*owner.cast::<Callback>();
            let binding = callback.source_binding.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
            present.write(false);
            code_present.write(false);
            code_required.write(binding.is_some());
            if let Some(binding) = binding {
                match binding.rooted() {
                    Some(code) => {
                        // Transfer to the resident caller before the APP virtual
                        // call. No APP local owns the final escaping code root.
                        code_output.write(code);
                        code_present.write(true);
                    }
                    None => return std::ptr::null_mut(),
                }
            }
            match callback.receiver.outward_reference() {
                Ok(Some(reference)) => {
                    output.write(reference); present.write(true); std::ptr::null_mut()
                }
                Ok(None) => { present.write(false); std::ptr::null_mut() }
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
        unsafe extern "C" fn on_receive(owner: *const c_void, raw: *mut c_void,
            pending: *const Reference, sending_user_id: i32, actual_outer: *const Reference,
            received_state: *const native_context_sdk_abi::ReceivedIntentState,
            receiver: *const Reference) -> *mut c_void {
            let parcel = BorrowedParcel::from_raw(raw.cast()).expect("receiver value Parcel");
            let result = (|| -> Result<(), ReceiverCallbackError> {
                parcel.set_data_position(0).map_err(|error| ReceiverCallbackError::Original(
                    native_binder_failure_sdk::status_to_callback_failure(error.into())))?;
                let mut intent = Intent::read_from(&parcel).map_err(|error| ReceiverCallbackError::Original(
                    native_binder_failure_sdk::status_to_callback_failure(error.into())))?;
                intent.received_state = received_state.as_ref().cloned();
                let mut pending = BroadcastPendingResult { original: (*pending).clone(), sending_user_id };
                // Frame issues this same receiver from its live Record, not from
                // the possibly retired constructor-return envelope. This clone
                // may escape safely: it owns the original dispatch and code root.
                let receiver = NativeBroadcastReceiverObject::from_borrowed_reference(&*receiver);
                // No SDK or Framework mutable field guard spans the foreign subclass call.
                (*owner.cast::<Callback>()).receiver.on_receive(
                    &receiver, &BroadcastDelivery { intent }, &mut pending, &*actual_outer)
            })();
            match result {
                Ok(()) => std::ptr::null_mut(),
                Err(ReceiverCallbackError::Original(original)) => original.into_owned_handle(),
                Err(diagnostic) => CallbackFailure::new(diagnostic).into_owned_handle(),
            }
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn object_to_string(owner: *const c_void,
            class_name: *const u8, length: usize, identity_hash: i32, output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
            let class_name = std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(class_name, length));
            match (*owner.cast::<Callback>()).receiver.object_to_string(class_name, identity_hash) {
                Ok(text) => { receive(output, text.as_ptr(), text.len()); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        let source_binding = Arc::new(Mutex::new(None));
        let dispatch = ReceiverDispatch { object: unsafe {
            native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Callback { receiver,
                    source_binding: source_binding.clone() })).cast(), retain, release,
            ))
        },
            outward_reference, on_receive, object_to_string };
        Self(unsafe { native_application_abi::SharedReference::from_owned(
            native_context_sdk_receiver_new(&dispatch, class_name.as_ptr(), class_name.len(),
                source.map_or(std::ptr::null(), |source| source)),
        ) },
            Some(source_binding))
    }
    /// Attaches the SAME resident Application's inward code binding after the
    /// original component attach. The constructor and receiver identity are not
    /// deferred or replaced, and this field does not retain the Application.
    /// Actual registration upgrades it before publishing a dispatcher/queued Args.
    pub fn bind_source_binding(&self, binding: &native_application_abi::SourceBinding)
        -> Result<(), CallbackFailure> {
        let slot = self.1.as_ref().ok_or_else(|| CallbackFailure::new(
            ReceiverCallbackError::Diagnostic(
                "receiver source binding requires its original constructor handle".to_owned())))?;
        let next = binding.clone();
        let retired = {
            let mut slot = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            slot.replace(next)
        };
        drop(retired);
        Ok(())
    }
    /// Borrows the constructor-issued receiver; this object holds no Activity root.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Projects the same constructor-issued object for a platform SDK reader.
    /// # Safety
    /// The reference is a live object returned by this SDK's BroadcastReceiver constructor.
    /// It is retained with its resident operations, never interpreted as a Rust receiver.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Self {
        Self(native_application_abi::SharedReference::from_owned(reference.clone()), None)
    }
}
impl Context {
    /// Original registerReceiver(null, filter) using this Context's user/identity.
    pub fn query_sticky_broadcast(&self, filter: IntentFilter) -> Result<Option<ReceivedIntent>, Error> {
        extern "C" {
            fn native_context_sdk_context_query_sticky(context: *const c_void,
                input: *mut c_void, present: *mut bool, output: *mut Reference) -> *mut c_void;
        }
        let mut parcel = Parcel::new();
        ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 }
            .write_to(&mut parcel.borrowed()).map_err(Error::Parcel)?;
        let mut present = false;
        let mut result = std::mem::MaybeUninit::uninit();
        original(unsafe { native_context_sdk_context_query_sticky(self.as_abi().object.as_ptr(),
            parcel.as_native_mut().cast(), &mut present, result.as_mut_ptr()) }).map_err(Error::Original)?;
        // The registrar returns an Arc<RegisteredReceiverArgs> lease for this
        // original delivery, with worker-safe retain and release.
        Ok(present.then(|| ReceivedIntent(unsafe {
            native_application_abi::SharedReference::from_owned(result.assume_init())
        })))
    }
    /// One actual registerReceiver operation, returning its nullable sticky Intent. The
    /// selected Context fills package, attribution, user and original receiver identity.
    pub fn register_receiver(&self, receiver: &NativeBroadcastReceiverObject,
        registration: ReceiverRegistrationSpec, handler: Option<&Handler>)
        -> Result<Option<Intent>, Error> {
        self.register_receiver_internal(receiver, registration, handler, false, true)
    }
    /// The original system API selects UserHandle.ALL without substituting this Context.
    pub fn register_receiver_for_all_users(&self, receiver: &NativeBroadcastReceiverObject,
        registration: ReceiverRegistrationSpec, handler: Option<&Handler>)
        -> Result<Option<Intent>, Error> {
        self.register_receiver_internal(receiver, registration, handler, true, true)
    }
    /// Same original registration at a caller that discards the sticky return.
    pub fn register_receiver_ignoring_sticky(&self, receiver: &NativeBroadcastReceiverObject,
        registration: ReceiverRegistrationSpec, handler: Option<&Handler>, all_users: bool)
        -> Result<(), Error> {
        self.register_receiver_internal(receiver, registration, handler, all_users, false).map(|_| ())
    }
    fn register_receiver_internal(&self, receiver: &NativeBroadcastReceiverObject,
        registration: ReceiverRegistrationSpec, handler: Option<&Handler>, for_all_users: bool,
        return_sticky: bool)
        -> Result<Option<Intent>, Error> {
        let mut parcel = Parcel::new();
        registration.write_to(&mut parcel.borrowed()).map_err(Error::Parcel)?;
        let failure = unsafe { native_context_sdk_context_register_receiver(self.as_abi().object.as_ptr(),
            receiver.0.as_reference(), parcel.as_native_mut().cast(),
            handler.map_or(std::ptr::null(), |handler| handler.clone().into_owned_native_handle()),
            for_all_users, return_sticky) };
        if !failure.is_null() {
            let original = unsafe { CallbackFailure::from_owned_handle(failure) };
            return Err(Error::Original(original));
        }
        // The synchronous owner just wrote the actual nullable sticky reply into this
        // same Parcel; rewind to its first value before decoding that reply.
        unsafe { parcel.set_data_position(0) }.map_err(Error::Parcel)?;
        if parcel.read::<bool>().map_err(Error::Parcel)? {
            Intent::read_from(&parcel.borrowed()).map(Some).map_err(Error::Parcel)
        } else { Ok(None) }
    }
    /// Original forget-local-before-AMS unregister, using the same receiver parameter.
    /// Dropping a receiver object does not substitute for this explicit operation.
    pub fn unregister_receiver(&self, receiver: &NativeBroadcastReceiverObject) -> Result<(), Error> {
        let failure = unsafe { native_context_sdk_receiver_unregister(
            self.as_abi().object.as_ptr(), receiver.0.as_reference()) };
        if failure.is_null() { Ok(()) }
        else {
            let original = unsafe { CallbackFailure::from_owned_handle(failure) };
            Err(Error::Original(original))
        }
    }
}
extern "C" {
    fn native_context_sdk_receiver_new(dispatch: *const ReceiverDispatch,
        class_name: *const u8, class_name_length: usize, source: *const Reference) -> Reference;
    fn native_context_sdk_receiver_unregister(context: *const c_void,
        receiver: *const Reference) -> *mut c_void;
    fn native_context_sdk_context_register_receiver(context: *const c_void, receiver: *const Reference,
        input: *mut c_void, handler: *const c_void, for_all_users: bool, return_sticky: bool) -> *mut c_void;
}
