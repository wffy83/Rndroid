// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AccessibilityManager reference. Its one singleton lives in the original Framework.
#![allow(missing_docs)]
mod abi;
use abi::{Context, InstanceResult, IntegerResult, ResourceResult};
use native_context_abi::StatusRef;
use native_handler_runtime::{Handler, CallbackFailure};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_system_resources_client::ResourceReadError;
use std::ffi::c_void;
use std::sync::Arc;

pub trait ConstructorContext {
    fn check_cross_user_permission(&self, full: bool) -> binder::Result<i32>;
    fn user(&self) -> i32;
    fn new_main_handler(&self) -> Option<Handler>;
    fn dimension(&self, id: u32) -> Result<i32, ResourceReadError>;
    fn color(&self, id: u32) -> Result<u32, ResourceReadError>;
    fn density(&self) -> Result<f32, ResourceReadError>;
}
extern "C" {
    fn native_accessibility_manager_get_instance(context: *const Context, result: InstanceResult,
        output: *mut c_void);
    fn native_accessibility_manager_release(instance: *const c_void);
    fn native_accessibility_manager_retain(instance: *const c_void);
    fn native_accessibility_manager_add_services_listener(instance: *const c_void, listener: abi::Listener);
    fn native_accessibility_manager_remove_services_listener(instance: *const c_void, identity: *const c_void) -> bool;
    fn native_accessibility_manager_is_enabled(instance: *const c_void,
        receive: IntegerResult, output: *mut c_void);
    fn native_accessibility_manager_is_touch_exploration_enabled(instance: *const c_void,
        receive: IntegerResult, output: *mut c_void);
    fn native_accessibility_manager_add_state_listener(instance: *const c_void,
        listener: *const abi::StateListener, root: *const SharedReference,
        source: *const SourceBinding) -> bool;
    fn native_accessibility_manager_recommended_timeout(instance: *const c_void,
        original_timeout: i32, ui_content_flags: i32) -> i32;
}
struct Instance(*const c_void);
unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}
impl Drop for Instance {
    fn drop(&mut self) { unsafe { native_accessibility_manager_release(self.0) }; }
}
#[derive(Clone)]
pub struct AccessibilityManager { _instance: Arc<Instance> }

struct ListenerCallback(Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>);
#[derive(Clone)]
pub struct ServicesListener(abi::Listener);
struct StateCallback(Box<dyn Fn(bool) -> Result<(), CallbackFailure> + Send + Sync>);
/// Same original listener identity; field storage does not strongly root the enclosing APP.
#[derive(Clone)]
pub struct StateListener(abi::StateListener);
impl StateListener {
    /// Creates the original callback object, not an initial replay or a second state observer.
    pub fn new(callback: impl Fn(bool) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        // API: M:android.view.accessibility.AccessibilityManager#addAccessibilityStateChangeListener(android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener)
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<StateCallback>()); }
        // API: M:android.view.accessibility.AccessibilityManager#addAccessibilityStateChangeListener(android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener)
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<StateCallback>())); }
        // API: M:android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener#onAccessibilityStateChanged(boolean)
        unsafe extern "C" fn invoke(data: *const c_void, enabled: bool) -> *mut c_void {
            match ((*data.cast::<StateCallback>()).0)(enabled) {
                Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle(),
            }
        }
        let data = Arc::into_raw(Arc::new(StateCallback(Box::new(callback)))).cast::<c_void>();
        Self(abi::StateListener { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(data, retain, release)) },
            identity_hash: ((data as usize >> 3) & 0x7fff_ffff) as i32, invoke })
    }
}
impl ServicesListener {
    /// Creates the default-identity listener used by an already published Application.
    /// # Safety
    /// The callback/destructor/failure code must remain loaded through all registered and queued
    /// references. PC's real onCreate follows mAllApplications publication, which roots its image.
    pub unsafe fn for_published_application(callback: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ListenerCallback>()); }
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ListenerCallback>())); }
        unsafe extern "C" fn invoke(data: *const c_void) -> *mut c_void {
            match ((*data.cast::<ListenerCallback>()).0)() {
                Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
            }
        }
        let data = Arc::into_raw(Arc::new(ListenerCallback(Box::new(callback)))).cast::<c_void>();
        // ART's identity-hash generation is a VM mechanism. Retain a stable per-object hash,
        // identity equality and the original ArrayMap hash/collision order, not insertion order.
        let identity_hash = ((data as usize >> 3) & 0x7fff_ffff) as i32;
        Self(abi::Listener { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(data, retain, release)) }, identity_hash, invoke })
    }
}

impl AccessibilityManager {
    /// Original static getInstance with the same original Context issuer. Each
    /// call enters the class monitor, without Context.getSystemService's cache.
    pub fn get_instance_from_context(context: &native_application_abi::Context)
        -> Result<Self, CallbackFailure> {
        extern "C" { fn native_accessibility_manager_sdk_get_instance_from_context(
            context: *const c_void, output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_accessibility_manager_sdk_get_instance_from_context(
            context.object.as_ptr(), output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { Self::from_reference(output.assume_init()) }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original null-Handler overload uses this manager's actual main Handler and returns true.
    /// The original static Manager's map strongly retains the enclosing listener root;
    /// its code binding outlives callback/root destruction and all accepted posts.
    pub fn add_accessibility_state_change_listener(&self, listener: &StateListener,
        root: &SharedReference, source: &SourceBinding) -> bool {
        unsafe { native_accessibility_manager_add_state_listener(self._instance.0,
            &listener.0, root, source) }
    }
    /// Reads the original two live timeout fields; flags/negative values are not revalidated here.
    pub fn recommended_timeout_millis(&self, original_timeout: i32, ui_content_flags: i32) -> i32 {
        unsafe { native_accessibility_manager_recommended_timeout(self._instance.0, original_timeout, ui_content_flags) }
    }
    /// Borrows this same original API object for Frame-internal typed owner
    /// operations. The owning SDK lease remains live through the complete call;
    /// no retain is transferred, state copied or business owner compiled here.
    pub fn borrowed_instance_handle(&self) -> *const c_void { self._instance.0 }
    /// Original short-circuit live state/direct-connection/policy query in the shared owner.
    pub fn is_enabled(&self) -> binder::Result<bool> {
        self.query_boolean(native_accessibility_manager_is_enabled)
    }
    /// Original touch exploration state on this same AccessibilityManager.
    pub fn is_touch_exploration_enabled(&self) -> binder::Result<bool> {
        self.query_boolean(native_accessibility_manager_is_touch_exploration_enabled)
    }
    fn query_boolean(&self, query: unsafe extern "C" fn(*const c_void, IntegerResult, *mut c_void))
        -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value != 0));
        }
        let mut result = None;
        unsafe { query(self._instance.0, receive,
            (&mut result as *mut Option<binder::Result<bool>>).cast()); }
        result.expect("synchronous AccessibilityManager query")
    }
    pub fn into_reference(self) -> Reference {
        unsafe { native_accessibility_manager_retain(self._instance.0) };
        unsafe { Reference::from_raw_parts( self._instance.0, native_accessibility_manager_retain,
            native_accessibility_manager_release ) }
    }
    /// # Safety
    /// reference must be an owned reference from this manager's original shared owner.
    pub unsafe fn from_reference(reference: Reference) -> Self {
        let data = reference.as_ptr();
        native_accessibility_manager_retain(data);
        Self { _instance: Arc::new(Instance(data)) }
    }
    pub fn add_services_state_listener(&self, listener: &ServicesListener) {
        unsafe { native_accessibility_manager_add_services_listener(self._instance.0, listener.0.clone()) };
    }
    pub fn remove_services_state_listener(&self, listener: &ServicesListener) -> bool {
        unsafe { native_accessibility_manager_remove_services_listener(self._instance.0, listener.0.object.as_ptr()) }
    }
    pub fn get_instance(context: &dyn ConstructorContext) -> binder::Result<Self> {
        // The borrowed trait object stays entirely in this image; only our callbacks see it.
        unsafe fn input<'a>(data: *const c_void) -> &'a dyn ConstructorContext {
            *data.cast::<&dyn ConstructorContext>()
        }
        unsafe extern "C" fn permission(data: *const c_void, full: bool,
            receive: IntegerResult, output: *mut c_void) {
            match input(data).check_cross_user_permission(full) {
                Ok(value) => receive(output, value, StatusRef::OK),
                Err(error) => receive(output, 0, StatusRef::borrow(&error)),
            }
        }
        unsafe extern "C" fn user(data: *const c_void) -> i32 { input(data).user() }
        unsafe extern "C" fn new_main_handler(data: *const c_void) -> *const c_void {
            input(data).new_main_handler().map_or(std::ptr::null(), Handler::into_owned_native_handle)
        }
        unsafe fn resource(result: Result<u32, ResourceReadError>, receive: ResourceResult,
            output: *mut c_void) {
            match result {
                Ok(value) => receive(output, value, false, StatusRef::OK),
                Err(mut error) => {
                    // The Resources owner supplies the original exception lease. Its
                    // NotFound flag remains independent of Binder's encoding; an opaque
                    // Native diagnostic is not evidence of IllegalStateException.
                    let not_found = error.not_found;
                    let original = error.original.take().unwrap_or_else(||
                        native_binder_failure_sdk::callback_failure_local_exception(
                            CallbackFailure::new(error)));
                    let status = binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original);
                    receive(output, 0, not_found, StatusRef::borrow(&status));
                }
            }
        }
        unsafe extern "C" fn dimension(data: *const c_void, id: u32, cb: ResourceResult, out: *mut c_void) {
            resource(input(data).dimension(id).map(|value| value as u32), cb, out);
        }
        unsafe extern "C" fn color(data: *const c_void, id: u32, cb: ResourceResult, out: *mut c_void) {
            resource(input(data).color(id), cb, out);
        }
        unsafe extern "C" fn density(data: *const c_void, cb: ResourceResult, out: *mut c_void) {
            resource(input(data).density().map(f32::to_bits), cb, out);
        }
        unsafe extern "C" fn receive(out: *mut c_void, instance: *const c_void, status: StatusRef) {
            *out.cast::<Option<binder::Result<AccessibilityManager>>>() = Some(status.copy_result()
                .map(|()| AccessibilityManager { _instance: Arc::new(Instance(instance)) }));
        }
        let context = Context { data: (&context as *const &dyn ConstructorContext).cast(),
            permission, user, new_main_handler, dimension, color, density };
        let mut result: Option<binder::Result<Self>> = None;
        unsafe { native_accessibility_manager_get_instance(&context, receive,
            (&mut result as *mut Option<binder::Result<Self>>).cast()) };
        result.expect("synchronous AccessibilityManager constructor result")
    }
}
