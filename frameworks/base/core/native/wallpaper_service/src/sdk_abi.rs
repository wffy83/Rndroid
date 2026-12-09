// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/wallpaper/WallpaperService.java
// Copyright (C) 2009 The Android Open Source Project

//! Original WallpaperService/Engine SDK object representations. No APP reads
//! Framework owner layout or links its state. Constructor roots are plain
//! allocating-owner References; actual virtuals retain a separate subclass.
use native_application_abi::{Context, Reference, SharedReference};
use std::ffi::c_void;

/// Constructor-issued same WallpaperService field owner. AT validates and
/// adopts object, while an APP keeps this table for real superclass calls.
#[repr(C)]
#[derive(Clone)]
pub struct WallpaperServiceReference {
    /// Same original Framework superclass allocation, not the APP Service.
    pub object: SharedReference,
    /// Original WallpaperService.onCreate, including its real background thread.
    pub on_create: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Original WallpaperService.onDestroy and active-engine/thread tail.
    pub on_destroy: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Original final onBind ignores Intent and creates a new wrapper each call.
    /// Success transfers one AIBinder strong; error leaves output untouched.
    pub on_bind: unsafe extern "C" fn(*const c_void, *mut *mut c_void) -> *mut c_void,
    /// Default onProvideEngineLooper over this attached Service's actual mBase.
    /// Success transfers its existing Looper's owned queue lease.
    pub provide_engine_looper: unsafe extern "C" fn(*const c_void, *mut *const c_void) -> *mut c_void,
}

/// Same original mutable Rect. Its field owner remains in Framework; no APP
/// snapshot is substituted for BaseSurfaceHolder.mSurfaceFrame.
#[repr(C)]
#[derive(Clone)]
pub struct RectReference {
    /// Same allocating-owner Rect lease.
    pub object: Reference,
    /// Original Rect.width; no fresh WindowMetrics query.
    pub width: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original Rect.height.
    pub height: unsafe extern "C" fn(*const c_void) -> i32,
}

/// Original Canvas/RecordingCanvas object and selected drawBitmap overload.
#[repr(C)]
#[derive(Clone)]
pub struct CanvasReference {
    /// Exact canvas returned by this Surface's current hardware lock.
    pub object: Reference,
    /// Actual drawBitmap(Bitmap, null Rect, same destination Rect, null Paint).
    /// Bitmap and Rect are constructor-issued object leases, borrowed through
    /// synchronous native drawing; neither pointer escapes into a new owner.
    pub draw_bitmap: unsafe extern "C" fn(*const c_void, *const c_void, *const Reference,
        *const RectReference) -> *mut c_void,
}

/// Same original Surface, held by BaseSurfaceHolder rather than APP state.
#[repr(C)]
#[derive(Clone)]
pub struct SurfaceReference {
    /// Retained original Surface; no raw ANativeWindow owns this SDK object.
    pub object: Reference,
    /// Original hardware canvas lock, selecting the actual wide-color overload.
    pub lock_hardware_canvas: unsafe extern "C" fn(*const c_void, bool,
        *mut CanvasReference) -> *mut c_void,
    /// Original unlockCanvasAndPost checks this exact locked canvas identity.
    pub unlock_canvas_and_post: unsafe extern "C" fn(*const c_void,
        *const CanvasReference) -> *mut c_void,
    /// Original hidden Surface.hwuiDestroy used by ImageWallpaper unloading.
    pub hwui_destroy: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}

/// Exact BaseSurfaceHolder object issued by the Framework Engine constructor.
#[repr(C)]
#[derive(Clone)]
pub struct SurfaceHolderReference {
    /// Same original holder, never an APP Surface/size cache.
    pub object: SharedReference,
    /// Original fixed-size setter with its Engine preview/fixed-size check.
    pub set_fixed_size: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    /// Retains the holder's same Surface after constructor/surface changes.
    pub surface: unsafe extern "C" fn(*const c_void, *mut SurfaceReference) -> *mut c_void,
    /// Retains the SAME mutable surface frame, not dimensions copied at issuance.
    pub surface_frame: unsafe extern "C" fn(*const c_void, *mut RectReference) -> *mut c_void,
}

/// Constructor-issued Engine superclass APIs required by actual CanvasEngine.
#[repr(C)]
#[derive(Clone)]
pub struct EngineReference {
    /// Same Framework Engine field allocation. It holds only an inward weak
    /// enclosing-Service/virtual edge; outward tasks root the actual objects.
    pub object: native_application_abi::SharedReference,
    /// Original selected system-APP hidden setFixedSizeAllowed.
    pub set_fixed_size_allowed: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// Original selected system-APP hidden setShowForAllUsers.
    pub set_show_for_all_users: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// Original public setOffsetNotificationsEnabled on this Engine.
    pub set_offset_notifications_enabled: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// Original nullable display Context; output is written only for true
    /// presence, leaving it untouched on null or any original failure.
    pub display_context: unsafe extern "C" fn(*const c_void, *mut bool, *mut Context) -> *mut c_void,
    /// Original getSurfaceHolder, retaining the same holder object.
    pub surface_holder: unsafe extern "C" fn(*const c_void, *mut SurfaceHolderReference) -> *mut c_void,
    /// Original getWallpaperFlags dereferences the same attached wrapper.
    pub wallpaper_flags: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    /// Original selected hidden reportEngineShown(boolean).
    pub report_engine_shown: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// Original notifyLocalColorsChanged over nonnull borrowed lists. A zero
    /// loop count still queries SYSTEM WallpaperColors and updates dimming.
    /// Nonempty region/Parcelable tx5 is not part of the selected Image prefix
    /// and must retain an explicit failure until its real consumer is paired.
    pub notify_local_colors_changed: unsafe extern "C" fn(*const c_void,
        *const Reference, usize, *const Reference, usize) -> *mut c_void,
    /// Source-only lease for an escaping CanvasEngine operation: it retains
    /// the same Engine, wrapper and complete enclosing ServiceRecord/code.
    /// This is not a constructor Service capability or a resident class edge.
    /// The caller must acquire BEFORE enqueue/registration and retain through
    /// callback and foreign destructor return, not only at dequeue.
    pub retained_service: unsafe extern "C" fn(*const c_void, *mut SharedReference) -> *mut c_void,
}

/// Actual APP CanvasEngine subclass, returned by original onCreateEngine.
/// The Frame resident class adapter owns object; Framework Engine's reverse
/// callback facet is weak. No subclass is inferred from the manifest name.
#[repr(C)]
pub struct EngineSubclassReference {
    /// Exact scalar receipt checked before reading any later typed field.
    pub struct_size: u32,
    /// Must be zero; no cross-version compatibility form is supported.
    pub reserved: u32,
    /// Same superclass produced by the actual public Engine constructor.
    pub superclass: SharedReference,
    /// Same APP subclass allocation retained by the class adapter.
    pub object: SharedReference,
    /// Actual CanvasEngine.onCreate on original onProvideEngineLooper.
    pub on_create: unsafe extern "C" fn(*const c_void, *const SurfaceHolderReference) -> *mut c_void,
    /// Actual CanvasEngine.onDestroy and display/extractor unregister/cleanup.
    pub on_destroy: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Actual selected CanvasEngine.onSurfaceChanged.
    pub on_surface_changed: unsafe extern "C" fn(*const c_void,
        *const SurfaceHolderReference, i32, i32, i32) -> *mut c_void,
    /// Actual CanvasEngine.onSurfaceCreated.
    pub on_surface_created: unsafe extern "C" fn(*const c_void,
        *const SurfaceHolderReference) -> *mut c_void,
    /// Actual CanvasEngine.onSurfaceDestroyed; clears its original holder field.
    pub on_surface_destroyed: unsafe extern "C" fn(*const c_void,
        *const SurfaceHolderReference) -> *mut c_void,
    /// Actual onSurfaceRedrawNeeded -> original long-executor draw task.
    pub on_surface_redraw_needed: unsafe extern "C" fn(*const c_void,
        *const SurfaceHolderReference) -> *mut c_void,
    /// Original positive shouldZoomOutWallpaper override.
    pub should_zoom_out_wallpaper: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original positive shouldWaitForEngineShown override.
    pub should_wait_for_engine_shown: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original positive supportsLocalColorExtraction override.
    pub supports_local_color_extraction: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original ImageWallpaper page-count override, not generic Engine fields.
    pub on_offsets_changed: unsafe extern "C" fn(*const c_void,
        f32, f32, f32, f32, i32, i32) -> *mut c_void,
}

/// Original actual Service virtual method-table facet, separately from the
/// MainQueueLocalLease used only for onCreate/onBind/onDestroy. Wallpaper's
/// onCreateEngine runs on its supplied worker; it must not borrow a main Rc.
#[repr(C)]
#[derive(Clone)]
pub struct ServiceVirtualReference {
    /// Same exact receipt checked before borrowing any later method/Reference.
    pub struct_size: u32,
    /// Must be zero; no compatible fallback table.
    pub reserved: u32,
    /// APP-resident weak binding to the constructed ImageWallpaper. An active
    /// call already roots the actual whole ServiceRecord in Frame; this holder
    /// must not strongly point back through that Service into its field owner.
    pub binding: SharedReference,
    /// Actual thread-safe onProvideEngineLooper virtual. It upgrades that same
    /// weak subclass during the call. Success sets presence; a present result
    /// transfers one existing owned queue lease, never a copied/new Looper.
    pub provide_engine_looper: unsafe extern "C" fn(*const c_void,
        *mut bool, *mut *const c_void) -> *mut c_void,
    /// Actual onCreateEngine virtual, callable on the original engine worker.
    /// Present success writes one complete EngineSubclassReference; null leaves
    /// it untouched. Frame roots the same Service/image through all foreign
    /// callback/release returns, and keeps the independent Application/code
    /// lease after adopting the returned Engine class object (not Service->self).
    pub create_engine: unsafe extern "C" fn(*const c_void,
        *mut bool, *mut EngineSubclassReference) -> *mut c_void,
}
