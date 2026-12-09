// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TimeZone.getDefaultRef/getDefault/setDefault under the original class monitor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Error, Zone, CLASS_MONITOR};
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_io_utils::{read_file_string, FileStringError};
#[cfg(not(native_framework_libcore))]
use native_io_utils_abi::FileString;
use crate::native_runtime_hooks_abi as hooks;
use native_time_zone_abi::{Failure, View};
use std::{ffi::c_void, ptr, sync::Arc};
struct SupplierError(Failure);
impl Drop for SupplierError {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy {
            unsafe { destroy(self.0.payload) }
        }
    }
}
enum DefaultError {
    Zone(Error),
    Supplier(SupplierError),
    #[cfg(native_framework_libcore)]
    File(FileStringError),
    #[cfg(not(native_framework_libcore))]
    File(FileString),
    Allocation,
}

/// The original default-zone factory failure and its retained cause.
#[cfg(native_icu_date_core)]
pub struct DefaultFailure(DefaultError);

// The failed outcome only retains immutable database, supplier and file error leases.
// Their resident cleanup is the same cross-thread release as the SDK default outcome.
#[cfg(native_icu_date_core)]
unsafe impl Send for DefaultFailure {}
#[cfg(native_icu_date_core)]
unsafe impl Sync for DefaultFailure {}

#[cfg(native_icu_date_core)]
impl DefaultFailure {
    fn code_and_detail(&self) -> (i32, i32) {
        match &self.0 {
            DefaultError::Zone(cause) => (1, cause.code),
            DefaultError::Supplier(_) => (2, 0),
            DefaultError::File(_) => (3, 0),
            DefaultError::Allocation => (4, 0),
        }
    }
}

#[cfg(native_icu_date_core)]
impl std::fmt::Debug for DefaultFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (code, detail) = self.code_and_detail();
        output.debug_struct("TimeZoneDefaultError").field("code", &code).field("detail", &detail).finish()
    }
}

#[cfg(native_icu_date_core)]
impl std::fmt::Display for DefaultFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (code, detail) = self.code_and_detail();
        write!(output, "TimeZone.getDefault failure {code}/{detail}")
    }
}

#[cfg(native_icu_date_core)]
impl std::error::Error for DefaultFailure {}
struct Outcome {
    zone: Option<Arc<Zone>>,
    error: Option<DefaultError>,
}
unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) {
    let result = &mut *context.cast::<Result<Option<Vec<u16>>, ()>>();
    if text.is_null() {
        *result = Ok(None);
        return;
    }
    let mut value = Vec::new();
    if value.try_reserve(length).is_err() {
        *result = Err(());
        return;
    }
    value.extend_from_slice(std::slice::from_raw_parts(text, length));
    *result = Ok(Some(value));
}
fn default_ref() -> Result<Arc<Zone>, DefaultError> {
    let monitor = CLASS_MONITOR.lock();
    if let Some(zone) = monitor.borrow().as_ref() {
        return Ok(zone.clone());
    }
    let supplier = hooks_acquire();
    let mut name = None;
    if !supplier.is_null() {
        let mut result: Result<Option<Vec<u16>>, ()> = Ok(None);
        let failure = unsafe {
            hooks::native_runtime_hooks_supplier_get(
                supplier,
                (&mut result as *mut Result<Option<Vec<u16>>, ()>).cast(),
                receive,
            )
        };
        unsafe {
            hooks::native_runtime_hooks_supplier_release(supplier);
        }
        if !failure.payload.is_null() {
            return Err(DefaultError::Supplier(SupplierError(failure)));
        }
        name = result.map_err(|()| DefaultError::Allocation)?;
        if let Some(value) = name.as_mut() {
            // String.trim: <= U+0020 only; do not trim the later file fallback.
            let start = value.iter().position(|c| *c > 32).unwrap_or(value.len());
            let end = value.iter().rposition(|c| *c > 32).map_or(start, |p| p + 1);
            *value = value[start..end].to_vec();
        }
    }
    let file;
    let zone_name = if name.as_ref().map_or(true, |s| s.is_empty()) {
        let path = "/etc/timezone".to_utf16_vec();
        #[cfg(native_framework_libcore)]
        {
            match read_file_string(&path) {
                Ok(text) => {
                    file = text;
                    file.as_slice()
                }
                Err(error) if error.is_io_error() => &[71, 77, 84],
                Err(error) => return Err(DefaultError::File(error)),
            }
        }
        #[cfg(not(native_framework_libcore))]
        {
            file = FileString::read(&path);
            match file.text() {
                Some(text) => text,
                None if file.is_io_error() => &[71, 77, 84],
                None => return Err(DefaultError::File(file)),
            }
        }
    } else {
        name.as_ref().unwrap().as_slice()
    };
    let zone = Arc::new(Zone::get(zone_name).map_err(DefaultError::Zone)?);
    *monitor.borrow_mut() = Some(zone.clone());
    Ok(zone)
}
fn hooks_acquire() -> *const c_void {
    unsafe { hooks::native_runtime_hooks_supplier_acquire() }
}

fn owned_default() -> Result<Arc<Zone>, DefaultError> {
    default_ref().map(|zone| Arc::new((*zone).clone()))
}

#[cfg(native_icu_date_core)]
pub(super) fn get_default() -> Result<super::TimeZone, DefaultFailure> {
    owned_default().map(super::TimeZone).map_err(DefaultFailure)
}
/// Original getDefault clones only after getDefaultRef has released its monitor.
#[no_mangle]
pub extern "C" fn native_time_zone_default() -> *mut c_void {
    let result = owned_default();
    let (zone, error) = match result {
        Ok(z) => (Some(z), None),
        Err(e) => (None, Some(e)),
    };
    Box::into_raw(Box::new(Outcome { zone, error })).cast()
}
/// Original getDefaultRef: retain the cached object itself, not getDefault's defensive clone.
#[no_mangle]
pub extern "C" fn native_time_zone_default_ref() -> *mut c_void {
    let (zone, error) = match default_ref() {
        Ok(zone) => (Some(zone), None),
        Err(error) => (None, Some(error)),
    };
    Box::into_raw(Box::new(Outcome { zone, error })).cast()
}
/// Borrows a query handle, or null. Original Android getSecurityManager always returns null.
/// # Safety
/// zone is null or a live TimeZone query reference retained throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_set_default(zone: *const c_void) {
    set_default(zone.cast::<Zone>().as_ref());
}

/// Original TimeZone.setDefault(null), including ICU invalidation under the class monitor.
pub fn clear_default() {
    set_default(None);
}

fn set_default(zone: Option<&Zone>) {
    let monitor = CLASS_MONITOR.lock();
    *monitor.borrow_mut() = zone.map(|zone| Arc::new(zone.clone()));
    unsafe { native_extended_time_zone_abi::native_extended_time_zone_clear_default(); }
}
/// Owns the original class monitor until same-thread exit.
#[no_mangle]
pub extern "C" fn native_time_zone_monitor_enter() -> *mut c_void {
    Box::into_raw(Box::new(CLASS_MONITOR.lock())).cast()
}
/// # Safety
/// guard is live from enter and is released on the acquiring thread.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_monitor_exit(guard: *mut c_void) {
    type Guard = parking_lot::ReentrantMutexGuard<'static, std::cell::RefCell<Option<Arc<Zone>>>>;
    drop(Box::from_raw(guard.cast::<Guard>()));
}
/// # Safety
/// result is live; output is writable. All returned pointers borrow result.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_default_view(result: *const c_void, output: *mut View) {
    let r = &*result.cast::<Outcome>();
    let mut v = View {
        code: 0,
        detail: 0,
        zone: r
            .zone
            .as_ref()
            .map_or(ptr::null(), |z| Arc::as_ptr(z).cast()),
        supplier: ptr::null(),
        file: ptr::null(),
        message: "".as_ptr(),
        message_length: 0,
    };
    match &r.error {
        None => {}
        Some(DefaultError::Zone(e)) => {
            v.code = 1;
            v.detail = e.code;
            v.message = e.message.as_ptr();
            v.message_length = e.message.len();
        }
        Some(DefaultError::Supplier(e)) => {
            v.code = 2;
            v.supplier = &e.0;
        }
        Some(DefaultError::File(e)) => {
            v.code = 3;
            #[cfg(native_framework_libcore)]
            { v.file = e.view(); }
            #[cfg(not(native_framework_libcore))]
            { v.file = e.error().unwrap(); }
        }
        Some(DefaultError::Allocation) => v.code = 4,
    }
    *output = v;
}
/// # Safety
/// result is live; transfers its successful query reference.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_default_take(result: *mut c_void) -> *const c_void {
    (*result.cast::<Outcome>())
        .zone
        .take()
        .map_or(ptr::null(), |z| Arc::into_raw(z).cast())
}
/// # Safety
/// Result is live; a returned original ZoneInfoDb failure must be released by that owner.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_default_take_zone_failure(
    result: *mut c_void,
) -> *const c_void {
    match &mut (*result.cast::<Outcome>()).error {
        Some(DefaultError::Zone(e)) => e
            .initialization
            .take()
            .map_or(ptr::null(), |f| f.into_raw()),
        _ => ptr::null(),
    }
}
/// # Safety
/// Release a live result once, after inspecting its borrowed failure metadata.
#[no_mangle]
pub unsafe extern "C" fn native_time_zone_default_release(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Outcome>()));
}
