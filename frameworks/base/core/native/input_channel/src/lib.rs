// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputChannel.java
// Copyright (C) 2010 The Android Open Source Project

//! The API-34 Framework InputChannel wrapper over one mature libinput endpoint. The original
//! monitor client is adopted once; InputEventReceiver retains the same C++ shared_ptr.

#[cfg(not(native_framework_libcore))]
extern crate self as native_framework_input_channel;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;
use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::Mutex;

/// Original NativeInputChannel's optional dispose callback and its process-lifetime
/// NativeInputManager context. No callback is copied by dup/copyTo/Parcel transport.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputChannelDisposeCallback {
    /// Borrows the same std::shared_ptr<InputChannel> only until this synchronous return.
    pub invoke: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    /// Original NativeInputManager, kept alive by its process-once service root.
    pub context: *mut c_void,
}

#[repr(C)]
struct NativeDupResult { owned_wrapper: *mut c_void, error_message: *mut c_char }
#[repr(C)]
struct NativePairResult { owned_server: *mut c_void, owned_client: *mut c_void, error_message: *mut c_char }
struct NativeErrorMessage(*mut c_char);
impl Drop for NativeErrorMessage {
    fn drop(&mut self) { unsafe { free(self.0.cast()); } }
}

extern "C" {
    // ABI-INTEROP: android_view_InputChannel_nativeOpenInputChannelPair
    fn native_framework_input_channel_open_pair(name: *const c_char) -> NativePairResult;
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    fn native_framework_input_channel_adopt(owned_channel: *mut c_void,
        dispose: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
        context: *mut c_void) -> *mut c_void;
    fn native_framework_input_channel_release(wrapper: *mut c_void);
    fn native_framework_input_channel_dispose(wrapper: *mut c_void);
    fn native_framework_input_channel_retain(wrapper: *mut c_void) -> *mut c_void;
    fn native_framework_input_channel_release_retained(retained: *mut c_void);
    fn native_framework_input_channel_write_parcel(
        wrapper: *mut c_void,
        borrowed_parcel: *mut c_void,
        return_value: bool,
    );
    fn native_framework_input_channel_read_parcel(borrowed_parcel: *mut c_void) -> *mut c_void;
    fn native_framework_input_channel_dup(wrapper: *mut c_void) -> NativeDupResult;
    fn native_framework_input_channel_get_token(wrapper: *mut c_void) -> *mut c_void;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn free(allocation: *mut c_void);
}

/// One Framework InputChannel object holding the Dispatcher-created client endpoint.
pub struct InputChannel(Mutex<Option<NonNull<c_void>>>);
// The C++ wrapper synchronizes access to its shared_ptr; the mature InputChannel itself is
// shared with the receiver exactly as in the original JNI implementation.
unsafe impl Send for InputChannel {}
unsafe impl Sync for InputChannel {}

impl InputChannel {
    /// Original openInputChannelPair over the mature libinput pair constructor.
    /// Both real endpoints, their original names, token and independent FDs are retained.
    pub fn open_pair(name: Option<&[u16]>) -> Result<[Self; 2], native_handler_runtime::CallbackFailure> {
        let name = name.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"name must not be null".to_utf16_vec())))?;
        let mut bytes = vec![0u8; unsafe { native_platform_string_encoded_length(name.as_ptr(), name.len()) } + 1];
        unsafe { native_platform_string_encode(name.as_ptr(), name.len(), bytes.as_mut_ptr().cast()); }
        let result = unsafe { native_framework_input_channel_open_pair(bytes.as_ptr().cast()) };
        if !result.error_message.is_null() {
            let message = NativeErrorMessage(result.error_message);
            let mut units = vec![0; unsafe { native_string_utf_length(message.0) }];
            let used = unsafe { native_platform_string_decode(message.0, units.as_mut_ptr()) };
            units.truncate(used);
            return Err(native_throwable_sdk::runtime_exception_message(Some(&units)));
        }
        let server = NonNull::new(result.owned_server).expect("original nativeOpenInputChannelPair server wrapper");
        let client = NonNull::new(result.owned_client).expect("original nativeOpenInputChannelPair client wrapper");
        Ok([Self(Mutex::new(Some(server))), Self(Mutex::new(Some(client)))])
    }
    /// Original InputChannel(): this actual object is nonnull, while its
    /// native endpoint is uninitialized. It is not a missing Parcel field.
    pub fn new_uninitialized() -> Self { Self(Mutex::new(None)) }

    fn native(&self) -> *mut c_void {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .map_or(std::ptr::null_mut(), NonNull::as_ptr)
    }

    /// Takes the one client endpoint returned by InputDispatcher.createInputMonitor.
    ///
    /// # Safety
    /// `owned` is null or a uniquely owned live `android::InputChannel*` released by the
    /// mature dispatcher caller. Ownership transfers even when this returns `None`.
    pub unsafe fn from_owned_native(owned: *mut c_void) -> Option<Self> {
        NonNull::new(unsafe { native_framework_input_channel_adopt(owned, None,
            std::ptr::null_mut()) })
            .map(|raw| Self(Mutex::new(Some(raw))))
    }

    /// Adopts InputManagerService.createInputChannel's one endpoint together with
    /// its original NativeInputManager disposal callback.
    ///
    /// # Safety
    /// `owned` transfers the unique live InputChannel allocation. The callback and
    /// its original manager context must remain live until explicit disposal or this
    /// object's final release; the callback may only borrow its shared channel argument.
    pub unsafe fn from_owned_native_with_dispose(owned: *mut c_void,
        callback: InputChannelDisposeCallback) -> Option<Self> {
        NonNull::new(unsafe { native_framework_input_channel_adopt(owned,
            callback.invoke, callback.context) }).map(|raw| Self(Mutex::new(Some(raw))))
    }

    /// Original getToken returns the same connection Binder with one owned reference.
    /// A disposed or uninitialized channel has a null token, not a synthetic Binder.
    pub fn token(&self) -> Option<binder::SpIBinder> {
        unsafe { binder::unstable_api::new_spibinder(native_framework_input_channel_get_token(
            self.native()).cast()) }
    }

    fn duplicate_native(&self) -> Result<NonNull<c_void>, native_handler_runtime::CallbackFailure> {
        let output = unsafe { native_framework_input_channel_dup(self.native()) };
        if !output.error_message.is_null() {
            let message = NativeErrorMessage(output.error_message);
            // Original JNI jniThrowRuntimeException uses NewStringUTF, including
            // modified UTF-8 validation and surrogate handling in the shared owner.
            let mut units = vec![0; unsafe { native_string_utf_length(message.0) }];
            let used = unsafe { native_platform_string_decode(message.0, units.as_mut_ptr()) };
            units.truncate(used);
            return Err(native_throwable_sdk::runtime_exception_message(Some(&units)));
        }
        Ok(NonNull::new(output.owned_wrapper).expect("nativeDup transferred its real wrapper"))
    }

    /// Original dup creates a distinct FD allocation with the same connection token.
    pub fn dup(&self) -> Result<Self, native_handler_runtime::CallbackFailure> {
        self.duplicate_native().map(|raw| Self(Mutex::new(Some(raw))))
    }

    /// Original copyTo mutates the existing out object, never replaces it or closes
    /// an existing destination. Argument checks precede native duplication.
    pub fn copy_to(&self, destination: Option<&Self>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let destination = destination.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"outParameter must not be null".to_utf16_vec())))?;
        if !destination.native().is_null() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                "Other object already has a native input channel.".to_utf16_vec())));
        }
        let duplicate = self.duplicate_native()?;
        let installed = {
            let mut field = destination.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.is_some() { false } else { *field = Some(duplicate); true }
        };
        if installed { return Ok(()); }
        // Preserve setNativeInputChannel's second check without leaking the rejected
        // independent FD or disturbing a concurrent successful destination installation.
        let failure = native_throwable_sdk::illegal_argument_message(Some(&
            "Already has native input channel.".to_utf16_vec()));
        unsafe { native_framework_input_channel_release(duplicate.as_ptr()); }
        Err(failure)
    }

    /// Gives InputEventReceiver a separate strong reference to the *same* C++ channel object.
    /// No descriptor or connection token is duplicated. Returns `None` after disposal.
    pub fn retain_for_receiver(&self) -> Option<RetainedInputChannel> {
        NonNull::new(unsafe { native_framework_input_channel_retain(self.native()) })
            .map(RetainedInputChannel)
    }

    /// Releases this wrapper's reference; any receiver's shared reference remains live.
    pub fn dispose(&self) {
        unsafe { native_framework_input_channel_dispose(self.native()) };
    }

    /// Writes InputChannel's initialized marker and mature token/name/fd Parcel payload.
    /// `return_value` reproduces PARCELABLE_WRITE_RETURN_VALUE's post-write dispose.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, return_value: bool) {
        unsafe {
            native_framework_input_channel_write_parcel(
                self.native(),
                parcel.as_native().cast_mut().cast(),
                return_value,
            )
        };
    }

    /// Reads InputChannel's initialized marker and mature token/name/fd Parcel payload.
    /// CREATOR first constructs this nonnull InputChannel object; a zero
    /// initialized marker leaves only its native endpoint null. Original JNI
    /// ignores malformed-payload statuses, without turning that object into None.
    pub fn read_from_parcel(parcel: &mut BorrowedParcel<'_>) -> Self {
        // The exclusive borrow satisfies the actual synchronous Parcel reader contract.
        unsafe { Self::read_from_borrowed_parcel(parcel) }
    }

    /// Same original CREATOR inside a Binder onTransact's borrowed data Parcel.
    /// # Safety
    /// The caller owns this Parcel's position during the synchronous read; no
    /// simultaneous reader/writer may access that native Parcel or its transferred FD.
    pub unsafe fn read_from_borrowed_parcel(parcel: &BorrowedParcel<'_>) -> Self {
        let owned = unsafe {
            native_framework_input_channel_read_parcel(parcel.as_native().cast_mut().cast())
        };
        Self(Mutex::new(NonNull::new(owned)))
    }

    /// Original readFromParcel mutates this same output object. A zero
    /// initialized marker leaves its existing mPtr untouched; a nonzero marker
    /// must pass setNativeInputChannel's original already-initialized check.
    /// WindowSession's out parameter is not replaced with another InputChannel.
    pub fn read_into_from_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let raw = unsafe {
            native_framework_input_channel_read_parcel(parcel.as_native().cast_mut().cast())
        };
        let Some(raw) = NonNull::new(raw) else { return Ok(()); };
        let installed = {
            let mut field = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.is_some() { false } else { *field = Some(raw); true }
        };
        if installed { return Ok(()); }
        // The Parcel producer transferred one temporary NativeInputChannel.
        // Keep the original destination and construct its original error outside
        // the field guard, then release only that rejected temporary allocation.
        let failure = native_throwable_sdk::illegal_argument_message(Some(&
            "Already has native input channel.".to_utf16_vec()));
        unsafe { native_framework_input_channel_release(raw.as_ptr()); }
        Err(failure)
    }
}

impl Drop for InputChannel {
    fn drop(&mut self) {
        // No native callback or final endpoint release occurs under the field guard.
        let raw = self.0.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().map_or(std::ptr::null_mut(), NonNull::as_ptr);
        unsafe { native_framework_input_channel_release(raw) };
    }
}

/// A temporary strong reference for constructing the receiver. The C++ visitor receives a
/// borrowed pointer to `std::shared_ptr<android::InputChannel>` valid until its return.
pub struct RetainedInputChannel(NonNull<c_void>);

impl RetainedInputChannel {
    /// The retained C++ reference for `native_framework_input_channel_visit_retained`.
    /// The receiver must copy the shared_ptr during that synchronous visitor call.
    pub fn as_native_handle(&self) -> *mut c_void {
        self.0.as_ptr()
    }
}

impl Drop for RetainedInputChannel {
    fn drop(&mut self) {
        unsafe { native_framework_input_channel_release_retained(self.0.as_ptr()) };
    }
}
