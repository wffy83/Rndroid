// Copyright (C) 2007 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Picture over the mature HWUI Picture/SkPictureRecorder, never a Rust recorder.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod picture_canvas;
mod streams;
#[cfg(native_framework_libcore)]
pub(crate) mod sdk_owner;
use crate::native_canvas::{BaseCanvas, Canvas, CanvasBitmap};
use native_handler_runtime::CallbackFailure;
pub use picture_canvas::{PictureCanvas, PictureDraw};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard},
};

extern "C" {
    // ABI-INTEROP: android_graphics_Picture_newPicture
    fn native_hwui_picture_create(source: *const c_void) -> *mut c_void;
    // ABI-INTEROP: android_graphics_Picture_killPicture
    fn native_hwui_picture_release(picture: *mut c_void);
    // ABI-INTEROP: android_graphics_Picture_beginRecording
    fn native_hwui_picture_begin_recording(
        picture: *mut c_void,
        width: i32,
        height: i32,
    ) -> *mut c_void;
    // ABI-INTEROP: android_graphics_Picture_endRecording
    fn native_hwui_picture_end_recording(picture: *mut c_void);
    // ABI-INTEROP: android_graphics_Picture_getWidth
    fn native_hwui_picture_width(picture: *const c_void) -> i32;
    // ABI-INTEROP: android_graphics_Picture_getHeight
    fn native_hwui_picture_height(picture: *const c_void) -> i32;
    // ABI-INTEROP: android_graphics_Picture_draw
    fn native_hwui_picture_draw(picture: *mut c_void, canvas: *mut c_void);
}

struct Recording {
    // Resident Canvas hook keeps Weak<Picture>; only outward PictureCanvas owns
    // the enclosing Picture. Picture -> resident Canvas -> Picture is not a cycle.
    _canvas: Arc<Canvas>,
    state: Arc<picture_canvas::State>,
}
struct Fields {
    native: usize,
    recording: Option<Recording>,
    requires_hardware: bool,
    bitmaps: Vec<CanvasBitmap>,
}
impl Fields {
    fn native(&self) -> Result<*mut c_void, CallbackFailure> {
        let native = self.native as *mut c_void;
        if native.is_null() {
            return Err(message(false, "Picture is destroyed"));
        }
        Ok(native)
    }

    fn copy(&self) -> Result<Arc<Picture>, CallbackFailure> {
        let native = self.native as *const c_void;
        let copy = || unsafe { native_hwui_picture_create(native) };
        let (copy, bitmaps) = match &self.recording {
            Some(recording) => recording.state.copy_when_idle(|| {
                (copy(), recording.state.bitmap_inputs())
            })?,
            None => (copy(), self.bitmaps.clone()),
        };
        unsafe { Picture::from_native_owned_with_bitmaps(copy, bitmaps) }
    }

    fn finish_recording(&mut self, native: *mut c_void) -> Result<(), CallbackFailure> {
        if let Some(recording) = self.recording.as_ref() {
            recording.state.finish()?;
            self.requires_hardware = recording.state.uses_hardware();
            self.bitmaps = recording.state.take_bitmap_inputs();
            let retired = self.recording.take();
            unsafe { native_hwui_picture_end_recording(native); }
            drop(retired);
        }
        Ok(())
    }
}

/// The actual original Picture allocation and its original recording fields.
pub struct Picture {
    fields: Mutex<Fields>,
}
impl Picture {
    /// Original empty constructor. A null source makes an empty mature Picture.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        Self::copy_of(None)
    }
    /// Original native copy, including partial-copy of a source still recording.
    /// No endRecording or save-count mutation is introduced on the source.
    pub fn copy_of(source: Option<&Picture>) -> Result<Arc<Self>, CallbackFailure> {
        match source {
            Some(source) => lock(&source.fields).copy(),
            None => unsafe { Self::from_native_owned(native_hwui_picture_create(std::ptr::null())) },
        }
    }
    /// Original hidden Picture(long) constructor, adopting its actual native owner.
    /// # Safety
    /// Nonzero pointer transfers exactly one mature Picture delete obligation.
    pub unsafe fn from_native_owned(raw: *mut c_void) -> Result<Arc<Self>, CallbackFailure> {
        Self::from_native_owned_with_bitmaps(raw, Vec::new())
    }

    unsafe fn from_native_owned_with_bitmaps(raw: *mut c_void, bitmaps: Vec<CanvasBitmap>)
        -> Result<Arc<Self>, CallbackFailure> {
        if raw.is_null() {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        Ok(Arc::new(Self {
            fields: Mutex::new(Fields {
                native: raw as usize,
                recording: None,
                requires_hardware: false,
                bitmaps,
            }),
        }))
    }
    /// Original close deletes its native Picture then commits mNativePicture=0.
    /// It does not invent an endRecording or clear mRecordingCanvas.
    /// # Safety
    /// Original Picture/Canvas call owner is serialized until mature calls return.
    pub unsafe fn close(&self) {
        let mut fields = lock(&self.fields);
        let raw = fields.native as *mut c_void;
        if !raw.is_null() {
            if let Some(recording) = fields.recording.as_ref() {
                recording.state.finish().expect("Picture.close requires exclusive graphics access");
            }
            native_hwui_picture_release(raw);
            fields.native = 0;
            fields.bitmaps.clear();
            if let Some(recording) = fields.recording.as_ref() {
                drop(recording.state.take_bitmap_inputs());
            }
        }
    }
    /// Original beginRecording returns a software PictureCanvas with density zero.
    pub fn begin_recording(
        self: &Arc<Self>,
        width: i32,
        height: i32,
    ) -> Result<PictureCanvas, CallbackFailure> {
        let mut fields = lock(&self.fields);
        let raw = fields.native()?;
        if fields.recording.is_some() {
            return Err(message(
                false,
                "Picture already recording, must call #endRecording()",
            ));
        }
        let peer = unsafe { native_hwui_picture_begin_recording(raw, width, height) };
        fields.bitmaps.clear();
        let state = Arc::new(picture_canvas::State::new(Arc::downgrade(self)));
        let canvas = unsafe { Canvas::from_native_owned(
            peer,
            crate::native_bitmap::Bitmap::get_default_density,
            Some(state.clone()),
        ) }?;
        canvas.set_density(0);
        fields.recording = Some(Recording {
            _canvas: canvas.clone(),
            state,
        });
        fields.requires_hardware = false;
        Ok(PictureCanvas::new(canvas, self.clone()))
    }
    /// Original verifyValid, snapshot hardware-use flag, clear field, native end.
    pub fn end_recording(&self) -> Result<(), CallbackFailure> {
        let mut fields = lock(&self.fields);
        let raw = fields.native()?;
        fields.finish_recording(raw)
    }
    /// Original getWidth, including the destroyed-object error.
    pub fn width(&self) -> Result<i32, CallbackFailure> {
        let fields = lock(&self.fields);
        Ok(unsafe { native_hwui_picture_width(fields.native()?) })
    }
    /// Original getHeight, including the destroyed-object error.
    pub fn height(&self) -> Result<i32, CallbackFailure> {
        let fields = lock(&self.fields);
        Ok(unsafe { native_hwui_picture_height(fields.native()?) })
    }
    /// Original flag, only updated by endRecording; no inference from recording peer.
    pub fn requires_hardware_acceleration(&self) -> Result<bool, CallbackFailure> {
        let fields = lock(&self.fields);
        fields.native()?;
        Ok(fields.requires_hardware)
    }
    /// Original Picture.draw differs from Canvas.drawPicture: no added save/restore.
    /// # Safety
    /// Same live actual Canvas, serialized, with actual PictureCanvas outward root.
    pub unsafe fn draw(&self, canvas: Option<&dyn BaseCanvas>) -> Result<(), CallbackFailure> {
        self.end_recording()?;
        let canvas = canvas.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.draw_to(canvas)
    }
    /// Original deprecated stream factory, including null-adaptor -> private ctor IAE.
    /// # Safety
    /// Preserve the actual input's Native IO/mapping and alias-serialization
    /// conditions through all synchronous read/skip callbacks until return.
    pub unsafe fn create_from_stream(
        stream: Option<&dyn native_core_oj::native_buffered_input_stream::InputStream>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        streams::create(stream)
    }
    /// Original deprecated stream output: verify first, null-stream IAE next,
    /// serialize actual mature Picture (including partial copy while recording).
    pub fn write_to_stream(
        &self,
        stream: Option<&mut dyn std::io::Write>,
    ) -> Result<(), CallbackFailure> {
        let fields = lock(&self.fields);
        fields.native()?;
        let stream = stream.ok_or_else(|| {
            native_throwable_sdk::illegal_argument_message(Some(
                &"stream cannot be null".to_utf16_vec(),
            ))
        })?;
        // Capture the native picture before entering the stream's callbacks.
        let copy = fields.copy()?;
        drop(fields);
        let native = lock(&copy.fields).native()?;
        streams::write(native, stream)
    }
    // Canvas retains the Picture and its original serialized caller through replay.
    pub(crate) unsafe fn draw_to(&self, canvas: &dyn BaseCanvas) -> Result<(), CallbackFailure> {
        let mut fields = lock(&self.fields);
        let raw = fields.native()?;
        fields.finish_recording(raw)?;
        if fields.requires_hardware && !canvas.hardware_accelerated() && canvas.on_hardware_feature_in_software()? {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Software rendering not supported for Pictures that require hardware acceleration"
                    .to_utf16_vec(),
            )));
        }
        #[cfg(native_framework_libcore)]
        if !fields.bitmaps.is_empty() {
            return canvas.with_captured_bitmap_pixels(None, &fields.bitmaps, &mut |_| {
                native_hwui_picture_draw(raw, canvas.native_canvas());
            });
        }
        canvas.with_raster_pixels(&mut || native_hwui_picture_draw(raw, canvas.native_canvas()));
        // Picture records an ordinary SkiaCanvas/SkPictureRecorder, which cannot
        // record RenderNode/Layer operations. Playback has no Rust callback CF;
        // the actual Picture/Canvas virtual checks above already returned Result.
        Ok(())
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            self.close();
        }
    }
}

fn message(runtime: bool, text: &str) -> CallbackFailure {
    let text: Vec<u16> = text.to_utf16_vec();
    if runtime {
        native_throwable_sdk::runtime_exception_message(Some(&text))
    } else {
        native_throwable_sdk::illegal_state_message(Some(&text))
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
