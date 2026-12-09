// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original HardwareBuffer object, owning the original GraphicBufferWrapper.
//! AHardwareBuffer and GraphicBuffer are only borrowed through that mature wrapper.#[allow(unused_imports)] // Some consumers are feature/test gated.

#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_hardware_buffer;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_utf16::EncodeUtf16 as _;

/// Original HardwareBuffer.RGBA_8888 constant.
pub const RGBA_8888: i32 = 1;
/// Original HardwareBuffer.RGBX_8888 constant.
pub const RGBX_8888: i32 = 2;
/// Original HardwareBuffer.RGB_888 constant.
pub const RGB_888: i32 = 3;
/// Original HardwareBuffer.RGB_565 constant.
pub const RGB_565: i32 = 4;
/// Original HardwareBuffer.RGBA_FP16 constant.
pub const RGBA_FP16: i32 = 0x16;
/// Original HardwareBuffer.RGBA_1010102 constant.
pub const RGBA_1010102: i32 = 0x2b;
/// Original HardwareBuffer.BLOB constant.
pub const BLOB: i32 = 0x21;
/// Original HardwareBuffer.YCBCR_420_888 constant.
pub const YCBCR_420_888: i32 = 0x23;
/// Original HardwareBuffer.D_16 constant.
pub const D_16: i32 = 0x30;
/// Original HardwareBuffer.D_24 constant.
pub const D_24: i32 = 0x31;
/// Original HardwareBuffer.DS_24UI8 constant.
pub const DS_24UI8: i32 = 0x32;
/// Original HardwareBuffer.D_FP32 constant.
pub const D_FP32: i32 = 0x33;
/// Original HardwareBuffer.DS_FP32UI8 constant.
pub const DS_FP32UI8: i32 = 0x34;
/// Original HardwareBuffer.S_UI8 constant.
pub const S_UI8: i32 = 0x35;
/// Original HardwareBuffer.YCBCR_P010 constant.
pub const YCBCR_P010: i32 = 0x36;
/// Original HardwareBuffer.USAGE_CPU_READ_RARELY constant.
pub const USAGE_CPU_READ_RARELY: u64 = 2;
/// Original HardwareBuffer.USAGE_CPU_READ_OFTEN constant.
pub const USAGE_CPU_READ_OFTEN: u64 = 3;
/// Original HardwareBuffer.USAGE_CPU_WRITE_RARELY constant.
pub const USAGE_CPU_WRITE_RARELY: u64 = 2 << 4;
/// Original HardwareBuffer.USAGE_CPU_WRITE_OFTEN constant.
pub const USAGE_CPU_WRITE_OFTEN: u64 = 3 << 4;
/// Original HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE constant.
pub const USAGE_GPU_SAMPLED_IMAGE: u64 = 1 << 8;
/// Original HardwareBuffer.USAGE_GPU_COLOR_OUTPUT constant.
pub const USAGE_GPU_COLOR_OUTPUT: u64 = 1 << 9;
/// Original HardwareBuffer.USAGE_COMPOSER_OVERLAY constant.
pub const USAGE_COMPOSER_OVERLAY: u64 = 1 << 11;
/// Original HardwareBuffer.USAGE_PROTECTED_CONTENT constant.
pub const USAGE_PROTECTED_CONTENT: u64 = 1 << 14;
/// Original HardwareBuffer.USAGE_VIDEO_ENCODE constant.
pub const USAGE_VIDEO_ENCODE: u64 = 1 << 16;
/// Original HardwareBuffer.USAGE_SENSOR_DIRECT_DATA constant.
pub const USAGE_SENSOR_DIRECT_DATA: u64 = 1 << 23;
/// Original HardwareBuffer.USAGE_GPU_DATA_BUFFER constant.
pub const USAGE_GPU_DATA_BUFFER: u64 = 1 << 24;
/// Original HardwareBuffer.USAGE_GPU_CUBE_MAP constant.
pub const USAGE_GPU_CUBE_MAP: u64 = 1 << 25;
/// Original HardwareBuffer.USAGE_GPU_MIPMAP_COMPLETE constant.
pub const USAGE_GPU_MIPMAP_COMPLETE: u64 = 1 << 26;
/// Original HardwareBuffer.USAGE_FRONT_BUFFER constant.
pub const USAGE_FRONT_BUFFER: u64 = 1_u64 << 32;
use binder::{binder_impl::{BorrowedParcel, Parcel}, unstable_api::AsNative};
use native_core_libart::native_close_guard as guard;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{Mutex, MutexGuard},
};

extern "C" {
    // ABI-INTEROP: android_hardware_HardwareBuffer_create
    fn native_hardware_buffer_create(
        width: i32,
        height: i32,
        format: i32,
        layers: i32,
        usage: u64,
    ) -> *mut c_void;
    // ABI-INTEROP: android_hardware_HardwareBuffer_isSupported
    fn native_hardware_buffer_is_supported(
        width: i32,
        height: i32,
        format: i32,
        layers: i32,
        usage: u64,
    ) -> bool;
    // ABI-INTEROP: android_hardware_HardwareBuffer_createFromGraphicBuffer
    fn native_hardware_buffer_from_graphic_buffer(graphic: *mut c_void) -> *mut c_void;
    // ABI-INTEROP: android_hardware_HardwareBuffer_createFromAHardwareBuffer
    fn native_hardware_buffer_from_ahardware_buffer(buffer: *mut c_void) -> *mut c_void;
    // ABI-INTEROP: destroyWrapper
    fn native_hardware_buffer_release(wrapper: *mut c_void);
    // ABI-INTEROP: android_hardware_HardwareBuffer_getWidth
    fn native_hardware_buffer_width(wrapper: *const c_void) -> i32;
    // ABI-INTEROP: android_hardware_HardwareBuffer_getHeight
    fn native_hardware_buffer_height(wrapper: *const c_void) -> i32;
    // ABI-INTEROP: android_hardware_HardwareBuffer_getLayers
    fn native_hardware_buffer_layers(wrapper: *const c_void) -> i32;
    // ABI-INTEROP: android_hardware_HardwareBuffer_getFormat
    fn native_hardware_buffer_format(wrapper: *const c_void) -> i32;
    // ABI-INTEROP: android_hardware_HardwareBuffer_getUsage
    fn native_hardware_buffer_usage(wrapper: *const c_void) -> u64;
    // ABI-INTEROP: android_hardware_HardwareBuffer_getId
    fn native_hardware_buffer_id(wrapper: *const c_void) -> u64;
    // ABI-INTEROP: android_hardware_HardwareBuffer_getNativeHardwareBuffer
    fn native_hardware_buffer_borrow_ahardware_buffer(wrapper: *const c_void) -> *mut c_void;
    // ABI-INTEROP: android_hardware_HardwareBuffer_write
    fn native_hardware_buffer_write(wrapper: *const c_void, parcel: *mut c_void);
    // ABI-INTEROP: android_hardware_HardwareBuffer_read
    fn native_hardware_buffer_read(parcel: *const c_void) -> *mut c_void;
}
struct Cleaner(NonNull<c_void>);
unsafe impl Send for Cleaner {}
impl Drop for Cleaner {
    fn drop(&mut self) {
        unsafe {
            native_hardware_buffer_release(self.0.as_ptr());
        }
    }
}
struct Fields {
    native: usize,
    cleaner: Option<Cleaner>,
}
/// Same actual HardwareBuffer allocation, with independent original cleaner and CloseGuard.
pub struct HardwareBuffer {
    fields: Mutex<Fields>,
    close_guard: guard::CloseGuard,
}
impl HardwareBuffer {
    /// Original create checks dimensions/layers/BLOB in their original order.
    pub fn create(
        width: i32,
        height: i32,
        format: i32,
        layers: i32,
        usage: u64,
    ) -> Result<Self, CallbackFailure> {
        validate(width, height, format, layers)?;
        let native = unsafe { native_hardware_buffer_create(width, height, format, layers, usage) };
        if native.is_null() {
            return Err(argument("Unable to create a HardwareBuffer, either the dimensions passed were too large, too many image layers were requested, or an invalid set of usage flags or invalid format was passed"));
        }
        unsafe { Self::from_native_owned(native) }
    }
    /// Original isSupported performs the same checks then queries mature allocator support.
    pub fn is_supported(
        width: i32,
        height: i32,
        format: i32,
        layers: i32,
        usage: u64,
    ) -> Result<bool, CallbackFailure> {
        validate(width, height, format, layers)?;
        Ok(unsafe { native_hardware_buffer_is_supported(width, height, format, layers, usage) })
    }
    /// Original createFromGraphicBuffer retains the SAME GraphicBuffer sp.
    /// # Safety
    /// graphic points to the original live GraphicBuffer, not a wrapper/AHardwareBuffer.
    pub unsafe fn from_graphic_buffer(graphic: *mut c_void) -> Result<Self, CallbackFailure> {
        if graphic.is_null() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        Self::from_native_owned(native_hardware_buffer_from_graphic_buffer(graphic))
    }
    /// Original NDK interop wraps that SAME buffer; no allocation via AHB_allocate.
    /// # Safety
    /// buffer is the actual retained AHardwareBuffer supplied by its allocating owner.
    pub unsafe fn from_ahardware_buffer(buffer: *mut c_void) -> Result<Self, CallbackFailure> {
        Self::from_native_owned(native_hardware_buffer_from_ahardware_buffer(buffer))
    }
    /// Original private constructor adopts one GraphicBufferWrapper finalizer.
    /// # Safety
    /// The mature wrapper transfers one delete obligation; not an AHB/GB pointer.
    pub unsafe fn from_native_owned(native: *mut c_void) -> Result<Self, CallbackFailure> {
        let native = NonNull::new(native)
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        let cleaner = Cleaner(native);
        let close_guard = guard::CloseGuard::get();
        let value = Self {
            fields: Mutex::new(Fields {
                native: native.as_ptr() as usize,
                cleaner: Some(cleaner),
            }),
            close_guard,
        };
        // Same original open after native finalizer registration. On failed open,
        // only the independently owned cleaner retires the actual wrapper.
        if value.close_guard.open_literal(guard::Closer::HardwareBufferClose, None).is_err()
        {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        Ok(value)
    }
    /// Original isClosed reads mNativeObject, not the underlying allocator state.
    pub fn is_closed(&self) -> bool {
        lock(&self.fields).native == 0
    }
    fn checked(&self, name: &str) -> Result<*mut c_void, CallbackFailure> {
        let native = lock(&self.fields).native as *mut c_void;
        if native.is_null() {
            Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("This HardwareBuffer has been closed and its {name} cannot be obtained.")
                    .to_utf16_vec(),
            )))
        } else {
            Ok(native)
        }
    }
    /// Original width getter on the same buffer.
    pub fn width(&self) -> Result<i32, CallbackFailure> {
        Ok(unsafe { native_hardware_buffer_width(self.checked("width")?) })
    }
    /// Original height getter on the same buffer.
    pub fn height(&self) -> Result<i32, CallbackFailure> {
        Ok(unsafe { native_hardware_buffer_height(self.checked("height")?) })
    }
    /// Original layer count getter.
    pub fn layers(&self) -> Result<i32, CallbackFailure> {
        Ok(unsafe { native_hardware_buffer_layers(self.checked("layer count")?) })
    }
    /// Original pixel-format conversion, not AHB wrapper reinterpretation.
    pub fn format(&self) -> Result<i32, CallbackFailure> {
        Ok(unsafe { native_hardware_buffer_format(self.checked("format")?) })
    }
    /// Original gralloc usage conversion.
    pub fn usage(&self) -> Result<u64, CallbackFailure> {
        Ok(unsafe { native_hardware_buffer_usage(self.checked("usage")?) })
    }
    /// Original system-wide GraphicBuffer id.
    pub fn id(&self) -> Result<u64, CallbackFailure> {
        Ok(unsafe { native_hardware_buffer_id(self.checked("id")?) })
    }
    /// Borrow the original AHardwareBuffer only while this wrapper is retained.
    /// # Safety
    /// Original close/calls are serialized; receiver must not retain the raw borrow.
    pub unsafe fn with_ahardware_buffer<R>(
        &self,
        receiver: impl FnOnce(*mut c_void) -> R,
    ) -> Result<R, CallbackFailure> {
        Ok(receiver(native_hardware_buffer_borrow_ahardware_buffer(
            self.checked("native handle")?,
        )))
    }
    /// Original close: CloseGuard.close, publish zero, cleaner.run once, cleaner=null.
    /// # Safety
    /// Original buffer operations are serialized against explicit close.
    pub unsafe fn close(&self) {
        if !self.is_closed() {
            self.close_guard.close();
            lock(&self.fields).native = 0;
            let cleaner = lock(&self.fields).cleaner.take();
            drop(cleaner);
        }
    }
    /// Original Parcelable descriptor bit, including on a closed buffer.
    pub fn describe_contents(&self) -> i32 {
        1
    }
    /// Original Parcel.write(GraphicBuffer); RETURN_VALUE flags do NOT close it.
    /// # Safety
    /// Same live buffer and exclusive original Parcel; close is serialized.
    pub unsafe fn write_to_parcel(
        &self,
        dest: Option<&mut Parcel>,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        self.write_to_borrowed_parcel(dest.map(Parcel::borrowed), _flags)
    }
    /// Writes into the same original Parcel, including a Binder reply borrowed in place.
    /// # Safety
    /// The original buffer operations must be serialized against explicit close.
    pub unsafe fn write_to_borrowed_parcel(&self, dest: Option<BorrowedParcel<'_>>, _flags: i32)
        -> Result<(), CallbackFailure> {
        if self.is_closed() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"This HardwareBuffer has been closed and cannot be written to a parcel."
                    .to_utf16_vec(),
            )));
        }
        // Original parcelForJavaObject(null) returns null without throwing.
        let Some(mut dest)=dest else {return Ok(());};
        let native = lock(&self.fields).native as *const c_void;
        native_hardware_buffer_write(native, dest.as_native_mut().cast());
        Ok(())
    }
    /// Original CREATOR accepts a legitimate native-read zero as null, not success data.
    /// # Safety
    /// Same original Parcel position and its retained native backing.
    pub unsafe fn from_parcel(
        input: Option<&Parcel>,
    ) -> Result<Option<Self>, CallbackFailure> {
        Self::from_borrowed_parcel(input.map(Parcel::borrowed_ref))
    }
    /// Original HardwareBuffer.CREATOR on a borrowed Binder parcel's position.
    /// # Safety
    /// The underlying parcel must remain valid throughout the read.
    pub unsafe fn from_borrowed_parcel(input: Option<&BorrowedParcel<'_>>)
        -> Result<Option<Self>, CallbackFailure> {
        let Some(input)=input else {return Ok(None);};
        let raw = native_hardware_buffer_read(input.as_native().cast());
        if raw.is_null() {
            Ok(None)
        } else {
            Self::from_native_owned(raw).map(Some)
        }
    }
    /// Original finalizer warns first. A reporter exception prevents explicit close,
    /// while the independent cleaner obligation remains owned and will still retire.
    pub fn finalize(&self) -> Result<(), CallbackFailure> {
        let failure = self.close_guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            return Err(reporter_failure(failure));
        }
        unsafe {
            self.close();
        }
        Ok(())
    }
}
impl Drop for HardwareBuffer {
    fn drop(&mut self) {
        if let Err(failure) = self.finalize() {
            let message: Vec<u16> = "Uncaught exception thrown by finalizer"
                .to_utf16_vec();
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
                let _ = unsafe { native_system::log_error_with_exception(&message, readout) };
            } else {
                native_system::log_error_record(&message);
            }
        }
        // Fields' independent Cleaner drops even when original warn threw.
    }
}
struct ReporterFailure(guard::Failure);
unsafe impl Send for ReporterFailure {}
unsafe impl Sync for ReporterFailure {}
impl std::fmt::Debug for ReporterFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Original CloseGuard reporter failure")
    }
}
impl std::fmt::Display for ReporterFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}
impl std::error::Error for ReporterFailure {}
impl Drop for ReporterFailure {
    fn drop(&mut self) {
        if !self.0.payload.is_null() {
            unsafe {
                (self.0.destroy.expect("original reporter release"))(self.0.payload);
            }
        }
    }
}
fn reporter_failure(failure: guard::Failure) -> CallbackFailure {
    let owner = ReporterFailure(failure);
    if owner.0.callback_failure.is_null() {
        return CallbackFailure::new(owner);
    }
    let failure = unsafe { CallbackFailure::from_borrowed_handle(owner.0.callback_failure) };
    drop(owner);
    failure
}
fn argument(text: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&text.to_utf16_vec()))
}
fn validate(width: i32, height: i32, format: i32, layers: i32) -> Result<(), CallbackFailure> {
    if width <= 0 {
        return Err(argument(&format!("Invalid width {width}")));
    }
    if height <= 0 {
        return Err(argument(&format!("Invalid height {height}")));
    }
    if layers <= 0 {
        return Err(argument(&format!("Invalid layer count {layers}")));
    }
    if format == 0x21 && height != 1 {
        return Err(argument("Height must be 1 when using the BLOB format"));
    }
    Ok(())
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
