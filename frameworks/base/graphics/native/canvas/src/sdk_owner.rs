// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Canvas/DrawFilter API reference issuance on the actual Frame objects.
use super::{Canvas, DrawFilter};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Arc,
};

/// Original Canvas allocation and its actual enclosing Surface/Picture root.
/// Release the Canvas before that enclosing owner, never store the outward
/// enclosing root back into Surface.mCanvas or Picture.mRecordingCanvas.
pub struct CanvasApiReference {
    canvas: Arc<Canvas>,
    _enclosing: Option<Arc<dyn std::any::Any + Send + Sync>>,
    drawing_sequence: Option<u64>,
}

/// Synchronous use of the original Canvas, including its current Picture recorder.
pub struct DrawingCanvasAccess<'a> {
    canvas: &'a Canvas,
    #[cfg(native_framework_libcore)]
    _picture: Option<crate::native_picture::PictureDraw<'a>>,
}

impl std::ops::Deref for DrawingCanvasAccess<'_> {
    type Target = Canvas;

    fn deref(&self) -> &Canvas { self.canvas }
}
impl std::ops::Deref for CanvasApiReference {
    type Target = Canvas;
    fn deref(&self) -> &Canvas { &self.canvas }
}
// API: C:android.graphics.Canvas#<init>()
unsafe extern "C" fn retain_canvas(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<CanvasApiReference>());
}
// API: C:android.graphics.Canvas#<init>()
unsafe extern "C" fn release_canvas(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<CanvasApiReference>()));
}

impl CanvasApiReference {
    /// Original concrete-class interpretation at another same-Frame Android API.
    /// # Safety
    /// reference borrows a valid owner-issued API object throughout this call.
    pub unsafe fn from_borrowed(reference: &Reference) -> Option<&Self> {
        if !reference.has_class(CANVAS_REFERENCE_CLASS.identity()) { return None; }
        Some(&*reference.as_ptr().cast::<Self>())
    }

    /// Admits a synchronous operation on the enclosing Picture or locked Surface.
    pub fn drawing_access(&self) -> Result<DrawingCanvasAccess<'_>, CallbackFailure> {
        #[cfg(native_framework_libcore)]
        let picture = match &self.canvas.subclass {
            Some(subclass) => subclass.begin_drawing(self.drawing_sequence)?,
            None => None,
        };
        #[cfg(not(native_framework_libcore))]
        if let Some(subclass) = &self.canvas.subclass {
            subclass.check_drawing_owner(self.drawing_sequence)?;
        }
        Ok(DrawingCanvasAccess {
            canvas: &self.canvas,
            #[cfg(native_framework_libcore)]
            _picture: picture,
        })
    }
}

impl Canvas {
    /// Same borrowed draw argument projected to a strong original API object.
    /// This preserves CompatibleCanvas/PictureCanvas's existing enclosing root
    /// rather than returning a freely retainable wrapper around a stack borrow.
    pub fn api_view(&self) -> Result<native_canvas_sdk_abi::Canvas, CallbackFailure> {
        let canvas = self.self_reference.upgrade().ok_or_else(||
            unpaired("original Canvas API argument lost its allocating object"))?;
        let enclosing = self.subclass.as_ref().map(|subclass|
            subclass.retained_enclosing_object()).transpose()?;
        let drawing_sequence = self.subclass.as_ref().and_then(|subclass| subclass.drawing_sequence());
        let value = CanvasApiReference { canvas, _enclosing: enclosing, drawing_sequence };
        let reference = unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(value)).cast(), retain_canvas, release_canvas, CANVAS_REFERENCE_CLASS.identity()) };
        Ok(unsafe { native_canvas_sdk_abi::Canvas::from_owner_parts(
            reference, &RASTER_OPERATIONS) })
    }
}

fn canvas(reference: &Reference) -> Result<&CanvasApiReference, CallbackFailure> {
    unsafe { CanvasApiReference::from_borrowed(reference) }
        .ok_or_else(|| unpaired("Canvas is not its original Frame API object"))
}

fn drawing_canvas(reference: &Reference) -> Result<DrawingCanvasAccess<'_>, CallbackFailure> {
    canvas(reference)?.drawing_access()
}
// API: C:android.graphics.PaintFlagsDrawFilter#<init>(int,int)
unsafe extern "C" fn retain_filter(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<DrawFilter>());
}
// API: C:android.graphics.PaintFlagsDrawFilter#<init>(int,int)
unsafe extern "C" fn release_filter(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<DrawFilter>()));
}
/// Same original DrawFilter argument of an actual Canvas subclass API call.
/// # Safety
/// reference is borrowed for the synchronous original API invocation.
pub unsafe fn filter_from_sdk(reference: &Reference) -> Result<Arc<DrawFilter>, CallbackFailure> {
    if !reference.has_class(FILTER_REFERENCE_CLASS.identity())
    {
        return Err(unpaired("DrawFilter is not the original Frame API object"));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<DrawFilter>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<DrawFilter>()))
}
/// Original public Canvas constructor API, transferring one same-owner reference.
/// # Safety
/// Output is exclusively writable for this synchronous SDK invocation.
// API: C:android.graphics.Canvas#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_new(output: *mut native_canvas_sdk_abi::Canvas) -> *mut c_void {
    boundary(|| {
        if output.is_null() {
            return Err(unpaired("null Canvas ctor output"));
        }
        output.write(Canvas::new()?.api_view()?);
        Ok(())
    })
}
/// Original flags constructor API; zero native peer still issues a real object.
/// # Safety
/// Output is exclusively writable for this synchronous SDK invocation.
// API: C:android.graphics.PaintFlagsDrawFilter#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_paint_flags_draw_filter_sdk_new(
    clear_bits: i32,
    set_bits: i32,
    output: *mut Reference,
) -> *mut c_void {
    boundary(|| {
        if output.is_null() {
            return Err(unpaired("null DrawFilter ctor output"));
        }
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(DrawFilter::new_paint_flags(clear_bits, set_bits)).cast(),
            retain_filter,
            release_filter, FILTER_REFERENCE_CLASS.identity()) });
        Ok(())
    })
}
/// Original setDrawFilter API on the paired actual Frame Canvas/DrawFilter.
/// # Safety
/// References remain live and calls use the original serialized Canvas contract.
// API: M:android.graphics.Canvas#setDrawFilter(android.graphics.DrawFilter)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_set_draw_filter(
    value: *const Reference,
    argument: *const Reference,
) -> *mut c_void {
    boundary(|| {
        let canvas = value
            .as_ref()
            .ok_or_else(|| unpaired("null Canvas receiver"))?;
        let canvas = drawing_canvas(canvas)?;
        let filter = argument
            .as_ref()
            .map(|argument| filter_from_sdk(argument))
            .transpose()?;
        canvas.set_draw_filter(filter);
        Ok(())
    })
}
fn boundary(body: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err(unpaired("native Canvas SDK panic")))
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static RASTER_OPERATIONS: native_canvas_sdk_abi::Operations = native_canvas_sdk_abi::Operations {
    save, restore_to_count, translate, scale, draw_color, hardware,
    set_draw_filter: native_canvas_sdk_set_draw_filter,
};

// API: M:android.graphics.Canvas#save()
unsafe extern "C" fn save(reference: *const Reference, output: *mut i32) -> *mut c_void {
    boundary(|| { output.write(drawing_canvas(&*reference)?.save()); Ok(()) })
}
// API: M:android.graphics.Canvas#restoreToCount(int)
unsafe extern "C" fn restore_to_count(reference: *const Reference, count: i32) -> *mut c_void {
    boundary(|| drawing_canvas(&*reference)?.restore_to_count(count))
}
// API: M:android.graphics.Canvas#translate(float,float)
unsafe extern "C" fn translate(reference: *const Reference, x: f32, y: f32) -> *mut c_void {
    boundary(|| { drawing_canvas(&*reference)?.translate(x, y); Ok(()) })
}
// API: M:android.graphics.Canvas#scale(float,float)
unsafe extern "C" fn scale(reference: *const Reference, x: f32, y: f32) -> *mut c_void {
    boundary(|| { drawing_canvas(&*reference)?.scale(x, y); Ok(()) })
}
// API: M:android.graphics.Canvas#drawColor(int)
unsafe extern "C" fn draw_color(reference: *const Reference, color: u32) -> *mut c_void {
    boundary(|| drawing_canvas(&*reference)?.draw_color(color))
}
// API: M:android.graphics.Canvas#isHardwareAccelerated()
unsafe extern "C" fn hardware(reference: *const Reference, output: *mut bool) -> *mut c_void {
    boundary(|| { output.write(canvas(&*reference)?.is_hardware_accelerated()); Ok(()) })
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}"),
    ))
}

static CANVAS_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static FILTER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
