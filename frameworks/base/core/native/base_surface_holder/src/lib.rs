// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/view/BaseSurfaceHolder.java
// Copyright (C) 2009 The Android Open Source Project

//! Original BaseSurfaceHolder field owner. Wallpaper's anonymous subclass only
//! supplies its actual hooks; Surface/frame/requested-size state is not copied
//! into that subclass or an APP SDK representation.
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use crate::native_surface::Surface;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, Weak};

/// Original anonymous-subclass hooks. The holder's inward binding is weak;
/// enclosing Engine and accepted outward callbacks keep the actual class alive.
pub trait Hooks: Send + Sync {
    /// Wallpaper's selected anonymous setFixedSize override, before the base
    /// requested dimensions commit. Ordinary base setters do not call this.
    fn check_fixed_size(&self) -> Result<(), CallbackFailure>;
    /// Original onRelayoutContainer, after the requested size commits.
    fn on_relayout_container(&self) -> Result<(), CallbackFailure>;
    /// Original onUpdateSurface, after format/type commits.
    fn on_update_surface(&self) -> Result<(), CallbackFailure>;
}

/// Same original SurfaceHolder.Callback object, retained in mCallbacks.
pub trait Callback: Send + Sync {
    /// Original surfaceCreated callback.
    fn surface_created(&self, holder: &Arc<BaseSurfaceHolder>) -> Result<(), CallbackFailure>;
    /// Original surfaceChanged callback.
    fn surface_changed(&self, holder: &Arc<BaseSurfaceHolder>, format: i32,
        width: i32, height: i32) -> Result<(), CallbackFailure>;
    /// Original surfaceDestroyed callback.
    fn surface_destroyed(&self, holder: &Arc<BaseSurfaceHolder>) -> Result<(), CallbackFailure>;
    /// Original `instanceof SurfaceHolder.Callback2` at the redraw call site.
    /// Ordinary Callback implementations do not implement that interface.
    fn redraw_callback(&self) -> Option<&dyn Callback2> { None }
}

/// The original extended SurfaceHolder callback, not a separate holder/list.
pub trait Callback2: Send + Sync {
    /// Original synchronous surfaceRedrawNeeded on that same callback object.
    fn surface_redraw_needed(&self, holder: &Arc<BaseSurfaceHolder>) -> Result<(), CallbackFailure>;
}

struct Requests { width: i32, height: i32, format: i32, kind: i32 }
struct CallbackFields {
    objects: Vec<Arc<dyn Callback>>,
    gotten: Option<Vec<Arc<dyn Callback>>>,
    have_gotten: bool,
}

/// Original holder allocation. Its same Surface and mutable frame survive all
/// field getter calls. The hardware drawing interval remains Surface's owner;
/// selected ImageWallpaper draws on getSurface(), not holder.lockCanvas().
pub struct BaseSurfaceHolder {
    /// Original public mSurfaceLock. Engine.updateSurface takes this same
    /// reentrant lock over relayout/Surface publication, rather than an APP
    /// lock or a lock belonging to the current native window generation.
    pub surface_lock: ReentrantMutex<()>,
    surface: Arc<Surface>,
    frame: Arc<Mutex<Rect>>,
    requests: Mutex<Requests>,
    callbacks: Mutex<CallbackFields>,
    hooks: Mutex<Option<Weak<dyn Hooks>>>,
}
impl BaseSurfaceHolder {
    /// Original field initializers, before the anonymous subclass sets format.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { surface_lock: ReentrantMutex::new(()), surface: Surface::new(),
            frame: Arc::new(Mutex::new(Rect::default())),
            requests: Mutex::new(Requests { width: -1, height: -1, format: -1, kind: -1 }),
            callbacks: Mutex::new(CallbackFields { objects: Vec::new(), gotten: None,
                have_gotten: false }), hooks: Mutex::new(None) })
    }
    /// Binds the actual constructed anonymous subclass, not another holder.
    pub fn bind_hooks(&self, hooks: &Arc<dyn Hooks>) {
        let previous = self.hooks.lock().unwrap().replace(Arc::downgrade(hooks));
        drop(previous);
    }
    /// Original anonymous initializer writes mRequestedFormat directly without
    /// calling onUpdateSurface while mCaller is still uninitialized.
    pub fn initialize_requested_format(&self, format: i32) {
        self.requests.lock().unwrap().format = format;
    }
    fn hooks(&self) -> Result<Arc<dyn Hooks>, CallbackFailure> {
        self.hooks.lock().unwrap().as_ref().and_then(Weak::upgrade).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "BaseSurfaceHolder lost its actual anonymous-subclass hooks")))
    }
    /// Original getRequestedWidth.
    pub fn requested_width(&self) -> i32 { self.requests.lock().unwrap().width }
    /// Original getRequestedHeight.
    pub fn requested_height(&self) -> i32 { self.requests.lock().unwrap().height }
    /// Original getRequestedFormat.
    pub fn requested_format(&self) -> i32 { self.requests.lock().unwrap().format }
    /// Original getRequestedType.
    pub fn requested_type(&self) -> i32 { self.requests.lock().unwrap().kind }
    /// Original setFixedSize: commit both fields before the actual virtual call;
    /// a call failure keeps that partial state and equal sizes do not retry.
    pub fn set_fixed_size(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let changed = {
            let mut fields = self.requests.lock().unwrap();
            if fields.width == width && fields.height == height { false } else {
                fields.width = width;
                fields.height = height;
                true
            }
        };
        if changed { self.hooks()?.on_relayout_container()?; }
        Ok(())
    }
    /// Dispatches the actual Wallpaper anonymous override before entering the
    /// original BaseSurfaceHolder body. setSizeFromLayout does not use this
    /// method, matching its direct requested-field writes in Java.
    pub fn set_fixed_size_from_subclass(&self, width: i32, height: i32)
        -> Result<(), CallbackFailure> {
        self.hooks()?.check_fixed_size()?;
        self.set_fixed_size(width, height)
    }
    /// Original setSizeFromLayout and its conditional onRelayoutContainer.
    pub fn set_size_from_layout(&self) -> Result<(), CallbackFailure> {
        self.set_fixed_size(-1, -1)
    }
    /// Original setFormat, with the write before the actual virtual callback.
    pub fn set_format(&self, format: i32) -> Result<(), CallbackFailure> {
        let changed = {
            let mut fields = self.requests.lock().unwrap();
            if fields.format == format { false } else { fields.format = format; true }
        };
        if changed { self.hooks()?.on_update_surface()?; }
        Ok(())
    }
    /// Original setType normalizes deprecated HARDWARE/GPU only, then accepts
    /// NORMAL/PUSH_BUFFERS and calls the actual update hook after the write.
    pub fn set_type(&self, kind: i32) -> Result<(), CallbackFailure> {
        let kind = if kind == 1 || kind == 2 { 0 } else { kind };
        if kind != 0 && kind != 3 { return Ok(()); }
        let changed = {
            let mut fields = self.requests.lock().unwrap();
            if fields.kind == kind { false } else { fields.kind = kind; true }
        };
        if changed { self.hooks()?.on_update_surface()?; }
        Ok(())
    }
    /// Original getSurface returns the same field object.
    pub fn surface(&self) -> &Arc<Surface> { &self.surface }
    /// Original getSurfaceFrame returns the same mutable Rect.
    pub fn surface_frame(&self) -> &Arc<Mutex<Rect>> { &self.frame }
    /// Original setSurfaceFrameSize writes left/top=0 and right/bottom directly.
    pub fn set_surface_frame_size(&self, width: i32, height: i32) {
        let mut frame = self.frame.lock().unwrap();
        frame.left = 0;
        frame.top = 0;
        frame.right = width;
        frame.bottom = height;
    }
    /// Original addCallback uses same object data identity, never trait vtables.
    pub fn add_callback(&self, callback: Arc<dyn Callback>) {
        let mut fields = self.callbacks.lock().unwrap();
        if !fields.objects.iter().any(|old| same_callback(old, &callback)) {
            fields.objects.push(callback);
        }
    }
    /// Original removeCallback. Foreign final release is outside the Rust field
    /// guard; the prior getCallbacks array is deliberately not invalidated.
    pub fn remove_callback(&self, callback: &Arc<dyn Callback>) {
        let removed = {
            let mut fields = self.callbacks.lock().unwrap();
            fields.objects.iter().position(|old| same_callback(old, callback))
                .map(|index| fields.objects.remove(index))
        };
        drop(removed);
    }
    /// Original cached getCallbacks array semantics: additions/removals do not
    /// affect this snapshot until ungetCallbacks clears mHaveGottenCallbacks.
    pub fn get_callbacks(&self) -> Option<Vec<Arc<dyn Callback>>> {
        let (result, retired) = {
            let mut fields = self.callbacks.lock().unwrap();
            if fields.have_gotten { return fields.gotten.clone(); }
            let snapshot = (!fields.objects.is_empty()).then(|| fields.objects.clone());
            let retired = std::mem::replace(&mut fields.gotten, snapshot);
            fields.have_gotten = true;
            (fields.gotten.clone(), retired)
        };
        drop(retired);
        result
    }
    /// Original ungetCallbacks does not clear the cached array or its objects.
    pub fn unget_callbacks(&self) { self.callbacks.lock().unwrap().have_gotten = false; }
}
fn same_callback(first: &Arc<dyn Callback>, second: &Arc<dyn Callback>) -> bool {
    std::ptr::eq(Arc::as_ptr(first) as *const (), Arc::as_ptr(second) as *const ())
}
