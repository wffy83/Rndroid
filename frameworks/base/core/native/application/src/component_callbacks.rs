// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context and Application SDK registration for the original ComponentCallbacks object.
use native_application_abi::{ActivityEvent, Reference, SharedReference, SourceBinding};
use super::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use std::{ffi::c_void, mem::ManuallyDrop, panic::{catch_unwind, AssertUnwindSafe}, sync::{Arc, Weak}};

/// The original shared callback allocation registered with its Application or WindowContext.
pub trait ComponentCallbacks: Send + Sync + 'static {
    /// Keep this token with the original callback object from construction through removal.
    fn identity(&self) -> ObjectToken;
    /// Receives the original Configuration for this synchronous dispatch.
    fn configuration_changed(&self, configuration: &Configuration) -> Result<(), CallbackFailure>;
    /// Original ComponentCallbacks.onLowMemory.
    fn low_memory(&self) -> Result<(), CallbackFailure>;
    /// True only for objects implementing ComponentCallbacks2.
    const HANDLES_TRIM_MEMORY: bool = false;
    /// Receives the original signed level when ComponentCallbacks2 is implemented.
    fn trim_memory(&self, _level: i32) -> Result<(), CallbackFailure> { Ok(()) }
}

/// An owned callback reference. Functions/code/data must remain live through all snapshots.
#[repr(transparent)]
pub struct MemoryCallbacks<'source>(MemoryCallbackParts<'source>);

/// Consumed by the registering owner after the SDK pairs the observer with its operations.
#[repr(C)]
pub struct MemoryCallbackParts<'source> {
    /// Original object identity and lifetime, not a separate Application callback registry.
    pub object: native_application_abi::Reference,
    /// Original callback allocator's once-issued identity, shared by all aliases.
    /// Never reconstructed from invoke data or a native metadata envelope.
    pub original_identity: u64,
    /// Returns one owned shared Runtime failure, or null. No Rust error layout crosses owners.
    pub low_memory: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// None represents ComponentCallbacks rather than ComponentCallbacks2.
    pub trim_memory: Option<unsafe extern "C" fn(*const c_void, i32) -> *mut c_void>,
    /// Synchronous same mutable Configuration table, not copied configuration state.
    pub configuration: unsafe extern "C" fn(*const c_void,
        *const native_configuration_client::Configuration) -> *mut c_void,
    /// Optional matched WindowContext member declaration. Borrowed for registration only.
    pub inward_binding: Option<&'source SourceBinding>,
    /// Independent supplying APP image, never an Application/object substitute.
    pub code_source: &'source Reference,
    /// Optional original enclosing Application source, separate from callback invoke data.
    pub source_binding: Option<&'source SourceBinding>,
}

impl<'source> MemoryCallbacks<'source> {
    /// Transfers the SDK-issued registration to its original controller.
    #[doc(hidden)]
    pub fn into_owner_parts(self) -> MemoryCallbackParts<'source> {
        self.0
    }

    /// Forms the ordinary strong registration in the registering Application's controller.
    pub(crate) fn for_application<T: ComponentCallbacks>(
        instance: Arc<T>, source: &'source InwardApplicationContext,
    ) -> Self {
        Self::new(instance, source.source_binding(), None)
    }

    /// Forms the WindowContext registration for an object that owns the WindowContext.
    /// The controller keeps a weak member and lends its original allocation to outward sources.
    #[doc(hidden)]
    pub fn with_window_member<T: ComponentCallbacks, R>(
        instance: Arc<T>, source: &InwardApplicationContext, register: impl FnOnce(MemoryCallbacks<'_>) -> R,
    ) -> R {
        let weak = Arc::downgrade(&instance);
        // The descriptor carries one Weak<T>. Its operations retain only the weak allocation.
        let member = unsafe {
            let reference = Reference::from_raw_parts(Weak::into_raw(weak).cast(), retain_weak::<T>, release_weak::<T>);
            SourceBinding::from_owner_parts(SharedReference::from_owned(reference), acquire::<T>, 0)
        };
        register(MemoryCallbacks::new(instance, source.source_binding(), Some(&member)))
    }

    fn new<T: ComponentCallbacks>(
        instance: Arc<T>, source: &'source SourceBinding, inward_binding: Option<&'source SourceBinding>,
    ) -> Self {
        Self(MemoryCallbackParts {
            original_identity: instance.identity().as_raw(),
            object: callback_reference(instance),
            configuration: configuration_changed::<T>,
            low_memory: low_memory::<T>,
            trim_memory: T::HANDLES_TRIM_MEMORY.then_some(trim_memory::<T>),
            inward_binding,
            code_source: source.reference(),
            // A strong Application registration already owns its callback directly.
            source_binding: inward_binding.map(|_| source),
        })
    }
}

fn callback_reference<T: Send + Sync + 'static>(instance: Arc<T>) -> Reference {
    // These lifecycle operations transfer one strong count of the exact original Arc.
    unsafe { Reference::from_raw_parts(Arc::into_raw(instance).cast(), retain::<T>, release::<T>) }
}

// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks), M:android.app.Application#registerActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks)
unsafe extern "C" fn retain<T: Send + Sync + 'static>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks), M:android.app.Application#registerActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks)
unsafe extern "C" fn release<T: Send + Sync + 'static>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks)
unsafe extern "C" fn retain_weak<T: ComponentCallbacks>(data: *const c_void) {
    let weak = ManuallyDrop::new(unsafe { Weak::<T>::from_raw(data.cast()) });
    let _ = Weak::into_raw(Weak::clone(&weak));
}

// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks)
unsafe extern "C" fn release_weak<T: ComponentCallbacks>(data: *const c_void) {
    drop(unsafe { Weak::<T>::from_raw(data.cast()) });
}

// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks)
unsafe extern "C" fn acquire<T: ComponentCallbacks>(data: *const c_void, output: *mut SharedReference) -> bool {
    let weak = ManuallyDrop::new(unsafe { Weak::<T>::from_raw(data.cast()) });
    let Some(instance) = weak.upgrade() else { return false; };
    unsafe { output.write(SharedReference::from_owned(callback_reference(instance))) };
    true
}

fn dispatch(invoke: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(invoke)).unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other("Application callback panicked")))
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.content.ComponentCallbacks#onConfigurationChanged(android.content.res.Configuration)
unsafe extern "C" fn configuration_changed<T: ComponentCallbacks>(
    data: *const c_void, configuration: *const Configuration,
) -> *mut c_void {
    dispatch(|| unsafe { (&*data.cast::<T>()).configuration_changed(&*configuration) })
}

// API: M:android.content.ComponentCallbacks#onLowMemory()
unsafe extern "C" fn low_memory<T: ComponentCallbacks>(data: *const c_void) -> *mut c_void {
    dispatch(|| unsafe { (&*data.cast::<T>()).low_memory() })
}

// API: M:android.content.ComponentCallbacks2#onTrimMemory(int)
unsafe extern "C" fn trim_memory<T: ComponentCallbacks>(data: *const c_void, level: i32) -> *mut c_void {
    dispatch(|| unsafe { (&*data.cast::<T>()).trim_memory(level) })
}

/// Observer of the original Application's Activity lifecycle events.
pub trait ActivityLifecycleObserver: Send + Sync + 'static {
    /// Receives the same Activity and optional saved state for this event.
    fn on_activity_event(&self, event: ActivityEvent, activity: &Reference, state: Option<&mut Reference>)
        -> Result<(), CallbackFailure>;
}

type ActivityDispatch = unsafe extern "C" fn(*const c_void, ActivityEvent, *const Reference, *mut Reference) -> *mut c_void;

/// A typed Android Application.ActivityLifecycleCallbacks registration object.
#[repr(C)]
#[derive(Clone)]
pub struct ActivityLifecycleCallbacks {
    object: SharedReference,
    invoke: ActivityDispatch,
}

impl ActivityLifecycleCallbacks {
    /// Declares this original observer. Cloned handles retain the same registration identity.
    pub fn new<T: ActivityLifecycleObserver>(observer: Arc<T>) -> Self {
        Self {
            object: unsafe { SharedReference::from_owned(callback_reference(observer)) },
            invoke: activity_event::<T>,
        }
    }

    /// The original observer's identity while this handle remains live.
    #[doc(hidden)]
    pub fn identity(&self) -> *const c_void { self.object.as_ptr() }

    /// Runs a snapshot entry on its actual Activity callback thread.
    ///
    /// # Safety
    /// The owner holds the original Activity, saved state and declaring image through return.
    #[doc(hidden)]
    pub unsafe fn invoke(&self, event: ActivityEvent, activity: &Reference, state: Option<&mut Reference>)
        -> Result<(), CallbackFailure> {
        let failure = unsafe {
            (self.invoke)(self.object.as_ptr(), event, activity, state.map_or(std::ptr::null_mut(), std::ptr::from_mut))
        };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

// API: M:android.app.Application#registerActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks)
unsafe extern "C" fn activity_event<T: ActivityLifecycleObserver>(
    data: *const c_void, event: ActivityEvent, activity: *const Reference, state: *mut Reference,
) -> *mut c_void {
    dispatch(|| unsafe { (&*data.cast::<T>()).on_activity_event(event, &*activity, state.as_mut()) })
}
