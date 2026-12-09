// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original private PictureCanvas, its hardware-feature flag and outward enclosing lease.
use super::{message, Picture};
use crate::native_canvas::{Canvas, CanvasBitmap, CanvasSubclass};
use native_handler_runtime::CallbackFailure;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};

enum RecordingUse {
    Active(usize),
    Finished,
}

/// In-flight use admitted by this particular PictureCanvas recording.
pub struct PictureDraw<'a>(&'a State);

impl Drop for PictureDraw<'_> {
    fn drop(&mut self) {
        let mut recording = super::lock(&self.0.recording);
        let RecordingUse::Active(draws) = &mut *recording else {
            unreachable!("A live draw prevents the recorder from ending");
        };
        *draws -= 1;
    }
}

pub(super) struct State {
    picture: Weak<Picture>,
    thread: std::thread::ThreadId,
    recording: Mutex<RecordingUse>,
    bitmaps: Mutex<Vec<CanvasBitmap>>,
    uses_hardware: AtomicBool,
}
impl State {
    pub(super) fn new(picture: Weak<Picture>) -> Self {
        Self {
            picture,
            thread: std::thread::current().id(),
            recording: Mutex::new(RecordingUse::Active(0)),
            bitmaps: Mutex::new(Vec::new()),
            uses_hardware: AtomicBool::new(false),
        }
    }
    pub(super) fn uses_hardware(&self) -> bool {
        self.uses_hardware.load(Ordering::Relaxed)
    }

    fn check_thread(&self) -> Result<(), CallbackFailure> {
        if self.thread == std::thread::current().id() {
            Ok(())
        } else {
            Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))
        }
    }

    pub(super) fn finish(&self) -> Result<(), CallbackFailure> {
        let mut recording = super::lock(&self.recording);
        if matches!(*recording, RecordingUse::Active(draws) if draws != 0) {
            return Err(message(false, "PictureCanvas is drawing"));
        }
        *recording = RecordingUse::Finished;
        Ok(())
    }

    pub(super) fn copy_when_idle<T>(&self, copy: impl FnOnce() -> T) -> Result<T, CallbackFailure> {
        let recording = super::lock(&self.recording);
        if matches!(*recording, RecordingUse::Active(draws) if draws != 0) {
            return Err(message(false, "PictureCanvas is drawing"));
        }
        Ok(copy())
    }

    pub(super) fn bitmap_inputs(&self) -> Vec<CanvasBitmap> {
        super::lock(&self.bitmaps).clone()
    }

    pub(super) fn take_bitmap_inputs(&self) -> Vec<CanvasBitmap> {
        std::mem::take(&mut *super::lock(&self.bitmaps))
    }
}
impl CanvasSubclass for State {
    fn retained_enclosing_object(&self)
        -> Result<Arc<dyn std::any::Any + Send + Sync>, CallbackFailure> {
        self.picture.upgrade().map(|picture| picture as Arc<dyn std::any::Any + Send + Sync>)
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "original PictureCanvas API argument lost its enclosing Picture")))
    }
    fn check_drawing_owner(&self, _sequence: Option<u64>) -> Result<(), CallbackFailure> {
        self.check_thread()?;
        if matches!(*super::lock(&self.recording), RecordingUse::Finished) {
            return Err(message(false, "PictureCanvas recording has ended"));
        }
        Ok(())
    }
    #[cfg(native_framework_libcore)]
    fn begin_drawing(&self, _sequence: Option<u64>) -> Result<Option<PictureDraw<'_>>, CallbackFailure> {
        self.check_thread()?;
        let mut recording = super::lock(&self.recording);
        match &mut *recording {
            RecordingUse::Active(draws) => {
                *draws += 1;
                Ok(Some(PictureDraw(self)))
            }
            RecordingUse::Finished => Err(message(false, "PictureCanvas recording has ended")),
        }
    }
    fn before_set_bitmap(&self) -> Result<(), CallbackFailure> {
        Err(message(true, "Cannot call setBitmap on a picture canvas"))
    }
    #[cfg(native_framework_libcore)]
    fn retain_bitmap_inputs(&self, inputs: &[CanvasBitmap]) {
        let mut recorded = super::lock(&self.bitmaps);
        for input in inputs {
            if !recorded.iter().any(|bitmap| Arc::ptr_eq(input, bitmap)) {
                recorded.push(input.clone());
            }
        }
    }
    #[cfg(native_framework_libcore)]
    fn before_draw_picture(&self, picture: &Picture) -> Result<(), CallbackFailure> {
        if std::ptr::eq(self.picture.as_ptr(), picture) {
            Err(message(
                true,
                "Cannot draw a picture into its recording canvas",
            ))
        } else {
            Ok(())
        }
    }
    fn on_hw_feature_in_sw_mode(&self, _default: bool) -> Result<bool, CallbackFailure> {
        self.uses_hardware.store(true, Ordering::Relaxed);
        Ok(false)
    }
}
/// The same software Canvas returned by Picture.beginRecording. Only this
/// outward lease strongly retains mPicture; the stored resident Canvas does not.
pub struct PictureCanvas {
    // Release the Canvas peer before the enclosing Picture allocation can retire.
    canvas: Arc<Canvas>,
    _picture: Arc<Picture>,
}
impl PictureCanvas {
    pub(super) fn new(canvas: Arc<Canvas>, picture: Arc<Picture>) -> Self {
        Self {
            canvas,
            _picture: picture,
        }
    }
    /// Borrow the same actual Canvas under this full enclosing-picture lease.
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }
}
impl std::ops::Deref for PictureCanvas {
    type Target = Canvas;
    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}
