// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original COW handler list and Thread's single global pre-handler field.
//! The Application's original class-static slot is this manager's external root.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::Unpaired;
use native_application_abi::Reference;
use native_copy_on_write_array_list_client::{ResidentCopyOnWriteArrayList,ResidentObjectValue};
use native_handler_runtime::CallbackFailure;
use native_thread_client::{DispatchResult, Thread, UncaughtFailure, UncaughtHandler, UncaughtHandlerHandle};
use std::{ffi::c_void, sync::{Arc, Weak}};

/// Actual original declared UncaughtExceptionHandler, not an identity wrapper.
pub trait ExceptionHandler: Send + Sync {
    /// Invokes the original handler with the same nullable Thread and failure.
    fn uncaught_exception(&self, thread: Option<&Thread>, failure: &UncaughtFailure)
        -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
enum Handler {
    Original(UncaughtHandlerHandle),
    Declared(Arc<dyn ExceptionHandler>),
}
impl Handler {
    fn identity(&self)->usize{
        match self{
            Self::Original(handler)=>handler.original_identity(),
            // The actual anonymous PluginExceptionHandler allocation, never
            // this transport's Arc/header, an escaping lease or a trait vtable.
            Self::Declared(handler)=>Arc::as_ptr(handler) as *const () as usize,
        }
    }
}
/// Original ordered pre-handler registry and single global-handler delegate.
pub struct UncaughtExceptionPreHandlerManager {
    handlers: ResidentCopyOnWriteArrayList,
    global: Arc<GlobalHandler>,
}
struct GlobalHandler { manager: Weak<UncaughtExceptionPreHandlerManager>, class_name: Vec<u16> }
impl UncaughtExceptionPreHandlerManager {
    /// Constructs the original Core COW list and weak global delegate.
    pub fn new() -> Result<Arc<Self>,CallbackFailure> {
        let handlers=ResidentCopyOnWriteArrayList::new()?;
        Ok(Arc::new_cyclic(|manager| Self {
            handlers,
            global: Arc::new(GlobalHandler { manager: manager.clone(), class_name:
                "com.android.systemui.shared.system.UncaughtExceptionPreHandlerManager$GlobalUncaughtExceptionHandler"
                    .to_utf16_vec() }),
        }))
    }
    /// The caller has ALREADY assigned its original class-static manager field.
    /// Thread independently retains the full Application source through invoke
    /// and final release RETURN, including an enclosing constructor failure.
    pub fn register_handler(&self, handler: Arc<dyn ExceptionHandler>, source: &Reference)
        -> Result<(), CallbackFailure> {
        let expected = self.global.descriptor();
        if let Some(current) = Thread::get_uncaught_pre_handler() {
            if !current.same_instance(&expected) {
                if current.is_declared_class(&GLOBAL_HANDLER_CLASS) {
                    return Err(native_throwable_sdk::illegal_state_message(Some(
                        &"Two UncaughtExceptionPreHandlerManagers created".to_utf16_vec())));
                }
                self.add_handler(Handler::Original(current))?;
                unsafe { Arc::increment_strong_count(Arc::as_ptr(&self.global));
                    Thread::set_uncaught_pre_handler_with_source(Some(expected), source); }
            }
        } else {
            unsafe { Arc::increment_strong_count(Arc::as_ptr(&self.global));
                Thread::set_uncaught_pre_handler_with_source(Some(expected), source); }
        }
        self.add_handler(Handler::Declared(handler))?;
        Ok(())
    }
    fn add_handler(&self, handler: Handler)->Result<(),CallbackFailure> {
        // Original COW contains() and add() are separate calls. Do not turn
        // their compound operation into an additional synchronized method.
        let identity=handler.identity();
        let reference=handler_reference(handler);
        let value=unsafe{ResidentObjectValue::from_reference(&reference,identity)};
        let present=unsafe{self.handlers.contains_default_object(Some(&value))}?;
        if !present {
            unsafe{self.handlers.add(Some(&value))}?;
        }
        Ok(())
    }
    fn handle(&self, thread: Option<&Thread>, failure: &UncaughtFailure) -> DispatchResult {
        // The live manager and COW snapshot own the callbacks they dispatch.
        let snapshot=match self.handlers.snapshot(){Ok(snapshot)=>snapshot,Err(failure)=>return dispatch_failure(
            failure)};
        let preserve=|failure:CallbackFailure|dispatch_failure(failure);
        loop{
            let value=match snapshot.next_slot(){Ok(Some(value))=>value,Ok(None)=>break,
                Err(failure)=>return preserve(failure)};
            let Some(value)=value else{return preserve(native_throwable_sdk::null_pointer_failure());};
            let handler=match handler_from_reference(value.as_reference()){
                Ok(handler)=>handler,Err(failure)=>return preserve(failure)};
            match handler {
                Handler::Original(handler) => {
                    let outcome = unsafe { handler.invoke(thread, failure) };
                    // The existing Thread ABI has no Throwable readout on a
                    // secondary Handler failure. Do not guess Exception, print
                    // its Native diagnostic as Java, or clear it to success.
                    match outcome {
                        DispatchResult::Handler(error) if error.payload.is_null() => {},
                        DispatchResult::Output(native_thread_client::OutputResult::Complete) => {},
                        other => return other,
                    }
                }
                Handler::Declared(handler) => {
                    if let Err(original) = handler.uncaught_exception(thread, failure) {
                        // A reached Exception-only Log.wtf(String,Throwable)
                        // catch still requires its nullable UTF-16 message API.
                        // Keep the original failure instead of swallowing an
                        // opaque/native error as the original catch's success.
                        return preserve(original);
                    }
                }
            }
        }
        DispatchResult::Handler(native_thread_client::Failure::success())
    }
}
// This is an opaque finite interface transport. Android identity is supplied
// separately from the actual declared object or original Thread descriptor.
fn handler_reference(handler:Handler)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(handler)).cast(),retain_handler,release_handler, HANDLER_REFERENCE_CLASS.identity()) }
}
fn handler_from_reference(reference:&Reference)->Result<&Handler,CallbackFailure>{
    if !reference.has_class(HANDLER_REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(Unpaired("same original pre-handler interface issuer required")));
    }
    // SAFETY: only handler_reference issues this immutable Arc<Handler> facet;
    // the Core iterator loan independently retains that object and image code.
    Ok(unsafe{&*reference.as_ptr().cast::<Handler>()})
}
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn retain_handler(data:*const c_void){Arc::increment_strong_count(data.cast::<Handler>());}
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn release_handler(data:*const c_void){drop(Arc::from_raw(data.cast::<Handler>()));}
impl GlobalHandler {
    fn descriptor(&self) -> UncaughtHandler {
        UncaughtHandler { context: (self as *const Self).cast_mut().cast(), invoke, release,
            class: GLOBAL_HANDLER_CLASS.identity(),
            class_name: self.class_name.as_ptr(), class_name_length: self.class_name.len() }
    }
}
// API: M:java.lang.Thread.UncaughtExceptionHandler#uncaughtException(Thread,Throwable)
unsafe extern "C" fn invoke(context: *mut c_void, thread: *const c_void,
    failure: *const UncaughtFailure) -> DispatchResult {
    let global = &*context.cast::<GlobalHandler>();
    let Some(manager) = global.manager.upgrade() else {
        return dispatch_failure(CallbackFailure::new(Unpaired("Application source no longer roots the original pre-handler manager")));
    };
    let thread = if thread.is_null() { None } else { Some(Thread::acquire(thread)) };
    manager.handle(thread.as_ref(), &*failure)
}
// API: M:java.lang.Thread#setUncaughtExceptionPreHandler(java.lang.Thread.UncaughtExceptionHandler)
unsafe extern "C" fn release(context: *mut c_void) { drop(Arc::from_raw(context.cast::<GlobalHandler>())); }

pub(crate) fn dispatch_failure(original: CallbackFailure) -> DispatchResult {
    if let Some(failure) = original.uncaught() { return DispatchResult::Handler(failure.error); }
    // Preserve the whole opaque CF, not an invented Throwable/readout.
    unsafe extern "C" fn release(context: *mut c_void) { drop(Box::from_raw(context.cast::<CallbackFailure>())); }
    // API: M:java.lang.Thread.UncaughtExceptionHandler#uncaughtException(Thread,Throwable)
    unsafe extern "C" fn describe(context: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let text = (*context.cast::<CallbackFailure>()).to_string();
        emit(output, text.as_ptr(), text.len());
    }
    DispatchResult::Handler(native_thread_client::Failure {
        payload: Box::into_raw(Box::new(original)).cast(), destroy: Some(release), describe: Some(describe) })
}

static HANDLER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
static GLOBAL_HANDLER_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
