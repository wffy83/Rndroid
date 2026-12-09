// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public ULocale SDK over the original shared ICU owner and its existing result contract.
use native_icu_ulocale_abi as abi;
use native_handler_failure_client::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};

struct Outcome(NonNull<c_void>);
unsafe impl Send for Outcome {}
unsafe impl Sync for Outcome {}
impl Outcome {
    fn view(&self) -> abi::View {
        let mut value = MaybeUninit::uninit();
        unsafe { abi::native_icu_ulocale_view(self.0.as_ptr(), value.as_mut_ptr()); value.assume_init() }
    }
    fn failure(self) -> CallbackFailure {
        let view = self.view();
        let readout = if view.code == 100 && !view.source.is_null() {
            let original = unsafe { &*view.source.cast::<native_block_guard_abi::Failure>() };
            unsafe { original.readout.cast::<native_throwable_print_abi::BorrowedException>()
                .as_ref().copied() }.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE)
        } else { native_throwable_print_abi::BorrowedException::UNAVAILABLE };
        // The carrier owns the exact producer outcome; original Throwable and cleanup
        // remain alive through description, catch, printing and final release.
        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(release_failure), describe: Some(describe_failure) },
            thread_death: readout.operations.thread_death, print_stack: Some(print_failure), readout,
        }) }
    }
}
impl Drop for Outcome {
    fn drop(&mut self) {
        // Selected forLocale/addLikelySubtags use the Native immutable Locale/cache
        // and shared ICU4C data path, not the withdrawn resource-reader cleanup chain.
        assert!(unsafe { abi::native_icu_ulocale_result_release(self.0.as_ptr()) });
    }
}
// API: M:android.icu.util.ULocale#forLocale(java.util.Locale), M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
unsafe extern "C" fn release_failure(value: *mut c_void) { drop(Box::from_raw(value.cast::<Outcome>())); }
// API: M:android.icu.util.ULocale#forLocale(java.util.Locale), M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
unsafe extern "C" fn describe_failure(value: *const c_void, context: *mut c_void,
    receive: native_thread_abi::Text) {
    let view = (&*value.cast::<Outcome>()).view();
    if view.code == 100 && !view.source.is_null() {
        let original = &*view.source.cast::<native_block_guard_abi::Failure>();
        if let Some(describe) = original.describe { describe(original.payload, context, receive); return; }
    }
    let message = format!("ULocale conversion failure {}/{}", view.code, view.detail);
    receive(context, message.as_ptr(), message.len());
}
// API: M:android.icu.util.ULocale#forLocale(java.util.Locale), M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
unsafe extern "C" fn print_failure(value: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    let view = (&*value.cast::<Outcome>()).view();
    if view.code == 100 && !view.source.is_null() {
        let original = &*view.source.cast::<native_block_guard_abi::Failure>();
        if let Some(readout) = original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref() {
            if let Some(print) = readout.operations.print_stack { return print(readout.context, target); }
        }
    }
    native_thread_abi::OutputResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
}

/// Same immutable ULocale object retained from the original shared owner's cache.
pub struct ULocale { object: NonNull<c_void>, script: Vec<u16> }
unsafe impl Send for ULocale {}
unsafe impl Sync for ULocale {}
impl ULocale {
    unsafe fn from_outcome(value: *mut c_void) -> Result<Self, CallbackFailure> {
        let outcome = Outcome(NonNull::new(value).expect("ULocale returns one owned outcome"));
        let view = outcome.view();
        if view.code != 0 { return Err(outcome.failure()); }
        let mut script = Vec::new();
        script.try_reserve_exact(view.script.length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        if view.script.length != 0 {
            script.extend_from_slice(std::slice::from_raw_parts(view.script.data, view.script.length));
        }
        let object = NonNull::new(abi::native_icu_ulocale_result_object(value).cast_mut())
            .expect("successful ULocale object outcome");
        Ok(Self { object, script })
    }
    /// Original ULocale.forLocale retaining the original cache's object, without a tag round trip.
    pub fn for_locale(locale: &native_locale_client::LocaleValue) -> Result<Self, CallbackFailure> {
        unsafe { Self::from_outcome(abi::native_icu_ulocale_for_locale(locale.as_raw())) }
    }
    /// Original ULocale.addLikelySubtags using the existing paired shared ICU4C implementation.
    pub fn add_likely_subtags(&self) -> Result<Self, CallbackFailure> {
        unsafe { Self::from_outcome(abi::native_icu_ulocale_add_likely_subtags(self.object.as_ptr())) }
    }
    /// Original ULocale.getScript, preserving UTF-16 units and an actual empty script.
    pub fn script(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut value = Vec::new();
        value.try_reserve_exact(self.script.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        value.extend_from_slice(&self.script);
        Ok(value)
    }
}
impl Drop for ULocale {
    fn drop(&mut self) { unsafe { abi::native_icu_ulocale_object_release(self.object.as_ptr()); } }
}
