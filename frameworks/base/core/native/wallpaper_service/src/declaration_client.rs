// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/wallpaper/WallpaperService.java
// Copyright (C) 2009 The Android Open Source Project

//! Typed binding of WallpaperService virtuals and their actual Engine subclass.
use super::{Engine, EngineSubclassReference, ServiceVirtualReference, SurfaceHolder, SurfaceHolderReference};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, MessageQueue};
use std::{
    ffi::c_void,
    mem::{size_of, ManuallyDrop},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Weak},
};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original WallpaperService virtuals callable on its selected engine worker.
pub trait WallpaperServiceCallbacks: Send + Sync + 'static {
    /// Original onProvideEngineLooper and its actual nullable queue.
    fn provide_engine_looper(&self) -> Result<Option<MessageQueue>>;

    /// Original onCreateEngine returning the subclass paired with its superclass.
    fn create_engine(self: &Arc<Self>) -> Result<Option<EngineSubclassReference>>;
}

/// Original Engine virtuals and the actual constructor-issued SurfaceHolder.
pub trait WallpaperEngineCallbacks: Send + Sync + 'static {
    /// This declared object's original Engine superclass.
    fn engine(&self) -> &Engine;

    /// Original onCreate with this Engine's holder before its first draw.
    fn on_create(self: &Arc<Self>, holder: &SurfaceHolder) -> Result<()>;

    /// Original onDestroy after the owner's surface and window teardown calls.
    fn on_destroy(self: &Arc<Self>) -> Result<()>;

    /// Original surface format and size notification.
    fn on_surface_changed(self: &Arc<Self>, _holder: &SurfaceHolder, _format: i32, _width: i32, _height: i32)
        -> Result<()> { Ok(()) }

    /// Original surface creation notification.
    fn on_surface_created(self: &Arc<Self>, _holder: &SurfaceHolder) -> Result<()> { Ok(()) }

    /// Original surface destruction notification.
    fn on_surface_destroyed(self: &Arc<Self>, _holder: &SurfaceHolder) -> Result<()> { Ok(()) }

    /// Original redraw request from the same SurfaceHolder.
    fn on_surface_redraw_needed(self: &Arc<Self>, _holder: &SurfaceHolder) -> Result<()> { Ok(()) }

    /// Original offset, step and pixel values delivered by the wrapper.
    fn on_offsets_changed(self: &Arc<Self>, _x: f32, _y: f32, _x_step: f32, _y_step: f32,
        _x_pixels: i32, _y_pixels: i32) -> Result<()> { Ok(()) }

    /// Original zoom-out preference of the declared Engine.
    const SHOULD_ZOOM_OUT_WALLPAPER: bool;

    /// Original policy for waiting on the Engine's first frame.
    const SHOULD_WAIT_FOR_ENGINE_SHOWN: bool;

    /// Original local color extraction support flag.
    const SUPPORTS_LOCAL_COLOR_EXTRACTION: bool;
}

impl ServiceVirtualReference {
    /// Records the actual Service's weak worker binding. Framework retains the
    /// full ServiceRecord and its image through each virtual invocation.
    pub fn for_service<T: WallpaperServiceCallbacks>(service: &Arc<T>) -> Self {
        Self {
            struct_size: size_of::<Self>() as u32,
            reserved: 0,
            binding: shared_reference(Arc::new(Arc::downgrade(service))),
            provide_engine_looper: provide_engine_looper::<T>,
            create_engine: create_engine::<T>,
        }
    }
}

impl EngineSubclassReference {
    /// Returns the original Engine superclass and its typed subclass together.
    pub fn for_engine<T: WallpaperEngineCallbacks>(subclass: Arc<T>) -> Self {
        let superclass = subclass.engine().shared_reference();
        Self {
            struct_size: size_of::<Self>() as u32,
            reserved: 0,
            superclass,
            object: shared_reference(subclass),
            on_create: on_create::<T>,
            on_destroy: on_destroy::<T>,
            on_surface_changed: on_surface_changed::<T>,
            on_surface_created: on_surface_created::<T>,
            on_surface_destroyed: on_surface_destroyed::<T>,
            on_surface_redraw_needed: on_surface_redraw_needed::<T>,
            should_zoom_out_wallpaper: flag(T::SHOULD_ZOOM_OUT_WALLPAPER),
            should_wait_for_engine_shown: flag(T::SHOULD_WAIT_FOR_ENGINE_SHOWN),
            supports_local_color_extraction: flag(T::SUPPORTS_LOCAL_COLOR_EXTRACTION),
            on_offsets_changed: on_offsets_changed::<T>,
        }
    }
}

fn shared_reference<T: Send + Sync + 'static>(value: Arc<T>) -> SharedReference {
    unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(value).cast(), retain::<T>, release::<T>,
    )) }
}

// API: M:android.service.wallpaper.WallpaperService#onCreateEngine()
unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.service.wallpaper.WallpaperService#onCreateEngine()
unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

fn invoke(call: impl FnOnce() -> Result<()>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Wallpaper callback panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn live_service<T: WallpaperServiceCallbacks>(data: *const c_void) -> Result<Arc<T>> {
    unsafe { (&*data.cast::<Weak<T>>()).upgrade() }.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe, "Native WallpaperService virtual reached a retired Service",
    )))
}

// API: M:android.service.wallpaper.WallpaperService#onProvideEngineLooper()
unsafe extern "C" fn provide_engine_looper<T: WallpaperServiceCallbacks>(
    data: *const c_void, present: *mut bool, output: *mut *const c_void,
) -> *mut c_void {
    invoke(|| {
        let queue = unsafe { live_service::<T>(data)? }.provide_engine_looper()?;
        unsafe { present.write(queue.is_some()) };
        if let Some(queue) = queue { unsafe { output.write(queue.into_owned_native_handle()) }; }
        Ok(())
    })
}

// API: M:android.service.wallpaper.WallpaperService#onCreateEngine()
unsafe extern "C" fn create_engine<T: WallpaperServiceCallbacks>(
    data: *const c_void, present: *mut bool, output: *mut EngineSubclassReference,
) -> *mut c_void {
    invoke(|| {
        let engine = unsafe { live_service::<T>(data)? }.create_engine()?;
        unsafe { present.write(engine.is_some()) };
        if let Some(engine) = engine { unsafe { output.write(engine) }; }
        Ok(())
    })
}

// The owner retains the original Arc and holder through the complete callback.
unsafe fn with_holder<T: WallpaperEngineCallbacks>(
    data: *const c_void, holder: *const SurfaceHolderReference,
    call: impl FnOnce(&Arc<T>, &SurfaceHolder) -> Result<()>,
) -> *mut c_void {
    invoke(|| {
        let engine = ManuallyDrop::new(unsafe { Arc::from_raw(data.cast::<T>()) });
        let holder = unsafe { &*holder.cast::<SurfaceHolder>() };
        call(&engine, holder)
    })
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onCreate(android.view.SurfaceHolder)
unsafe extern "C" fn on_create<T: WallpaperEngineCallbacks>(data: *const c_void, holder: *const SurfaceHolderReference)
    -> *mut c_void {
    unsafe { with_holder::<T>(data, holder, T::on_create) }
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onDestroy()
unsafe extern "C" fn on_destroy<T: WallpaperEngineCallbacks>(data: *const c_void) -> *mut c_void {
    invoke(|| {
        let engine = ManuallyDrop::new(unsafe { Arc::from_raw(data.cast::<T>()) });
        T::on_destroy(&engine)
    })
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onSurfaceChanged(android.view.SurfaceHolder,int,int,int)
unsafe extern "C" fn on_surface_changed<T: WallpaperEngineCallbacks>(data: *const c_void,
    holder: *const SurfaceHolderReference, format: i32, width: i32, height: i32) -> *mut c_void {
    unsafe { with_holder::<T>(data, holder, |engine, holder| engine.on_surface_changed(holder, format, width, height)) }
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onSurfaceCreated(android.view.SurfaceHolder)
unsafe extern "C" fn on_surface_created<T: WallpaperEngineCallbacks>(data: *const c_void,
    holder: *const SurfaceHolderReference) -> *mut c_void {
    unsafe { with_holder::<T>(data, holder, T::on_surface_created) }
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onSurfaceDestroyed(android.view.SurfaceHolder)
unsafe extern "C" fn on_surface_destroyed<T: WallpaperEngineCallbacks>(data: *const c_void,
    holder: *const SurfaceHolderReference) -> *mut c_void {
    unsafe { with_holder::<T>(data, holder, T::on_surface_destroyed) }
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onSurfaceRedrawNeeded(android.view.SurfaceHolder)
unsafe extern "C" fn on_surface_redraw_needed<T: WallpaperEngineCallbacks>(data: *const c_void,
    holder: *const SurfaceHolderReference) -> *mut c_void {
    unsafe { with_holder::<T>(data, holder, T::on_surface_redraw_needed) }
}

// API: M:android.service.wallpaper.WallpaperService.Engine#onOffsetsChanged(float,float,float,float,int,int)
unsafe extern "C" fn on_offsets_changed<T: WallpaperEngineCallbacks>(data: *const c_void, x: f32, y: f32,
    x_step: f32, y_step: f32, x_pixels: i32, y_pixels: i32) -> *mut c_void {
    invoke(|| {
        let engine = ManuallyDrop::new(unsafe { Arc::from_raw(data.cast::<T>()) });
        engine.on_offsets_changed(x, y, x_step, y_step, x_pixels, y_pixels)
    })
}

fn flag(value: bool) -> unsafe extern "C" fn(*const c_void) -> bool {
    if value { flag_value::<true> } else { flag_value::<false> }
}

// API: M:android.service.wallpaper.WallpaperService.Engine#shouldZoomOutWallpaper()
unsafe extern "C" fn flag_value<const VALUE: bool>(_: *const c_void) -> bool {
    VALUE
}
