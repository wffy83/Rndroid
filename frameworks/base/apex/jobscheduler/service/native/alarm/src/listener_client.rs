// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical opaque OnAlarmListener SDK object; its Binder/map state stays in the platform producer.
use binder::unstable_api::{AIBinder, AsNative};
use binder::{SpIBinder, StatusCode};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, ptr::NonNull, sync::Arc};

#[repr(C)]
struct ListenerCallbackAbi {
    context: *mut c_void,
    invoke: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
    retain_owner: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    release_owner: Option<unsafe extern "C" fn(*mut c_void)>,
}
extern "C" {
    fn native_alarm_listener_object_create(callback: ListenerCallbackAbi) -> *mut c_void;
    fn native_alarm_listener_object_clone(listener: *const c_void) -> *mut c_void;
    fn native_alarm_listener_object_release(listener: *mut c_void);
    fn native_alarm_listener_wrapper_prepare(
        listener: *const c_void,
        service: *mut AIBinder,
        handler: *const c_void,
        output: *mut *mut AIBinder,
    ) -> *mut c_void;
}

/// Original OnAlarmListener identity; all clones retain one shared-owner object.
/// The producer callback runs on the Handler chosen by set, not on the Binder thread.
pub struct OnAlarmListener(NonNull<c_void>);
unsafe impl Send for OnAlarmListener {}
unsafe impl Sync for OnAlarmListener {}
impl Clone for OnAlarmListener {
    fn clone(&self) -> Self {
        Self(
            NonNull::new(unsafe { native_alarm_listener_object_clone(self.0.as_ptr()) })
                .expect("owned Alarm listener clone"),
        )
    }
}
impl Drop for OnAlarmListener {
    fn drop(&mut self) {
        unsafe {
            native_alarm_listener_object_release(self.0.as_ptr());
        }
    }
}
impl OnAlarmListener {
    /// Borrows the same original object for an Android manager API.
    pub fn as_native_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Retains a borrowed listener by the existing producer clone operation.
    /// # Safety
    /// Handle must identify a live original listener; the returned pointer may differ.
    pub unsafe fn from_borrowed_handle(handle: *const c_void) -> Self {
        Self(NonNull::new(native_alarm_listener_object_clone(handle)).expect("original listener clone"))
    }
    /// Creates the callback object only; wrapper creation is lazy at the first set.
    pub fn new<F>(callback: F) -> Self
    where
        F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
    {
        unsafe extern "C" fn invoke<F>(context: *mut c_void) -> *mut c_void
        where
            F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
        {
            match (*context.cast::<F>())() {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        unsafe extern "C" fn destroy<F>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<F>()));
        }
        let callback = ListenerCallbackAbi {
            context: Box::into_raw(Box::new(callback)).cast(),
            invoke: invoke::<F>,
            destroy: destroy::<F>,
            retain_owner: None,
            release_owner: None,
        };
        Self(
            NonNull::new(unsafe { native_alarm_listener_object_create(callback) })
                .expect("owned Alarm listener object"),
        )
    }

    /// A listener stored on its own Native owner must not create an uncollectable Arc cycle.
    /// The wrapper acquires the actual owner at set and retains it through registration and
    /// queued callbacks; the owner's self-field is non-owning. Call set while holding owner.
    pub fn for_owner<T, F>(owner: &Arc<T>, callback: F) -> Self
    where
        T: Send + Sync + 'static,
        F: Fn(Arc<T>) -> Result<(), CallbackFailure> + Send + Sync + 'static,
    {
        struct Bound<T, F> {
            owner: std::sync::Weak<T>,
            callback: F,
        }
        unsafe extern "C" fn invoke<T, F>(context: *mut c_void) -> *mut c_void
        where
            T: Send + Sync + 'static,
            F: Fn(Arc<T>) -> Result<(), CallbackFailure> + Send + Sync + 'static,
        {
            let bound = &*context.cast::<Bound<T, F>>();
            let owner = bound
                .owner
                .upgrade()
                .expect("wrapper retains callback owner");
            match (bound.callback)(owner) {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        unsafe extern "C" fn retain<T, F>(context: *mut c_void) -> *mut c_void {
            (*context.cast::<Bound<T, F>>())
                .owner
                .upgrade()
                .map_or(std::ptr::null_mut(), |owner| {
                    Box::into_raw(Box::new(owner)).cast()
                })
        }
        unsafe extern "C" fn release<T>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Arc<T>>()));
        }
        unsafe extern "C" fn destroy<T, F>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Bound<T, F>>()));
        }
        let bound = Bound {
            owner: Arc::downgrade(owner),
            callback,
        };
        let callback = ListenerCallbackAbi {
            context: Box::into_raw(Box::new(bound)).cast(),
            invoke: invoke::<T, F>,
            destroy: destroy::<T, F>,
            retain_owner: Some(retain::<T, F>),
            release_owner: Some(release::<T>),
        };
        Self(
            NonNull::new(unsafe { native_alarm_listener_object_create(callback) })
                .expect("owned Alarm listener object"),
        )
    }
    /// Original SDK listener-to-wrapper edge on the selected service and Handler.
    pub fn prepare(&self, service: &SpIBinder, handler: Handler) -> binder::Result<SpIBinder> {
        let mut output = std::ptr::null_mut();
        let error = unsafe {
            native_alarm_listener_wrapper_prepare(
                self.0.as_ptr(),
                service.as_native().cast_mut(),
                handler.into_owned_native_handle(),
                &mut output,
            )
        };
        if !error.is_null() {
            return Err(native_binder_failure_sdk::callback_failure_to_status(
                unsafe { CallbackFailure::from_owned_handle(error) },
            ));
        }
        unsafe { binder::unstable_api::new_spibinder(output) }
            .ok_or_else(|| StatusCode::NO_MEMORY.into())
    }
}
