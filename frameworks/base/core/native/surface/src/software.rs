// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Surface.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Surface.CompatibleCanvas and software lock/unlock under Surface.mLock.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_canvas::{Canvas, CanvasSubclass};
use std::ops::Deref;
use crate::native_surface_exception::out_of_resources as surface_out_of_resources;
pub(super) struct CompatibleCanvas {
    pub(super) surface: Weak<Surface>,
    pub(super) original_matrix: Mutex<Option<Matrix>>,
}
impl CanvasSubclass for CompatibleCanvas {
    fn retained_enclosing_object(&self)
        -> Result<Arc<dyn std::any::Any + Send + Sync>, CallbackFailure> {
        self.surface.upgrade().map(|surface| surface as Arc<dyn std::any::Any + Send + Sync>)
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "original CompatibleCanvas API argument lost its enclosing Surface")))
    }
    fn drawing_sequence(&self) -> Option<u64> {
        let surface = self.surface.upgrade()?;
        let locked = surface.locked.lock().unwrap();
        locked.as_ref().map(|window| window.drawing_sequence)
    }

    fn check_drawing_owner(&self, sequence: Option<u64>) -> Result<(), CallbackFailure> {
        let surface = self.surface.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locked = surface.locked.lock().unwrap();
        let thread = locked.as_ref().filter(|window| Some(window.drawing_sequence) == sequence)
            .map(|window| window.drawing_thread);
        match thread {
            Some(thread) if thread == std::thread::current().id() => Ok(()),
            Some(_) => Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)),
            None => Err(native_throwable_sdk::illegal_state_message(Some(
                &"Surface Canvas is not locked".to_utf16_vec()))),
        }
    }
    unsafe fn set_matrix(&self, canvas: &Canvas, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        let surface = self.surface.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let compatible = surface.compatible_matrix.lock().unwrap();
        let original = self.original_matrix.lock().unwrap();
        let use_super = compatible.is_none() || original.is_none()
            || matrix.as_ref().map_or(false, |matrix|
                original.as_ref().expect("original mOrigMatrix present").equals(matrix));
        if use_super {
            drop(original); drop(compatible); return canvas.set_matrix_super(matrix);
        }
        let mut composed = Matrix::copy_of(compatible.as_ref());
        drop(original); drop(compatible);
        let matrix = matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        composed.pre_concat(matrix);
        canvas.set_matrix_super(Some(&mut composed))
    }
    unsafe fn get_matrix(&self, canvas: &Canvas, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        let matrix = matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        canvas.get_matrix_into_super(Some(matrix))?;
        let mut original = self.original_matrix.lock().unwrap();
        if original.is_none() { *original = Some(Matrix::new()); }
        original.as_mut().expect("original mOrigMatrix allocated").set(matrix);
        Ok(())
    }
}
/// SAME Surface.mCanvas; escaping references retain its original enclosing Surface.
#[derive(Clone)]
pub struct SurfaceCanvasReference { canvas: Arc<Canvas>, _surface: Arc<Surface>, drawing_sequence: u64 }
impl Deref for SurfaceCanvasReference {
    type Target = Canvas;
    fn deref(&self) -> &Canvas { &self.canvas }
}
impl SurfaceCanvasReference {
    /// Original Canvas object identity, not native device identity.
    pub fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.canvas, &other.canvas) }
}
impl Surface {
    /// Original released/double-lock/dirty/locked strong order on the same mLock.
    /// # Safety
    /// The original caller retains this Surface and serializes its locked Canvas.
    pub unsafe fn lock_canvas(&self, dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>)
        -> Result<SurfaceCanvasReference, CallbackFailure> {
        let _lock = self.monitor.enter();
        self.check_not_released()?;
        if self.locked.lock().unwrap().is_some() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Surface was already locked".to_utf16_vec())));
        }
        let pointer = self.state.lock().unwrap().native.as_ref().expect("original checkNotReleased").0.as_ptr();
        let mut damage = dirty.map(|dirty| {
            let rect = *dirty.lock().unwrap(); [rect.left, rect.top, rect.right, rect.bottom]
        });
        let mut failure = 0;
        let locked = native_surface_lock_canvas(pointer, self.canvas.native_handle(),
            damage.as_mut().map_or(std::ptr::null_mut(), |rect| rect.as_mut_ptr()), &mut failure);
        if failure < 0 { return Err(if failure == -12 { surface_out_of_resources(None) }
            else { native_throwable_sdk::illegal_argument_message(None) }); }
        if let (Some(dirty), Some(rect)) = (dirty, damage) {
            *dirty.lock().unwrap() = crate::native_rect::Rect { left: rect[0], top: rect[1], right: rect[2], bottom: rect[3] };
        }
        let drawing_sequence = self.next_canvas_sequence.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *self.locked.lock().unwrap() = Some(LockedWindow {
            native: NonNull::new(locked).expect("successful nativeLockCanvas returns owned Surface"),
            drawing_thread: std::thread::current().id(),
            drawing_sequence,
        });
        Ok(SurfaceCanvasReference { canvas: self.canvas.clone(), drawing_sequence,
            _surface: self.self_weak.upgrade().expect("same original caller Surface") })
    }
    /// Original software branch identity/warning/zero checks and finally release.
    /// # Safety
    /// Same locked interval, same actual Canvas/source and serialized Surface caller.
    pub unsafe fn unlock_canvas_and_post(&self, canvas: Option<&SurfaceCanvasReference>)
        -> Result<(), CallbackFailure> {
        let _lock = self.monitor.enter();
        self.check_not_released()?;
        let hwui = self.hwui.lock().unwrap().clone();
        if let Some(hwui) = hwui {
            let drawing = canvas.map(|canvas| DrawingCanvas::Raster(canvas));
            return hwui.unlock_and_post(drawing.as_ref());
        }
        let locked = {
            let lock = self.locked.lock().unwrap();
            let matches = canvas.is_some_and(|canvas| Arc::ptr_eq(&canvas.canvas, &self.canvas)
                && lock.as_ref().is_none_or(|lock| lock.drawing_sequence == canvas.drawing_sequence));
            matches.then(|| lock.as_ref().map_or(std::ptr::null_mut(), |window| window.native.as_ptr()))
        }.ok_or_else(|| {
            native_throwable_sdk::illegal_argument_message(Some(
                &"canvas object must be the same instance that was previously returned by lockCanvas"
                    .to_utf16_vec()))
        })?;
        let current = self.state.lock().unwrap().native.as_ref().map_or(std::ptr::null_mut(), |native| native.0.as_ptr());
        if current != locked {
            crate::native_log_output::warning(0, "Surface", &format!(
                "WARNING: Surface's mNativeObject (0x{:x}) != mLockedObject (0x{:x})", current as usize, locked as usize));
        }
        if locked.is_null() { return Err(native_throwable_sdk::illegal_state_message(Some(
            &"Surface was not locked".to_utf16_vec()))); }
        let failure = native_surface_unlock_canvas_and_post(locked, self.canvas.native_handle());
        // Original field is visible through nativeRelease; clear only on return.
        ANativeWindow_release(locked);
        self.locked.lock().unwrap().take();
        if failure < 0 { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        Ok(())
    }
}
extern "C" {
    // ABI-INTEROP: nativeLockCanvas
    fn native_surface_lock_canvas(window: *mut c_void, canvas: *mut c_void, dirty: *mut i32, failure: *mut i32) -> *mut c_void;
    // ABI-INTEROP: nativeUnlockCanvasAndPost
    fn native_surface_unlock_canvas_and_post(window: *mut c_void, canvas: *mut c_void) -> i32;
}

