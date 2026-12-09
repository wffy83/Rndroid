// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API client for the original hidden Stub and two IWindowManager methods.

pub(crate) mod abi;
use abi::Declaration;
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_graphics_region_sdk::Region;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}, sync::Arc};

/// Original resident Binder callback and the enclosing owner it retains per call.
pub trait GestureExclusionCallbacks: Send + Sync + 'static {
    /// Retains the same original enclosing owner through delivery.
    fn rooted_source(&self) -> Result<SharedReference, CallbackFailure>;

    /// Receives the original display and both nullable Region arguments.
    fn on_changed(&self, display: i32, excluded: Option<&Region>, unrestricted: Option<&Region>)
        -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
/// Same original logical Stub; its native peer is materialized only by the real WM call.
pub struct Listener(SharedReference);
/// Original owned failure and the producing Binder boundary's declared catch classification.
pub struct CallFailure {
    /// Same actual Throwable/failure capability, not a reconstructed status message.
    pub original: CallbackFailure,
    /// Whether the producer identified the original RemoteException catch branch.
    pub remote_exception: bool,
}
impl Listener {
    /// Constructs the logical Stub. The real WM entry still materializes its Binder peer.
    pub fn new<T: GestureExclusionCallbacks>(callbacks: T, image: &SourceBinding) -> Result<Self, CallbackFailure> {
        let data = Arc::into_raw(Arc::new(callbacks)).cast();
        let declaration = Declaration {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(data, retain::<T>, release::<T>)) },
            root: root::<T>,
            changed: changed::<T>,
            _image: image.weak_owner().clone(),
        };
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            complete(native_gesture_exclusion_listener_new(&declaration, output.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(output.assume_init())))
        }
    }
    /// Original WM registration on this display, including its synchronous initial callback.
    pub fn register(&self,display:i32)->Result<(),CallFailure>{self.change(display,true)}
    /// Original same-listener WM unregistration; no local cancellation or cache clearing is added.
    pub fn unregister(&self,display:i32)->Result<(),CallFailure>{self.change(display,false)}
    fn change(&self,display:i32,register:bool)->Result<(),CallFailure>{
        let mut remote=false;
        let listener = self.0.as_reference();
        let failure=unsafe{if register{native_wm_register_gesture_exclusion(listener,display,&mut remote)}
            else{native_wm_unregister_gesture_exclusion(listener,display,&mut remote)}};
        complete(failure).map_err(|original|CallFailure{original,remote_exception:remote})
    }
}

fn invoke(callback: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Gesture exclusion callback panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn retain<T: GestureExclusionCallbacks>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn release<T: GestureExclusionCallbacks>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: C:android.view.ISystemGestureExclusionListener.Stub#<init>()
unsafe extern "C" fn root<T: GestureExclusionCallbacks>(data: *const c_void, output: *mut SharedReference) -> *mut c_void {
    invoke(|| {
        let source = unsafe { &*data.cast::<T>() }.rooted_source()?;
        unsafe { output.write(source) };
        Ok(())
    })
}

// API: M:android.view.ISystemGestureExclusionListener#onSystemGestureExclusionChanged(int,android.graphics.Region,android.graphics.Region)
unsafe extern "C" fn changed<T: GestureExclusionCallbacks>(
    data: *const c_void, display: i32, excluded: *const Reference, unrestricted: *const Reference,
) -> *mut c_void {
    invoke(|| {
        let excluded = unsafe { excluded.as_ref().map(|region| Region::from_borrowed_reference(region)) };
        let unrestricted = unsafe { unrestricted.as_ref().map(|region| Region::from_borrowed_reference(region)) };
        unsafe { &*data.cast::<T>() }.on_changed(display, excluded.as_ref(), unrestricted.as_ref())
    })
}

fn complete(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(value)})}
}
extern "C" {
    fn native_gesture_exclusion_listener_new(input:*const Declaration,output:*mut Reference)->*mut c_void;
    fn native_wm_register_gesture_exclusion(listener:*const Reference,display:i32,remote:*mut bool)->*mut c_void;
    fn native_wm_unregister_gesture_exclusion(listener:*const Reference,display:i32,remote:*mut bool)->*mut c_void;
}
