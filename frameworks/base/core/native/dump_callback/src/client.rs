// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Android API SDK for the original hidden IDumpCallback.Stub constructor.
//! The resulting Reference is Frame's SAME opaque logical Binder holder. Native
//! peer materialization, Stub wire dispatch and weak cache never live here.
#[path = "abi.rs"]
mod abi;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};

/// Actual anonymous subclass's finite original override and inward outer root.
pub trait DumpCallbackOverride: Send + Sync + 'static {
    /// Acquires an independent complete source for this same captured owner.
    fn root(&self) -> Result<Reference, CallbackFailure>;
    /// Original override on the same nullable canonical descriptor API object.
    fn on_dump(&self, descriptor: Option<&Reference>) -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
/// Same Framework logical Binder holder of the original anonymous Stub.
pub struct DumpCallback(native_binder_constructor_sdk::LogicalBinder);
impl DumpCallback {
    /// # Safety
    /// The original capture is inward/weak; root acquires its same complete
    /// outer object. code is an independent image-only lease, not that outer
    /// object or its business ClassStatics. The payload must not own this
    /// returned holder, whose native peer deliberately remains only weak.
    pub unsafe fn new<T: DumpCallbackOverride>(same: Arc<T>,  declaring_name: &'static str) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_idump_callback_sdk_new(input: *const abi::Override,
            output: *mut Reference) -> *mut c_void; }
        // API: C:android.window.IDumpCallback.Stub#<init>()
        unsafe extern "C" fn retain<T>(data: *const c_void) { Arc::increment_strong_count(data.cast::<T>()); }
        // API: C:android.window.IDumpCallback.Stub#<init>()
        unsafe extern "C" fn release<T>(data: *const c_void) { drop(Arc::from_raw(data.cast::<T>())); }
        // API: C:android.window.IDumpCallback.Stub#<init>()
        unsafe extern "C" fn root<T: DumpCallbackOverride>(data: *const c_void, out: *mut Reference) -> *mut c_void {
            match (*data.cast::<T>()).root() {
                Ok(source) => { out.write(source); std::ptr::null_mut() }, Err(failure) => failure.into_owned_handle(),
            }
        }
        // API: M:android.window.IDumpCallback#onDump(android.os.ParcelFileDescriptor)
        unsafe extern "C" fn on_dump<T: DumpCallbackOverride>(data: *const c_void, descriptor: *const Reference) -> *mut c_void {
            (*data.cast::<T>()).on_dump(descriptor.as_ref()).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let input = abi::Override { object: unsafe { Reference::from_raw_parts(Arc::into_raw(same).cast(), retain::<T>, release::<T>) },
             class_name: declaring_name.as_ptr(), class_name_length: declaring_name.len(),
            root: root::<T>, on_dump: on_dump::<T> };
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_idump_callback_sdk_new(&input, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { native_binder_constructor_sdk::LogicalBinder::from_owned_reference(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Frame constructor-issued canonical logical holder, never an APP pointer.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
