// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/wallpaper/WallpaperService.java
// Copyright (C) 2009 The Android Open Source Project

//! Pure WallpaperService/Engine SDK calls on constructor-issued References.
//! This module is an APP representation, not Framework state or a Binder owner.
#[path = "sdk_abi.rs"] mod abi;
#[path = "declaration_client.rs"] mod declaration;
pub use declaration::{WallpaperEngineCallbacks, WallpaperServiceCallbacks};
pub use abi::{WallpaperServiceReference, EngineReference, EngineSubclassReference,
    ServiceVirtualReference, SurfaceHolderReference, SurfaceReference,
    CanvasReference, RectReference};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, MessageQueue};
use std::{ffi::c_void, mem::MaybeUninit};
use binder::unstable_api::new_spibinder;

extern "C" {
    fn native_wallpaper_service_sdk_new(output: *mut WallpaperServiceReference) -> *mut c_void;
    fn native_wallpaper_engine_sdk_new(service: *const Reference,
        output: *mut EngineReference) -> *mut c_void;
    fn native_recording_canvas_sdk_max_bitmap_size(output: *mut i32) -> *mut c_void;
}
fn result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

/// Same original WallpaperService superclass object in the shared Framework.
#[derive(Clone)]
pub struct WallpaperService(WallpaperServiceReference);
impl WallpaperService {
    /// Original superclass constructor, before subclass final fields/attach.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_wallpaper_service_sdk_new(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Plain same-superclass root used by the existing Service constructor facts.
    pub fn as_reference(&self) -> &Reference { self.0.object.as_reference() }
    /// Original ImageWallpaper's super.onCreate call, not its worker constructor.
    pub fn on_create(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.on_create)(self.0.object.as_ptr()) })
    }
    /// Original superclass active-engine destruction and background-thread tail.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.on_destroy)(self.0.object.as_ptr()) })
    }
    /// Original final onBind returns a new wrapper Binder, never a cached one.
    pub fn on_bind(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        result(unsafe { (self.0.on_bind)(self.0.object.as_ptr(), &mut output) })?;
        unsafe { new_spibinder(output.cast()) }.ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "WallpaperService.onBind owner omitted its actual Binder")))
    }
    /// Original default onProvideEngineLooper; Image uses it only without mWorker.
    pub fn provide_engine_looper(&self) -> Result<MessageQueue, CallbackFailure> {
        let mut output = std::ptr::null();
        result(unsafe { (self.0.provide_engine_looper)(self.0.object.as_ptr(), &mut output) })?;
        Ok(unsafe { MessageQueue::from_owned_native_handle(output) })
    }
}

/// Same Framework Engine superclass. Actual subclass state stays in the APP.
#[derive(Clone)]
pub struct Engine(EngineReference);
impl Engine {
    /// Original inner-class Engine constructor over the same Service.
    pub fn new(service: &WallpaperService) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_wallpaper_engine_sdk_new(service.as_reference(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Exact constructor superclass to return with the actual APP subclass.
    pub fn as_reference(&self) -> &Reference { self.0.object.as_reference() }
    /// Holds this original superclass across the Engine's worker callbacks.
    pub fn shared_reference(&self) -> native_application_abi::SharedReference {
        self.0.object.clone()
    }
    /// Original hidden setter used before CanvasEngine.onCreate.
    pub fn set_fixed_size_allowed(&self, value: bool) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.set_fixed_size_allowed)(self.0.object.as_ptr(),value) })
    }
    /// Original hidden show-for-all-users setter, same mWindowFlags.
    pub fn set_show_for_all_users(&self, value: bool) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.set_show_for_all_users)(self.0.object.as_ptr(),value) })
    }
    /// Original offset notification flag/change message.
    pub fn set_offset_notifications_enabled(&self, value: bool) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.set_offset_notifications_enabled)(self.0.object.as_ptr(),value) })
    }
    /// Original nullable display context, not the enclosing Service's base.
    pub fn display_context(&self) -> Result<Option<native_application_abi::Context>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        result(unsafe { (self.0.display_context)(self.0.object.as_ptr(),&mut present,output.as_mut_ptr()) })?;
        Ok(present.then(|| unsafe { output.assume_init() }))
    }
    /// Same original holder, retained independently across actual callbacks.
    pub fn surface_holder(&self) -> Result<SurfaceHolder, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { (self.0.surface_holder)(self.0.object.as_ptr(),output.as_mut_ptr()) })?;
        Ok(SurfaceHolder(unsafe { output.assume_init() }))
    }
    /// Original attached wrapper's mWhich; unbound dereference remains an error.
    pub fn wallpaper_flags(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        result(unsafe { (self.0.wallpaper_flags)(self.0.object.as_ptr(),&mut output) })?;
        Ok(output)
    }
    /// Original hidden deferred/immediate engine-shown protocol.
    pub fn report_engine_shown(&self, wait: bool) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.report_engine_shown)(self.0.object.as_ptr(),wait) })
    }
    /// Original loop and its mandatory SYSTEM-colors/dimming tail. Empty
    /// lists do not bypass WallpaperManager lookup or its original failure.
    pub fn notify_local_colors_changed(&self, regions: &[native_application_abi::SharedReference], colors: &[Reference])
        -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.notify_local_colors_changed)(self.0.object.as_ptr(),
            regions.as_ptr().cast(), regions.len(), colors.as_ptr(), colors.len()) })
    }
    /// Before any callback/queue registration promote its SAME whole Service.
    /// The outward root must outlive APP callback/foreign destructor return.
    pub fn retained_service(&self) -> Result<SharedReference, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { (self.0.retained_service)(self.0.object.as_ptr(),output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
}

/// Original holder SDK view, retaining its mutable frame/Surface identities.
#[repr(transparent)]
#[derive(Clone)]
pub struct SurfaceHolder(SurfaceHolderReference);
impl SurfaceHolder {
    /// Original fixed-size check and shared Handler update.
    pub fn set_fixed_size(&self,width:i32,height:i32) -> Result<(),CallbackFailure> {
        result(unsafe { (self.0.set_fixed_size)(self.0.object.as_ptr(),width,height) })
    }
    /// Same Surface object, not a copied native window lease.
    pub fn surface(&self) -> Result<Surface,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        result(unsafe { (self.0.surface)(self.0.object.as_ptr(),output.as_mut_ptr()) })?;
        Ok(Surface(unsafe { output.assume_init() }))
    }
    /// Same mutable mSurfaceFrame object returned by getSurfaceFrame.
    pub fn surface_frame(&self) -> Result<Rect,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        result(unsafe { (self.0.surface_frame)(self.0.object.as_ptr(),output.as_mut_ptr()) })?;
        Ok(Rect(unsafe { output.assume_init() }))
    }
}
/// Original Rect object SDK view.
#[derive(Clone)]
pub struct Rect(RectReference);
impl Rect {
    /// Same mutable Rect.width value.
    pub fn width(&self)->i32 { unsafe { (self.0.width)(self.0.object.as_ptr()) } }
    /// Same mutable Rect.height value.
    pub fn height(&self)->i32 { unsafe { (self.0.height)(self.0.object.as_ptr()) } }
}
/// Original Surface object SDK view.
#[derive(Clone)]
pub struct Surface(SurfaceReference);
impl Surface {
    /// Selects the real Surface lockHardwareCanvas/wide-gamut overload.
    pub fn lock_hardware_canvas(&self, wide_color: bool) -> Result<Canvas<'_>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { (self.0.lock_hardware_canvas)(self.0.object.as_ptr(), wide_color, output.as_mut_ptr()) })?;
        Ok(Canvas { surface: self, reference: unsafe { output.assume_init() } })
    }
    /// Original Image unload releases this Surface's shared HWUI context.
    pub fn hwui_destroy(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.hwui_destroy)(self.0.object.as_ptr()) })
    }
}
/// A recording on the issuing Surface. Only explicit post ends and presents it.
pub struct Canvas<'a> { surface: &'a Surface, reference: CanvasReference }
impl Canvas<'_> {
    /// Original RecordingCanvas.MAX_BITMAP_SIZE, initialized by the same
    /// shared class/pool before reading its captured SystemProperties value.
    pub fn max_bitmap_size() -> Result<i32, CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_recording_canvas_sdk_max_bitmap_size(&mut output) })?;
        Ok(output)
    }
    /// Original selected drawBitmap overload with null source/null Paint.
    pub fn draw_bitmap(&self, bitmap: &native_bitmap_client::Bitmap, destination: &Rect) -> Result<(), CallbackFailure> {
        result(unsafe { (self.reference.draw_bitmap)(self.surface.0.object.as_ptr(),
            self.reference.object.as_ptr(), bitmap.as_reference(), &destination.0) })
    }

    /// Ends and presents the same recording using the original Surface.
    pub fn unlock_and_post(self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.surface.0.unlock_canvas_and_post)(self.surface.0.object.as_ptr(), &self.reference) })
    }
}
