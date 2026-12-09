// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.graphics.Region's one SkRegion allocation in the original libhwui.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_region_client;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_path_sdk_owner;

/// Original Region API issuance over the same SkRegion owner.
pub mod sdk;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;
use binder::unstable_api::AsNative;
use native_handler_runtime::CallbackFailure;

// Original Region.sPool (SynchronizedPool, capacity 10), in the same Framework
// owner as the Region values; callers do not keep a second WMS pool.
static REGION_POOL: Mutex<Vec<Region>> = Mutex::new(Vec::new());

extern "C" {
    fn native_graphics_region_create() -> *mut c_void;
    fn native_graphics_region_destroy(region: *mut c_void);
    fn native_graphics_region_set_region(region: *mut c_void, other: *const c_void);
    fn native_graphics_region_set_rect(region: *mut c_void,
        left: i32, top: i32, right: i32, bottom: i32) -> bool;
    fn native_graphics_region_is_empty(region: *const c_void) -> bool;
    // ABI-INTEROP: Region_contains
    fn native_graphics_region_contains(region: *const c_void, x: i32, y: i32) -> bool;
    fn native_graphics_region_equals(region: *const c_void, other: *const c_void) -> bool;
    fn native_graphics_region_op_rect(region: *mut c_void, left: i32, top: i32,
        right: i32, bottom: i32, operation: i32) -> bool;
    fn native_graphics_region_op_region(region: *mut c_void, other: *const c_void, operation: i32) -> bool;
    fn native_graphics_region_translate(region: *mut c_void, x: i32, y: i32);
    fn native_graphics_region_scale(region: *mut c_void, scale: f32);
    // ABI-INTEROP: Region_setPath
    fn native_graphics_region_set_path(region:*mut c_void,path:*const c_void,clip:*const c_void)->bool;
    // ABI-INTEROP: Region_getBounds
    fn native_graphics_region_get_bounds(region:*const c_void,output:*mut i32)->bool;
    fn native_graphics_region_create_from_parcel(parcel: *const c_void) -> *mut c_void;
    fn native_graphics_region_write_to_parcel(region: *const c_void, parcel: *mut c_void) -> bool;
}

/// One owning Region object. Mutation still requires the caller's original
/// monitor; this type is Send for ownership transfer but deliberately not Sync.
pub struct Region(NonNull<c_void>);

// SkRegion is wholly owned by this object and never concurrently accessed;
// WMS moves it only within operations serialized by its global monitor.
unsafe impl Send for Region {}

impl Region {
    /// Original CREATOR calls the mature HWUI Region_createFromParcel body.
    /// Malformed rectangle-vector shape retains its original RuntimeException.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Self, CallbackFailure> {
        NonNull::new(unsafe { native_graphics_region_create_from_parcel(
            parcel.as_native().cast()) }).map(Self)
            .ok_or_else(|| native_throwable_sdk::runtime_exception_message(None))
    }
    /// Original Region.writeToParcel delegates to the same HWUI SkRegion owner,
    /// including its original native boolean/RuntimeException boundary.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        if unsafe { native_graphics_region_write_to_parcel(self.0.as_ptr(),
            parcel.as_native_mut().cast()) } { Ok(()) }
        else { Err(native_throwable_sdk::runtime_exception_message(None)) }
    }
    /// Adopts the owned SkRegion returned by the original NinePatch native
    /// transparent-region query. Zero preserves its original nullable result.
    /// # Safety
    /// A nonzero pointer owns exactly one allocation from the same original
    /// HWUI SkRegion owner; the issuer must no longer release that allocation.
    pub unsafe fn from_native_owned(region: *mut c_void) -> Option<Self> {
        NonNull::new(region).map(Self)
    }
    /// Original hidden obtain: acquire the last released object or construct one.
    pub fn obtain() -> Self {
        let region = REGION_POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop();
        region.unwrap_or_else(Self::new)
    }
    /// Original recycle clears this same object before releasing it to the pool.
    /// Ownership transfer rules out adding the same Region to the pool twice.
    pub fn recycle(mut self) {
        self.set_empty();
        let mut pool = REGION_POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if pool.len() < 10 { pool.push(self); }
        else { drop(pool); drop(self); }
    }
    /// Original point query on the same SkRegion, not its rectangular bounds.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        unsafe { native_graphics_region_contains(self.0.as_ptr(), x, y) }
    }
    /// Original Region.isEmpty reads this same mature SkRegion allocation.
    pub fn is_empty(&self) -> bool {
        unsafe { native_graphics_region_is_empty(self.0.as_ptr()) }
    }

    /// Original public equals override after the caller has established a Region receiver.
    /// Null and non-Region objects do not compare equal; no geometry is reconstructed.
    pub fn equals_region(&self, other: Option<&Self>) -> bool {
        other.map_or(false, |other| unsafe {
            native_graphics_region_equals(self.0.as_ptr(), other.0.as_ptr()) })
    }
    /// Synchronous borrow of this same SkRegion for the original input WindowInfo
    /// conversion. The consumer must not retain the pointer or concurrently mutate it.
    pub fn borrowed_native_handle(&self) -> *const c_void { self.0.as_ptr().cast_const() }

    /// Original setPath over the same mature native Path and clip Region.
    /// # Safety
    /// Native arguments are retained and graphics-serialized through this call;
    /// the clip may be this same original Region, as allowed by nativeSetPath.
    pub unsafe fn set_path_native(&mut self,path:*const c_void,clip:*const c_void)->bool{
        native_graphics_region_set_path(self.0.as_ptr(),path,clip)
    }
    /// Original getBounds's four public Rect fields, including the empty Rect.
    pub fn bounds(&self)->[i32;4]{
        let mut fields=[0;4];
        unsafe{native_graphics_region_get_bounds(self.0.as_ptr(),fields.as_mut_ptr());}
        fields
    }

    /// Executes Region.nativeConstructor in the existing libhwui artifact.
    pub fn new() -> Self {
        Self(
            NonNull::new(unsafe { native_graphics_region_create() })
                .expect("Region.nativeConstructor returned null"),
        )
    }

    /// Region.setEmpty mutates the retained SkRegion via nativeSetRect(0, 0, 0, 0).
    /// The native boolean result is ignored by this original void method.
    pub fn set_empty(&mut self) {
        unsafe { native_graphics_region_set_rect(self.0.as_ptr(), 0, 0, 0, 0); }
    }

    /// Same retained SkRegion.setRect result, with no coordinate normalization.
    pub fn set_rect(&mut self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        unsafe { native_graphics_region_set_rect(self.0.as_ptr(), left, top, right, bottom) }
    }
    /// Original Region.Op rectangle mutation (DIFFERENCE=0, INTERSECT=1).
    pub fn op_rect(&mut self, left: i32, top: i32, right: i32, bottom: i32, operation: i32) -> bool {
        unsafe { native_graphics_region_op_rect(self.0.as_ptr(), left, top, right, bottom, operation) }
    }
    /// Original two-region operation, with this same destination as its first input.
    pub fn op_region(&mut self, other: &Self, operation: i32) -> bool {
        unsafe { native_graphics_region_op_region(self.0.as_ptr(), other.0.as_ptr(), operation) }
    }
    /// Original same/other native Region operand, including receiver aliasing.
    /// # Safety
    /// other remains retained and graphics-serialized throughout the native call.
    pub unsafe fn op_region_native(&mut self,other:*const c_void,operation:i32)->bool{
        native_graphics_region_op_region(self.0.as_ptr(),other,operation)
    }
    /// Original in-place native translate, not rectangle-bound reconstruction.
    pub fn translate(&mut self, x: i32, y: i32) {
        unsafe { native_graphics_region_translate(self.0.as_ptr(), x, y); }
    }
    /// Original Region_scale/scale_rgn with its existing roundf per-rectangle rules.
    pub fn scale(&mut self, scale: f32) {
        unsafe { native_graphics_region_scale(self.0.as_ptr(), scale); }
    }

    /// Region.set(Region) copies contents into this same object and returns true, even
    /// when the source is empty. SkRegion's original copy-on-write storage is retained.
    pub fn set(&mut self, other: &Self) -> bool {
        unsafe { native_graphics_region_set_region(self.0.as_ptr(), other.0.as_ptr()); }
        true
    }
}

impl Default for Region {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        unsafe { native_graphics_region_destroy(self.0.as_ptr()) }
    }
}

/// A unique immutable buffer returned by the SAME libhwui SkRegion.toString.
/// This local loan owns only malloc text; it does not retain Region or a WMS graph.
pub struct RegionDiagnosticText(*mut std::ffi::c_char);
impl Drop for RegionDiagnosticText {
    fn drop(&mut self){extern "C"{fn free(value:*mut c_void);}unsafe{free(self.0.cast());}}
}
impl RegionDiagnosticText {
    /// Copies the original ASCII SkRegion diagnostic to UTF-16 after the
    /// containing field storage loan has ended. Original Region_toString returns
    /// null without throwing when SkRegion.toString's malloc buffer is null.
    pub fn into_units(self)->Result<Option<Vec<u16>>,CallbackFailure>{
        if self.0.is_null(){return Ok(None);}
        // SkRegion::toString renders only its literal names and decimal integers.
        // The same original char[] is live until this value's final free below.
        let bytes=unsafe{std::ffi::CStr::from_ptr(self.0)}.to_bytes();
        let mut units=Vec::new();units.try_reserve_exact(bytes.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        units.extend(bytes.iter().map(|value|u16::from(*value)));Ok(Some(units))
    }
}
impl Region {
    /// Original nativeToString over this same SkRegion. No callback or
    /// Throwable construction occurs while a containing owner borrows its field.
    pub fn diagnostic_buffer(&self)->RegionDiagnosticText{
        extern "C"{
            // ABI-INTEROP: Region_toString (original JNI language boundary).
            fn native_graphics_region_to_string_buffer(region:*mut c_void)->*mut std::ffi::c_char;
        }
        RegionDiagnosticText(unsafe{native_graphics_region_to_string_buffer(self.0.as_ptr())})
    }
}
