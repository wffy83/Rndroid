// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesImpl's retained Drawable ConstantStates; no copied Graphics state or cache policy.
#![deny(warnings)]
#![deny(missing_docs)]

use native_color_state_list_client::ColorStateList;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_framework_resources::{
    ResolvedResourceValue, SystemResourceAssets, SystemResourceSource, SystemResourceValue,
};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

extern "C" {
    fn native_drawable_from_color_state_list(
        color: *mut c_void,
        source: *const SystemResourceSource,
        uptime: u64,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn native_drawable_inflate_value(
        source: *const SystemResourceSource,
        value: *const SystemResourceValue,
        density_override: u16,
        uptime: u64,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn native_drawable_factory_new_instance(
        factory: *const c_void,
        source: *const SystemResourceSource,
        uptime: u64,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn native_drawable_instance_release(instance: *mut c_void);
    fn native_drawable_instance_cache_properties(
        instance: *const c_void,
        container: *mut bool,
        can_apply_theme: *mut bool,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_drawable_instance_set_configurations(instance: *mut c_void, configurations: u32);
    fn native_drawable_instance_constant_state(
        instance: *const c_void,
        output: *mut *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_drawable_factory_retain(factory: *const c_void) -> *mut c_void;
    fn native_drawable_factory_release(factory: *mut c_void);
    fn native_drawable_factory_configurations(factory: *const c_void) -> u32;
    fn native_drawable_factory_downgrade(factory: *const c_void) -> *mut c_void;
    fn native_drawable_factory_upgrade(weak: *const c_void) -> *mut c_void;
    fn native_drawable_factory_weak_release(weak: *mut c_void);
}

/// One strong reference to a ConstantState in the single Drawable owner image.
#[derive(Debug)]
pub struct DrawableFactory(NonNull<c_void>);
// SAFETY: The owner stores Arc<DrawableConstantState>, whose complete graph is constrained
// to Send + Sync. This handle allocation is immutable; queries borrow it, retain allocates
// another handle, and Drop exclusively consumes this allocation. Native node handles do not
// escape this boundary. This does not grant unsynchronized DrawableInstance mutation.
unsafe impl Send for DrawableFactory {}
// SAFETY: Same immutable retention handle and synchronized owner-state contract as above.
unsafe impl Sync for DrawableFactory {}

/// One independently owned Drawable instance in the original shared owner.
#[derive(Debug)]
pub struct DrawableInstanceHandle(NonNull<c_void>);
// SAFETY: The owner allocation is a Mutex<DrawableInstance> with a transferable state graph.
// This wrapper has unique ownership. No raw native node or unsynchronized mutation is exposed.
unsafe impl Send for DrawableInstanceHandle {}

fn message(error: &[c_char]) -> String {
    // SAFETY: Owner calls terminate the writable error buffer, which is zero initialized.
    unsafe { CStr::from_ptr(error.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

impl DrawableInstanceHandle {
    /// Same-platform owner borrow, protected by this unique lease. No layout, transfer,
    /// synchronization promise or second release is exposed to APPs.
    pub fn as_native_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Adopts one unique instance allocated by the shared Drawable image.
    ///
    /// # Safety
    /// Handle must be live, owner-allocated and exclusively transferred; no other release follows.
    pub unsafe fn from_native_handle(handle: NonNull<c_void>) -> Self {
        Self(handle)
    }

    /// Transfers a retained list into the original ColorStateListDrawable constructor.
    pub fn from_color_state_list(
        color: ColorStateList,
        resources: &SystemResourceAssets,
        uptime: u64,
    ) -> Result<Self, String> {
        let mut error = [0 as c_char; 512];
        let instance = resources
            .with_native_source(|source| {
                // SAFETY: Owner adopts the color on every path; source and error are borrowed.
                unsafe {
                    native_drawable_from_color_state_list(
                        color.into_native_handle(),
                        source,
                        uptime,
                        error.as_mut_ptr(),
                        error.len(),
                    )
                }
            })
            .map_err(|e| e.to_string())?;
        NonNull::new(instance)
            .map(Self)
            .ok_or_else(|| message(&error))
    }

    /// Performs original Drawable construction for an exact value after ResourcesImpl lookup.
    /// Caller still owns cache policy, recursion tracking and final configuration assignment.
    pub fn inflate_value(
        value: &ResolvedResourceValue,
        density_override: u16,
        uptime: u64,
    ) -> Result<Self, String> {
        let resources = value
            .system_source()
            .ok_or("drawable value is not from system Resources")?;
        let mut error = [0 as c_char; 512];
        let instance = resources
            .with_native_source(|source| {
                value.with_native_value(|value| {
                    // SAFETY: Both C descriptors and output buffer live through the synchronous call.
                    unsafe {
                        native_drawable_inflate_value(
                            source,
                            value,
                            density_override,
                            uptime,
                            error.as_mut_ptr(),
                            error.len(),
                        )
                    }
                })
            })
            .and_then(|result| result)
            .map_err(|e| e.to_string())?;
        NonNull::new(instance)
            .map(Self)
            .ok_or_else(|| message(&error))
    }

    /// Transfers the unique instance back to its allocating Drawable image through C.
    pub fn into_native_handle(self) -> *mut c_void {
        let handle = self.0.as_ptr();
        std::mem::forget(self);
        handle
    }

    /// Original instance membership and canApplyTheme query before cache insertion.
    pub fn cache_properties(&self) -> Result<(bool, bool), String> {
        let (mut container, mut theme) = (false, false);
        let mut error = [0 as c_char; 512];
        // SAFETY: Retained instance and synchronously borrowed outputs.
        if unsafe {
            native_drawable_instance_cache_properties(
                self.0.as_ptr(),
                &mut container,
                &mut theme,
                error.as_mut_ptr(),
                error.len(),
            )
        } {
            Ok((container, theme))
        } else {
            Err(message(&error))
        }
    }

    /// Assigns Drawable's base configuration mask, not its ConstantState's child mask.
    pub fn set_changing_configurations(&mut self, configurations: u32) {
        // SAFETY: Unique retained handle, owner serializes mutation.
        unsafe { native_drawable_instance_set_configurations(self.0.as_ptr(), configurations) };
    }

    /// Returns its actual ConstantState, including original lazy child realization.
    pub fn constant_state(&self) -> Result<Option<DrawableFactory>, String> {
        let mut factory = std::ptr::null_mut();
        let mut error = [0 as c_char; 512];
        // SAFETY: Instance is retained; outputs are synchronously writable.
        if !unsafe {
            native_drawable_instance_constant_state(
                self.0.as_ptr(),
                &mut factory,
                error.as_mut_ptr(),
                error.len(),
            )
        } {
            return Err(message(&error));
        }
        Ok(NonNull::new(factory).map(DrawableFactory))
    }
}
impl Drop for DrawableInstanceHandle {
    fn drop(&mut self) {
        // SAFETY: Consume precisely this instance through its allocating image.
        unsafe { native_drawable_instance_release(self.0.as_ptr()) };
    }
}

/// A weak factory reference for the original ResourcesImpl DrawableCache.
#[derive(Debug)]
pub struct WeakDrawableFactory(NonNull<c_void>);
// SAFETY: Owner allocation contains an immutable standard Weak with atomic retention.
unsafe impl Send for WeakDrawableFactory {}
// SAFETY: Upgrade only reads the handle; release requires its unique ownership.
unsafe impl Sync for WeakDrawableFactory {}

impl DrawableFactory {
    /// Original ConstantState handle borrowed synchronously under this strong lease.
    pub fn as_native_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Calls newDrawable(Resources) with the original system source, never re-resolving an ID.
    pub fn new_instance(
        &self,
        resources: &SystemResourceAssets,
        uptime: u64,
    ) -> Result<DrawableInstanceHandle, String> {
        let mut error = [0 as c_char; 512];
        let instance = resources
            .with_native_source(|source| {
                // SAFETY: Factory/source/output buffers live throughout the synchronous owner call.
                unsafe {
                    native_drawable_factory_new_instance(
                        self.0.as_ptr(),
                        source,
                        uptime,
                        error.as_mut_ptr(),
                        error.len(),
                    )
                }
            })
            .map_err(|e| e.to_string())?;
        NonNull::new(instance)
            .map(DrawableInstanceHandle)
            .ok_or_else(|| message(&error))
    }

    /// Adopts exactly one independently retained factory handle from the Drawable owner.
    ///
    /// # Safety
    /// Handle must have been allocated by libnative_graphics_drawable_owner, be live and
    /// exclusively owned by the caller, and must not be released elsewhere after adoption.
    pub unsafe fn from_native_handle(handle: NonNull<c_void>) -> Self {
        Self(handle)
    }

    /// Original ConstantState.getChangingConfigurations, not the instance's base mask.
    pub fn changing_configurations(&self) -> u32 {
        // SAFETY: Synchronous borrow of our retained handle.
        unsafe { native_drawable_factory_configurations(self.0.as_ptr()) }
    }

    /// Creates a weak reference without retaining instances or child drawables.
    pub fn downgrade(&self) -> WeakDrawableFactory {
        // SAFETY: Owner returns a separately owned weak allocation.
        WeakDrawableFactory(
            NonNull::new(unsafe { native_drawable_factory_downgrade(self.0.as_ptr()) })
                .expect("Drawable weak factory allocation"),
        )
    }
}

impl Clone for DrawableFactory {
    fn clone(&self) -> Self {
        // SAFETY: Retains original factory identity into an independent handle.
        Self(
            NonNull::new(unsafe { native_drawable_factory_retain(self.0.as_ptr()) })
                .expect("Drawable factory retention"),
        )
    }
}
impl Drop for DrawableFactory {
    fn drop(&mut self) {
        // SAFETY: Consume precisely this owned handle through its allocating image.
        unsafe { native_drawable_factory_release(self.0.as_ptr()) };
    }
}
impl WeakDrawableFactory {
    /// Returns a retained reference, or None if the original ConstantState expired.
    pub fn upgrade(&self) -> Option<DrawableFactory> {
        // SAFETY: Weak allocation lives through the owner's atomic upgrade.
        NonNull::new(unsafe { native_drawable_factory_upgrade(self.0.as_ptr()) })
            .map(DrawableFactory)
    }
}
impl Drop for WeakDrawableFactory {
    fn drop(&mut self) {
        // SAFETY: Consume precisely this weak allocation through its allocating image.
        unsafe { native_drawable_factory_weak_release(self.0.as_ptr()) };
    }
}
