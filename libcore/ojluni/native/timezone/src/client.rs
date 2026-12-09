// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless access to the original java.util.TimeZone owner. No default/cache copies.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

pub use native_zone_info_data_client::Error;
pub use native_zone_info_data_client::InitializationFailure;
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Arc,
};
type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);
#[repr(C)]
#[derive(Default)]
struct ZoneState {
    raw_offset: i32,
    dst_savings: i32,
    use_dst: i32,
}
extern "C" {
    fn native_time_zone_acquire(
        id: *const u16,
        length: usize,
        output: *mut *const c_void,
        context: *mut c_void,
        error: Text,
        failure: *mut *const c_void,
    ) -> i32;
    fn native_time_zone_release(zone: *const c_void);
    fn native_time_zone_id(zone: *const c_void, context: *mut c_void, value: Text);
    fn native_time_zone_set_default(zone: *const c_void);
    fn native_time_zone_state(zone: *const c_void, output: *mut ZoneState);
    fn native_time_zone_offsets(zone: *const c_void, millis: i64,
        output: *mut native_zone_info_data_client::Offsets);
}
struct DefaultOutcome {
    raw: NonNull<c_void>,
    // Captured exactly once, before this outcome is shared. No clone mutates the
    // original owner outcome to take a cause concurrently with another reader.
    initialization: Option<InitializationFailure>,
}
// After the one-time failure transfer, the original TimeZone outcome is immutable. Its
// ZoneInfo/IoUtils/BlockGuard error leases explicitly support shared diagnostics and final
// destruction on another thread, as an original Throwable reference does.
unsafe impl Send for DefaultOutcome {}
unsafe impl Sync for DefaultOutcome {}
impl Drop for DefaultOutcome {
    fn drop(&mut self) {
        unsafe { native_time_zone_abi::native_time_zone_default_release(self.raw.as_ptr()); }
    }
}
/// Retains the original TimeZone.getDefault failure outcome and its nested owner leases.
#[derive(Clone)]
pub struct DefaultError(Arc<DefaultOutcome>);
impl DefaultError {
    /// Borrowed original error category and nested supplier/file metadata; the error must
    /// outlive any use of pointers in the returned view.
    pub fn view(&self) -> native_time_zone_abi::View {
        let mut view = std::mem::MaybeUninit::uninit();
        unsafe { native_time_zone_abi::native_time_zone_default_view(self.0.raw.as_ptr(),
            view.as_mut_ptr()); view.assume_init() }
    }

    fn original(&self) -> Option<&native_block_guard_abi::Failure> {
        let view = self.view();
        if view.code == 1 {
            return self.0.initialization.as_ref().and_then(|failure| failure.view().1);
        }
        let original = if view.code == 2 { view.supplier }
            else if view.code == 3 && !view.file.is_null() { unsafe { (*view.file).policy } }
            else { std::ptr::null() };
        // The same retained outcome owns the supplier/file failure and its metadata.
        unsafe { original.as_ref() }
    }

    /// Carries this exact default-lookup failure and any producer-issued Throwable.
    /// Unknown Native failures stay opaque; neither class nor cause is guessed from codes.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        use native_handler_runtime::CallbackFailure;
        if self.view().code == 4 { return native_throwable_sdk::out_of_memory_failure(); }
        let readout = self.original().and_then(|original| unsafe {
            original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
        });
        let Some(readout) = readout.filter(|readout| !readout.context.is_null()) else {
            return CallbackFailure::new(self);
        };
        // API: M:java.util.TimeZone#getDefault()
        unsafe extern "C" fn release(payload: *mut c_void) {
            drop(Box::from_raw(payload.cast::<DefaultError>()));
        }
        // API: M:java.util.TimeZone#getDefault()
        unsafe extern "C" fn describe(payload: *const c_void, output: *mut c_void,
            text: native_thread_abi::Text) {
            let error = &*payload.cast::<DefaultError>();
            if let Some(original) = error.original() {
                if let Some(describe) = original.describe {
                    describe(original.payload, output, text);
                    return;
                }
            }
            let message = error.to_string();
            text(output, message.as_ptr(), message.len());
        }
        // SAFETY: the payload retains the SAME immutable outcome/ZoneInfo cause,
        // including readout context and destructor code, until its final release.
        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(release), describe: Some(describe),
            }, thread_death: readout.operations.thread_death,
            print_stack: readout.operations.print_stack, readout,
        }) }
    }
}
impl std::fmt::Debug for DefaultError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let view = self.view();
        out.debug_struct("TimeZoneDefaultError")
            .field("code", &view.code).field("detail", &view.detail).finish()
    }
}
impl std::fmt::Display for DefaultError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let view = self.view();
        write!(out, "TimeZone.getDefault failure {}/{}", view.code, view.detail)
    }
}
impl std::error::Error for DefaultError {}
unsafe extern "C" fn copy(context: *mut c_void, text: *const u8, length: usize) {
    *context.cast::<String>() = std::str::from_utf8(std::slice::from_raw_parts(text, length))
        .expect("TimeZone owner UTF-8 contract")
        .to_owned();
}
/// One original TimeZone factory result; immutable queries cross the shared owner boundary.
pub struct TimeZone(NonNull<c_void>);
// The queried owner object contains immutable state and shared immutable database records.
unsafe impl Send for TimeZone {}
unsafe impl Sync for TimeZone {}
impl TimeZone {
    /// Original getOffset(long), using this original TimeZone's instant query.
    pub fn offset(&self, millis: i64) -> i32 {
        let mut out = native_zone_info_data_client::Offsets::default();
        unsafe { native_time_zone_offsets(self.0.as_ptr(), millis, &mut out); }
        out.total
    }
    /// Original inDaylightTime(Date). DST membership is not inferred from dst != 0.
    pub fn in_daylight_time(&self, millis: i64) -> bool {
        let mut out = native_zone_info_data_client::Offsets::default();
        unsafe { native_time_zone_offsets(self.0.as_ptr(), millis, &mut out); }
        out.is_daylight != 0
    }
    /// Adopts one reference retained by an original Calendar/TimeZone owner getter.
    /// # Safety
    /// `raw` is a non-null retained TimeZone owner handle, not a borrowed pointer.
    pub unsafe fn from_retained_raw(raw: *const c_void) -> Self {
        Self(NonNull::new(raw.cast_mut()).expect("retained TimeZone owner handle"))
    }
    /// Transfers this owned lease to another original owner boundary without releasing it.
    pub fn into_raw(self) -> *const c_void {
        let raw = self.0.as_ptr();
        std::mem::forget(self);
        raw
    }
    /// Borrows the shared owner's opaque reference for a synchronous native constructor.
    /// The receiving owner must retain it if it outlives this client value.
    pub fn as_raw(&self) -> *const c_void { self.0.as_ptr() }
    /// TimeZone.getDefault's defensive clone, obtained after the original class-monitor
    /// lookup. A failing outcome remains owner-held in DefaultError, not flattened to text.
    pub fn get_default() -> Result<Self, DefaultError> {
        let result = NonNull::new(unsafe { native_time_zone_abi::native_time_zone_default() })
            .expect("TimeZone default outcome");
        let mut view = std::mem::MaybeUninit::uninit();
        unsafe { native_time_zone_abi::native_time_zone_default_view(result.as_ptr(),
            view.as_mut_ptr()); }
        if unsafe { view.assume_init() }.code != 0 {
            // The default result is not shared yet; transfer its optional ZoneInfo
            // cause once and keep it in the same error retention capsule.
            let initialization = unsafe { InitializationFailure::from_raw(
                native_time_zone_abi::native_time_zone_default_take_zone_failure(result.as_ptr())) };
            return Err(DefaultError(Arc::new(DefaultOutcome { raw: result, initialization })));
        }
        let zone = unsafe { native_time_zone_abi::native_time_zone_default_take(result.as_ptr()) };
        unsafe { native_time_zone_abi::native_time_zone_default_release(result.as_ptr()); }
        Ok(Self(NonNull::new(zone.cast_mut()).expect("successful TimeZone default")))
    }
    /// Original TimeZone.observesDaylightTime: useDaylightTime or daylight at a fresh
    /// System.currentTimeMillis sample. Both facts are queried on the same retained zone.
    pub fn observes_daylight_time(&self) -> bool {
        let mut state = ZoneState::default();
        unsafe { native_time_zone_state(self.0.as_ptr(), &mut state); }
        if state.use_dst != 0 { return true; }
        let now = native_system_time::current_time_millis();
        let mut offsets = native_zone_info_data_client::Offsets::default();
        unsafe { native_time_zone_offsets(self.0.as_ptr(), now, &mut offsets); }
        offsets.is_daylight != 0
    }
    /// Original explicit-ID factory. Unknown ID falls back to GMT; real failures do not.
    pub fn get(id: &[u16]) -> Result<Self, Error> {
        let mut zone = ptr::null();
        let mut cause = ptr::null();
        let mut message = String::new();
        let code = unsafe {
            native_time_zone_acquire(
                id.as_ptr(),
                id.len(),
                &mut zone,
                (&mut message as *mut String).cast(),
                copy,
                &mut cause,
            )
        };
        let initialization = unsafe { InitializationFailure::from_raw(cause) };
        if code != 1 {
            return Err(Error {
                code,
                message,
                initialization,
            });
        }
        Ok(Self(
            NonNull::new(zone.cast_mut()).expect("TimeZone factory success"),
        ))
    }
    /// Original getID, including canonical custom spelling or the GMT fallback.
    pub fn id(&self) -> String {
        let mut id = String::new();
        unsafe {
            native_time_zone_id(self.0.as_ptr(), (&mut id as *mut String).cast(), copy);
        }
        id
    }
}
impl Drop for TimeZone {
    fn drop(&mut self) {
        unsafe {
            native_time_zone_release(self.0.as_ptr());
        }
    }
}
/// TimeZone.setDefault(null), including original ExtendedTimeZone/ICU invalidation.
pub fn clear_default() {
    unsafe {
        native_time_zone_set_default(ptr::null());
    }
}

/// Transfers a TimeZone explicit-ID failure with its actual ZoneInfo initialization cause.
/// No diagnostic code/string is used to assign a Java class to an unknown Native failure.
pub fn into_callback_failure(error: Error) -> native_handler_runtime::CallbackFailure {
    use native_handler_runtime::CallbackFailure;
    let original = error.initialization.as_ref().and_then(|cause| cause.view().1);
    let readout = original.and_then(|original| unsafe {
        original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
    });
    let Some(readout) = readout.filter(|readout| !readout.context.is_null()) else {
        return CallbackFailure::new(error);
    };
    // API: M:java.util.TimeZone#getTimeZone(String)
    unsafe extern "C" fn release(payload: *mut c_void) { drop(Box::from_raw(payload.cast::<Error>())); }
    // API: M:java.util.TimeZone#getTimeZone(String)
    unsafe extern "C" fn describe(payload: *const c_void, output: *mut c_void,
        text: native_thread_abi::Text) {
        let error = &*payload.cast::<Error>();
        if let Some(original) = error.initialization.as_ref().and_then(|cause| cause.view().1) {
            if let Some(describe) = original.describe { describe(original.payload, output, text); return; }
        }
        let message = error.to_string(); text(output, message.as_ptr(), message.len());
    }
    // SAFETY: Error owns the same immutable initialization outcome through the final
    // release; no borrowed readout or destructor can outlive that original owner lease.
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(release), describe: Some(describe) },
        thread_death: readout.operations.thread_death,
        print_stack: readout.operations.print_stack, readout,
    }) }
}
