// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputApplicationHandle immutable fields. WindowState and the input
//! transaction share the ActivityRecord's actual object and Binder token.

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_application_handle;

use binder::{SpIBinder, unstable_api::AsNative};
use std::{cell::UnsafeCell, ffi::{c_char, c_void}, ptr::NonNull, sync::{Arc, Weak}};

/// The original application input handle, not another application/process registry.
pub struct InputApplicationHandle {
    /// Original nullable Binder slot (the constructor performs no Java null check).
    pub token: Option<SpIBinder>,
    /// Original immutable UTF-16 name, including its nullable constructor state.
    pub name: Option<Vec<u16>>,
    /// Original immutable dispatch timeout in milliseconds.
    pub dispatching_timeout_millis: i64,
    // Original ptr slot: only the C++ owner's process-global gHandleMutex reads
    // or changes it. The cached native object refers weakly to this class.
    native_ptr: UnsafeCell<*mut c_void>,
}
// The original immutable fields are Send+Sync; all accesses to ptr are serialized
// by the same C++ gHandleMutex, not a second Rust lock or class registry.
unsafe impl Send for InputApplicationHandle {}
unsafe impl Sync for InputApplicationHandle {}
impl InputApplicationHandle {
    /// Retains this owner's actual class promoted by its existing C++ native handle.
    /// # Safety
    /// A non-null pointer must be the live Arc allocation supplied by SOURCE.promote,
    /// borrowed while that source's independent strong reference remains held. This
    /// is not an InputApplicationInfo snapshot or a pointer from another issuer.
    pub unsafe fn retain_native_class(class: *const c_void) -> Option<Arc<Self>> {
        if class.is_null() { return None; }
        Arc::increment_strong_count(class.cast::<Self>());
        Some(Arc::from_raw(class.cast::<Self>()))
    }
    /// Original constructor assigns the three arguments in token/name/timeout order.
    pub fn new(token: Option<SpIBinder>, name: Option<Vec<u16>>, timeout: i64) -> Self {
        Self { token, name, dispatching_timeout_millis: timeout,
            native_ptr: UnsafeCell::new(std::ptr::null_mut()) }
    }
    /// Original copy constructor allocates a new handle with the same immutable values.
    pub fn copy_of(source: &Self) -> Self {
        Self::new(source.token.clone(), source.name.clone(), source.dispatching_timeout_millis)
    }

    /// Original lazy getHandle, returning a shared_ptr copy of the same cached
    /// native allocation. This call does not update the application's Info.
    pub fn native_handle(self: &Arc<Self>) -> NativeInputApplicationHandle {
        let native = unsafe { native_input_application_handle_acquire(self.native_ptr.get(),
            Arc::as_ptr(self).cast(), &SOURCE) };
        NativeInputApplicationHandle {
            native: NonNull::new(native).expect("original nonnull native handle allocation"),
            _class: self.clone(),
        }
    }

    /// Original InputWindow JNI updateInfo then getInfo copy. Its return bool
    /// is deliberately ignored; null-token Info is still copied into the window.
    pub fn native_info(self: &Arc<Self>) -> NativeInputApplicationInfo {
        self.native_handle().snapshot()
    }
}

impl Drop for InputApplicationHandle {
    fn drop(&mut self) {
        // NativeDispose clears ptr before deleting its shared_ptr, under the
        // original global mutex. Dispatcher copies may keep the native object.
        unsafe { native_input_application_handle_dispose(self.native_ptr.get()) };
    }
}

/// A scoped original shared_ptr copy. The class root lasts through the final
/// native release; a Dispatcher-owned copy retains only the original weak class.
pub struct NativeInputApplicationHandle {
    native: NonNull<c_void>,
    _class: Arc<InputApplicationHandle>,
}
impl NativeInputApplicationHandle {
    /// Borrows the original shared_ptr box only until this lease is released.
    /// C++ consumers must copy that shared_ptr, not the Rust object or fields.
    pub fn as_native_handle(&self) -> *const c_void { self.native.as_ptr() }
    fn snapshot(&self) -> NativeInputApplicationInfo {
        let mut value = None;
        unsafe { native_input_application_handle_snapshot(self.native.as_ptr(),
            (&mut value as *mut Option<NativeInputApplicationInfo>).cast(), receive_info) };
        value.expect("original synchronous InputApplicationInfo copy")
    }
}
impl Drop for NativeInputApplicationHandle {
    fn drop(&mut self) {
        unsafe { native_input_application_handle_release(self.native.as_ptr()) };
    }
}

/// Original copied native mInfo fields, not a strong reference to the class.
#[derive(Clone)]
pub struct NativeInputApplicationInfo {
    /// Same native application Binder, copied from mInfo.
    pub token: Option<SpIBinder>,
    /// Actual native modified-UTF-8 name, including the original "<null>" fallback.
    pub name: Vec<u8>,
    /// Native mInfo's dispatch timeout in milliseconds.
    pub dispatching_timeout_millis: i64,
}

#[repr(C)]
struct NativeSource {
    make_weak: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    promote: unsafe extern "C" fn(*const c_void) -> *const c_void,
    release_strong: unsafe extern "C" fn(*const c_void),
    release_weak: unsafe extern "C" fn(*mut c_void),
    read: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u8, usize, bool, i64, *mut c_void)),
}
const SOURCE: NativeSource = NativeSource {
    make_weak, promote, release_strong, release_weak, read,
};
extern "C" {
    fn native_input_application_handle_acquire(slot: *mut *mut c_void,
        class: *const c_void, source: *const NativeSource) -> *mut c_void;
    fn native_input_application_handle_dispose(slot: *mut *mut c_void);
    fn native_input_application_handle_release(handle: *mut c_void);
    fn native_input_application_handle_snapshot(handle: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *mut c_void, *const u8, usize, i64));
}

// ABI-INTEROP: android_view_InputApplicationHandle_getHandle
unsafe extern "C" fn make_weak(class: *const c_void) -> *mut c_void {
    Arc::increment_strong_count(class.cast::<InputApplicationHandle>());
    let class = Arc::from_raw(class.cast::<InputApplicationHandle>());
    Box::into_raw(Box::new(Arc::downgrade(&class))).cast()
}
// ABI-INTEROP: NativeInputApplicationHandle::updateInfo
unsafe extern "C" fn promote(weak: *const c_void) -> *const c_void {
    (*weak.cast::<Weak<InputApplicationHandle>>()).upgrade()
        .map_or(std::ptr::null(), |class| Arc::into_raw(class).cast())
}
// ABI-INTEROP: NativeInputApplicationHandle::updateInfo
unsafe extern "C" fn release_strong(class: *const c_void) {
    drop(Arc::from_raw(class.cast::<InputApplicationHandle>()));
}
// ABI-INTEROP: NativeInputApplicationHandle::~NativeInputApplicationHandle
unsafe extern "C" fn release_weak(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<InputApplicationHandle>>()));
}
// ABI-INTEROP: NativeInputApplicationHandle::updateInfo
unsafe extern "C" fn read(class: *const c_void, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool, i64, *mut c_void)) {
    let class = &*class.cast::<InputApplicationHandle>();
    let name = class.name.as_deref().map(modified_utf8);
    receive(context, name.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        name.as_ref().map_or(0, Vec::len), name.is_some(), class.dispatching_timeout_millis,
        class.token.as_ref().map_or(std::ptr::null_mut(),
            |token| token.as_native().cast_mut().cast()));
}
// ABI-INTEROP: NativeInputApplicationHandle::updateInfo
unsafe extern "C" fn receive_info(context: *mut c_void, token: *mut c_void,
    name: *const u8, length: usize, timeout: i64) {
    let token = binder::unstable_api::new_spibinder(token.cast());
    let name = std::slice::from_raw_parts(name, length).to_vec();
    *context.cast::<Option<NativeInputApplicationInfo>>() = Some(NativeInputApplicationInfo {
        token, name, dispatching_timeout_millis: timeout,
    });
}
fn modified_utf8(value: &[u16]) -> Vec<u8> {
    extern "C" {
        fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
        fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    }
    let mut bytes = vec![0u8; unsafe {
        native_platform_string_encoded_length(value.as_ptr(), value.len()) } + 1];
    let used = unsafe {
        native_platform_string_encode(value.as_ptr(), value.len(), bytes.as_mut_ptr().cast()) };
    bytes.truncate(used);
    bytes
}
