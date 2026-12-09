// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! One listener lease crossing the Framework wallpaper client/Globals shared-library boundary.

use std::ffi::c_void;
use native_application_abi::Reference;

/// The `data` pointer is the listener object's identity. Retain/release keep that same object
/// alive across registration, queued callbacks, and removal; no Rust trait layout crosses images.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ColorListenerReference {
    /// Borrowed object identity; Globals retains it before the call returns.
    pub data: *const c_void,
    /// Retain the original listener object for one registration or queued Runnable.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Release one previously retained reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// `has_colors=false` is the original nullable WallpaperColors, not hints zero.
    /// A nonnull result transfers one original CallbackFailure handle to the shared Handler.
    /// The final argument borrows the same Activity lease held by this actual snapshot;
    /// it is transport lifetime metadata, not a new Android callback parameter.
    pub on_colors_changed: unsafe extern "C" fn(*const c_void, bool, i32, i32, i32,
        *const Reference) -> *mut c_void,
    /// Optional borrowed original Activity/component/code lease. It is borrowed only for
    /// the synchronous add/remove call; Globals clones it at the original registration
    /// point and independently retains it for every posted snapshot. The listener's inward
    /// edge may therefore stay weak without making an externally rooted callback weak.
    pub activity_lifetime: *const Reference,
}

// Ownership is controlled only by retain/release, not by the ABI table's stack lifetime.
unsafe impl Send for ColorListenerReference {}
unsafe impl Sync for ColorListenerReference {}

/// The same cached WallpaperManager object plus its opaque Context/API receiver lease.
/// No Context, Arc, trait, Globals, or listener list layout crosses an APP image boundary.
#[repr(C)]
pub struct WallpaperManagerSdkView {
    /// Original cached manager identity; clones retain this same allocation.
    pub object: Reference,
    /// Keeps the original Context receiver and the borrowed operations alive. This is a
    /// transport facade only, not a second WallpaperManager or another service cache.
    pub context: Reference,
    /// Outward lifetime edge to the original Context/component and image. Kept separate
    /// from the receiver so a member's inward binding does not own its own Activity.
    pub activity_lifetime: native_application_abi::SharedReference,
    /// Reacquires this receiver's original outward Context lease.
    pub retain_outer_context: unsafe extern "C" fn(*const c_void, *mut native_application_abi::SharedReference) -> *mut c_void,
    /// getWallpaperColors' nullable result, projected to its actual color-hints consumer.
    pub color_hints: unsafe extern "C" fn(*const c_void, i32, *mut bool, *mut i32) -> *mut c_void,
    /// Original nullable Handler, transferred as one existing Handler owner lease.
    pub add_listener: unsafe extern "C" fn(*const c_void, ColorListenerReference,*const c_void) -> *mut c_void,
    /// Explicit removal of that same listener identity, independent of final destruction.
    pub remove_listener: unsafe extern "C" fn(*const c_void, ColorListenerReference) -> *mut c_void,
    /// Original static lockscreen-live query, including its shared cache.
    pub lockscreen_live: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original getBitmapAsUser(int,boolean,int,boolean), retaining the SAME
    /// allocating Bitmap owner in the nullable owned Reference output.
    pub bitmap: unsafe extern "C" fn(*const c_void, i32, bool, i32, bool,
        *mut bool, *mut Reference) -> *mut c_void,
    /// Original two-argument overload, including Disabled's override.
    pub bitmap_legacy: unsafe extern "C" fn(*const c_void, i32, bool,
        *mut bool, *mut Reference) -> *mut c_void,
    /// The selected Image consumer's width/height from the original freshly
    /// returned Rect. No shared Rect alias or mutable field is copied here.
    pub dimensions: unsafe extern "C" fn(*const c_void, i32, bool,
        *mut bool, *mut i32, *mut i32) -> *mut c_void,
    /// Original WallpaperManager.wide-color support query.
    pub supports_wcg: unsafe extern "C" fn(*const c_void, i32, *mut bool) -> *mut c_void,
    /// Original explicit invalidation of the shared Globals caches.
    pub forget: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Original clearWallpaper request, not a local cache reset.
    pub clear: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    /// Original cached-manager dimension APIs. Tail is shared by all real
    /// producers/readers in this Framework/APP cohort, not a prefix fallback.
    pub desired_width: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    /// Same cached manager's getDesiredMinimumHeight result or original failure.
    pub desired_height: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    /// Same cached manager's suggestDesiredDimensions(width, height) operation.
    pub suggest_dimensions: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    /// Original manager's setWallpaperOffsetSteps, preserving its per-object state.
    pub offset_steps: unsafe extern "C" fn(*const c_void, f32, f32) -> *mut c_void,
    /// Original setWallpaperOffsets with the same nullable window-token Binder.
    pub offsets: unsafe extern "C" fn(*const c_void, *mut binder::unstable_api::AIBinder, f32, f32) -> *mut c_void,
    /// Actual nullable getWallpaperInfo result projected only to its presence.
    pub has_info: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Same manager override and nullable Bundle for sendWallpaperCommand.
    pub send_command: unsafe extern "C" fn(*const c_void, *mut binder::unstable_api::AIBinder, *const u16, usize, i32, i32, i32, *const native_application_abi::Reference) -> *mut c_void,
}

impl Clone for WallpaperManagerSdkView {
    fn clone(&self) -> Self {
        Self { object: self.object.clone(), context: self.context.clone(),
            activity_lifetime: self.activity_lifetime.clone(),
            retain_outer_context: self.retain_outer_context,
            color_hints: self.color_hints, add_listener: self.add_listener,
            remove_listener: self.remove_listener, lockscreen_live: self.lockscreen_live,
            bitmap: self.bitmap, bitmap_legacy: self.bitmap_legacy,
            dimensions: self.dimensions, supports_wcg: self.supports_wcg,
            forget: self.forget, clear: self.clear, desired_width: self.desired_width,
            desired_height: self.desired_height, suggest_dimensions: self.suggest_dimensions,
            offset_steps: self.offset_steps, offsets: self.offsets, has_info: self.has_info, send_command: self.send_command }
    }
}
