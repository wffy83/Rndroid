// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Paint's original object-valued effect fields and native attribute reads.
//! Identity is the retained Framework allocation, never its shared Skia peer.
use super::{lock_paint, Typeface};
use std::ffi::c_void;
use std::sync::Arc;

extern "C" {
    // ABI-INTEROP: PaintGlue::equalsForTextMeasurement
    fn native_hwui_paint_equals_for_text_measurement(left: *const c_void, right: *const c_void) -> bool;
    // ABI-INTEROP: SkMaskFilterGlue::destructor
    fn native_hwui_mask_filter_destroy(filter: *mut c_void);
    // ABI-INTEROP: PaintGlue::setMaskFilter
    fn native_hwui_paint_set_mask_filter(paint: *mut c_void, filter: *mut c_void);
    // ABI-INTEROP: PaintGlue::setXfermode
    fn native_hwui_paint_set_xfermode(paint: *mut c_void, mode: i32);
    // ABI-INTEROP: PaintGlue::getHinting
    fn native_hwui_paint_get_hinting(paint: *const c_void) -> i32;
    // ABI-INTEROP: PaintGlue::getStrokeWidth
    fn native_hwui_paint_get_stroke_width(paint: *const c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getStrokeMiter
    fn native_hwui_paint_get_stroke_miter(paint: *const c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getStrokeCap
    fn native_hwui_paint_get_stroke_cap(paint: *const c_void) -> i32;
    // ABI-INTEROP: PaintGlue::getStrokeJoin
    fn native_hwui_paint_get_stroke_join(paint: *const c_void) -> i32;
    // ABI-INTEROP: PaintGlue::getTextAlign
    fn native_hwui_paint_get_text_align(paint: *const c_void) -> i32;
    // ABI-INTEROP: PaintGlue::getTextSkewX
    fn native_hwui_paint_get_text_skew_x(paint: *const c_void) -> f32;
}

/// Original equalsForTextMeasurement compares the mature prepared MinikinPaint,
/// not TextLine.equalAttributes, a Framework snapshot, or Shader native peers.
/// Measurement reads mNativePaint directly without any drawing Shader refresh.
/// # Safety
/// Both are the SAME original live serialized Paint API handles. In particular,
/// the caller performs original nullable other's field dereference at its own
/// call site before this nonnull native leaf; no owner may mutate/free either.
pub unsafe fn equals_for_text_measurement(left: *const c_void, right: *const c_void) -> bool {
    if left == right {
        let paint = lock_paint(left);
        let native = paint.native.0.as_ptr();
        return native_hwui_paint_equals_for_text_measurement(native, native);
    }
    let (left, right) = if left.addr() < right.addr() {
        (lock_paint(left), lock_paint(right))
    } else {
        let right_guard = lock_paint(right);
        (lock_paint(left), right_guard)
    };
    native_hwui_paint_equals_for_text_measurement(left.native.0.as_ptr(), right.native.0.as_ptr())
}

/// Original MaskFilter object and its independently owned nullable native peer.
/// Paint retains the SAME Arc object; SkPaint takes a separate native reference.
#[derive(Default)]
pub struct MaskFilter { native: usize }
impl MaskFilter {
    /// Original base-class construction initializes native_instance to zero.
    pub fn new() -> Self { Self::default() }
    /// Adopts the one SkMaskFilter reference produced by an original subclass.
    /// # Safety
    /// Pointer is null or one owned mature SkMaskFilter reference; it is not a
    /// borrowed Paint peer. No other owner may release this transferred reference.
    pub unsafe fn from_native_owned(native: *mut c_void) -> Self {
        Self { native: native as usize }
    }
    /// Original field read; no lazy creation, value comparison or new reference.
    pub fn native_instance(&self) -> *mut c_void { self.native as *mut c_void }
    /// Original protected finalization body, including clearing the field after
    /// nativeDestructor. Exclusive access excludes concurrent Paint installation.
    pub fn finalize(&mut self) {
        // SAFETY: This original object owns the peer; SkSafeUnref permits zero.
        unsafe { native_hwui_mask_filter_destroy(self.native_instance()); }
        self.native = 0;
    }
}
impl Drop for MaskFilter {
    fn drop(&mut self) { self.finalize(); }
}

/// Original Xfermode field holder. Its allocation has identity independent of
/// another object carrying the same PorterDuff/BlendMode integer.
pub struct Xfermode { mode: i32 }
/// Original BlendMode values and the one shared Xfermode per enum member.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum BlendMode {
    /// Original CLEAR value.
    Clear = 0,
    /// Original SRC value.
    Src = 1,
    /// Original DST value.
    Dst = 2,
    /// Original SRC_OVER value.
    SrcOver = 3,
    /// Original DST_OVER value.
    DstOver = 4,
    /// Original SRC_IN value.
    SrcIn = 5,
    /// Original DST_IN value.
    DstIn = 6,
    /// Original SRC_OUT value.
    SrcOut = 7,
    /// Original DST_OUT value.
    DstOut = 8,
    /// Original SRC_ATOP value.
    SrcAtop = 9,
    /// Original DST_ATOP value.
    DstAtop = 10,
    /// Original XOR value.
    Xor = 11,
    /// Original PLUS value.
    Plus = 12,
    /// Original MODULATE value.
    Modulate = 13,
    /// Original SCREEN value.
    Screen = 14,
    /// Original OVERLAY value.
    Overlay = 15,
    /// Original DARKEN value.
    Darken = 16,
    /// Original LIGHTEN value.
    Lighten = 17,
    /// Original COLOR_DODGE value.
    ColorDodge = 18,
    /// Original COLOR_BURN value.
    ColorBurn = 19,
    /// Original HARD_LIGHT value.
    HardLight = 20,
    /// Original SOFT_LIGHT value.
    SoftLight = 21,
    /// Original DIFFERENCE value.
    Difference = 22,
    /// Original EXCLUSION value.
    Exclusion = 23,
    /// Original MULTIPLY value.
    Multiply = 24,
    /// Original HUE value.
    Hue = 25,
    /// Original SATURATION value.
    Saturation = 26,
    /// Original COLOR value.
    Color = 27,
    /// Original LUMINOSITY value.
    Luminosity = 28,
}
static BLEND_XFERMODES: std::sync::Mutex<Option<[Option<Arc<Xfermode>>; 29]>> = std::sync::Mutex::new(None);
impl BlendMode {
    /// Original enum constant name; this metadata belongs to the same enum owner.
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "CLEAR", Self::Src => "SRC", Self::Dst => "DST",
            Self::SrcOver => "SRC_OVER", Self::DstOver => "DST_OVER", Self::SrcIn => "SRC_IN",
            Self::DstIn => "DST_IN", Self::SrcOut => "SRC_OUT", Self::DstOut => "DST_OUT",
            Self::SrcAtop => "SRC_ATOP", Self::DstAtop => "DST_ATOP", Self::Xor => "XOR",
            Self::Plus => "PLUS", Self::Modulate => "MODULATE", Self::Screen => "SCREEN",
            Self::Overlay => "OVERLAY", Self::Darken => "DARKEN", Self::Lighten => "LIGHTEN",
            Self::ColorDodge => "COLOR_DODGE", Self::ColorBurn => "COLOR_BURN",
            Self::HardLight => "HARD_LIGHT", Self::SoftLight => "SOFT_LIGHT",
            Self::Difference => "DIFFERENCE", Self::Exclusion => "EXCLUSION",
            Self::Multiply => "MULTIPLY", Self::Hue => "HUE", Self::Saturation => "SATURATION",
            Self::Color => "COLOR", Self::Luminosity => "LUMINOSITY",
        }
    }
    /// Original nullable BlendMode.fromValue lookup; no invented fallback enum.
    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Clear),
            1 => Some(Self::Src),
            2 => Some(Self::Dst),
            3 => Some(Self::SrcOver),
            4 => Some(Self::DstOver),
            5 => Some(Self::SrcIn),
            6 => Some(Self::DstIn),
            7 => Some(Self::SrcOut),
            8 => Some(Self::DstOut),
            9 => Some(Self::SrcAtop),
            10 => Some(Self::DstAtop),
            11 => Some(Self::Xor),
            12 => Some(Self::Plus),
            13 => Some(Self::Modulate),
            14 => Some(Self::Screen),
            15 => Some(Self::Overlay),
            16 => Some(Self::Darken),
            17 => Some(Self::Lighten),
            18 => Some(Self::ColorDodge),
            19 => Some(Self::ColorBurn),
            20 => Some(Self::HardLight),
            21 => Some(Self::SoftLight),
            22 => Some(Self::Difference),
            23 => Some(Self::Exclusion),
            24 => Some(Self::Multiply),
            25 => Some(Self::Hue),
            26 => Some(Self::Saturation),
            27 => Some(Self::Color),
            28 => Some(Self::Luminosity),
            _ => None,
        }
    }
    /// Original native blend integer, independent of Rust enum layout across API boundaries.
    pub fn value(self) -> i32 { self as i32 }
    /// Same original enum's final Xfermode, shared by all Paint/EdgeEffect consumers.
    pub fn xfermode(self) -> Arc<Xfermode> {
        let mut values = BLEND_XFERMODES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.get_or_insert_with(|| std::array::from_fn(|_| None))[self.value() as usize]
            .get_or_insert_with(|| Arc::new(unsafe { Xfermode::from_mode(self.value()) })).clone()
    }
}
impl Default for Xfermode {
    fn default() -> Self { Self { mode: 3 } }
}
impl Xfermode {
    /// Original Xfermode.DEFAULT is PorterDuff.Mode.SRC_OVER, native integer 3.
    pub fn new() -> Self { Self::default() }
    /// Original subclass/BlendMode construction after resolving the actual mode.
    /// # Safety
    /// Mode is the native integer of an existing original PorterDuff/BlendMode
    /// value (0 through 28), not an unchecked external ordinal or native pointer.
    pub unsafe fn from_mode(mode: i32) -> Self { Self { mode } }
    /// Reads the original porterDuffMode field, without invoking native code.
    pub fn mode(&self) -> i32 { self.mode }
}

/// Original getMaskFilter returns the same nullable Framework allocation.
/// # Safety
/// Same serialized live original Paint API handle, not the HWUI pointer.
pub unsafe fn mask_filter(paint: *const c_void) -> Option<Arc<MaskFilter>> {
    lock_paint(paint).mask_filter.clone()
}
/// Original native retain first, mMaskFilter commit second, same argument return.
/// # Safety
/// Same exclusively borrowed Paint and live original filter through the call.
pub unsafe fn set_mask_filter(paint: *mut c_void, filter: Option<Arc<MaskFilter>>)
    -> Option<Arc<MaskFilter>> {
    let mut paint = lock_paint(paint);
    native_hwui_paint_set_mask_filter(paint.native.0.as_ptr(),
        filter.as_ref().map_or(std::ptr::null_mut(), |value| value.native_instance()));
    paint.mask_filter = filter.clone();
    filter
}
/// Original getXfermode returns the same object, not a mode-derived substitute.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn xfermode(paint: *const c_void) -> Option<Arc<Xfermode>> {
    lock_paint(paint).xfermode.clone()
}
/// Original installXfermode compares mode values before native mutation but
/// always commits and returns the same nullable argument object.
/// # Safety
/// Same exclusively borrowed Paint API handle; nonnull mode is an original value.
pub unsafe fn set_xfermode(paint: *mut c_void, mode: Option<Arc<Xfermode>>)
    -> Option<Arc<Xfermode>> {
    let mut paint = lock_paint(paint);
    let next = mode.as_ref().map_or(3, |value| value.mode());
    let current = paint.xfermode.as_ref().map_or(3, |value| value.mode());
    if next != current { native_hwui_paint_set_xfermode(paint.native.0.as_ptr(), next); }
    paint.xfermode = mode.clone();
    mode
}
/// Original mTypeface allocation for reference-identity comparison, not equals.
/// # Safety
/// Same serialized live Paint API handle; returned Arc retains this actual face.
pub unsafe fn typeface_value(paint: *const c_void) -> Option<Arc<Typeface>> {
    lock_paint(paint).typeface.clone()
}

/// Original getHinting maps native kNone to zero and all other modes to one.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn hinting(paint: *const c_void) -> i32 {
    native_hwui_paint_get_hinting(lock_paint(paint).native.0.as_ptr())
}
/// Original float stroke width, read from the same native SkPaint.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn stroke_width(paint: *const c_void) -> f32 {
    native_hwui_paint_get_stroke_width(lock_paint(paint).native.0.as_ptr())
}
/// Original float stroke miter, without rounding or a second style snapshot.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn stroke_miter(paint: *const c_void) -> f32 {
    native_hwui_paint_get_stroke_miter(lock_paint(paint).native.0.as_ptr())
}
/// Original native StrokeCap enum value.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn stroke_cap(paint: *const c_void) -> i32 {
    native_hwui_paint_get_stroke_cap(lock_paint(paint).native.0.as_ptr())
}
/// Original native StrokeJoin enum value.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn stroke_join(paint: *const c_void) -> i32 {
    native_hwui_paint_get_stroke_join(lock_paint(paint).native.0.as_ptr())
}
/// Original native text Align enum value.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn text_align(paint: *const c_void) -> i32 {
    native_hwui_paint_get_text_align(lock_paint(paint).native.0.as_ptr())
}
/// Original float SkFont skew-X, not a rounded FontMetrics approximation.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn text_skew_x(paint: *const c_void) -> f32 {
    native_hwui_paint_get_text_skew_x(lock_paint(paint).native.0.as_ptr())
}
