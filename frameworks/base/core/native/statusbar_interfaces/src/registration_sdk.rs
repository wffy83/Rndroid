// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original registration API SDK entry. In-platform Rust owners call the typed
//! service directly; this C boundary is only the APP SDK projection.
use binder::SpIBinder;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

unsafe fn borrowed_binder(value: *mut c_void) -> Option<SpIBinder> {
    use binder::unstable_api::{new_spibinder, AIBinder};

    extern "C" { fn AIBinder_incStrong(value: *mut AIBinder); }
    let value = value.cast::<AIBinder>();
    if !value.is_null() { AIBinder_incStrong(value); }
    new_spibinder(value)
}

/// Calls the actual IStatusBarService with the actual nullable IStatusBar.
/// # Safety
/// Both nullable AIBinder arguments are borrowed through RETURN; output/present
/// are writable. A successful nonnull result transfers one original record reference.
// API: M:com.android.internal.statusbar.IStatusBarService#registerStatusBar(com.android.internal.statusbar.IStatusBar)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_service_register(service: *mut c_void, callbacks: *mut c_void,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| {
        let service = borrowed_binder(service).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = crate::native_statusbar_interfaces::service::from_binder(service)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let callbacks = borrowed_binder(callbacks).map(crate::native_statusbar_interfaces::status_bar::from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let result = service.register_status_bar(callbacks).map_err(|failure| failure.original)?;
        present.write(result.is_some());
        if let Some(result) = result { output.write(Arc::new(result).as_reference()); }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original IStatusBarService.disable on the same local or remote receiver.
/// # Safety
/// Binder/string loans live through RETURN. Nonzero length means an aligned
/// readable UTF-16 span. Failure transfers the original owned completion.
// API: M:com.android.internal.statusbar.IStatusBarService#disable(int,android.os.IBinder,String)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_service_disable(service: *mut c_void, what: i32,
    token: *mut c_void, package: *const u16, length: usize, present: bool) -> *mut c_void {
    let result = (|| {
        let service = borrowed_binder(service).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = crate::native_statusbar_interfaces::service::from_binder(service)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let token = borrowed_binder(token);
        let package = if !present {
            None
        } else if length == 0 {
            Some(&[][..])
        } else {
            Some(std::slice::from_raw_parts(package, length))
        };
        service.disable_public(what, token.as_ref(), package, None, false)
            .map_err(|failure| failure.original)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
