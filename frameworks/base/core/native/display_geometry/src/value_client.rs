// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C references to the one original geometry owner. No Resources dependency/cache.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_geometry_value_client;
#[cfg(not(native_framework_libcore))]
extern crate native_display_geometry;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, ptr::NonNull};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, StatusCode};
extern "C" {
    fn native_display_geometry_retain(value: *const c_void, kind: i32);
    fn native_display_geometry_release(value: *const c_void, kind: i32);
    fn native_display_geometry_equals(a: *const c_void, b: *const c_void, kind: i32) -> bool;
    fn native_display_geometry_format(value: *const c_void, kind: i32, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_display_geometry_write(value: *const c_void, kind: i32, parcel: *mut c_void) -> i32;
    fn native_display_geometry_read(parcel: *mut c_void, kind: i32, value: *mut *mut c_void) -> i32;
    fn native_display_shape_none() -> *const c_void;
    fn native_rounded_corners_no_corners() -> *const c_void;
    fn native_display_cutout_no_cutout() -> *const c_void;
    fn native_display_cutout_release_no_cutout(value: *const c_void);
    fn native_display_shape_set_rotation(value: *const c_void, rotation: i32) -> *const c_void;
    fn native_rounded_corners_rotate(value: *const c_void, rotation: i32,
        initial_width: i32, initial_height: i32) -> *const c_void;
}
pub struct Geometry { handle: NonNull<c_void>, kind: i32 }
unsafe impl Send for Geometry {}
unsafe impl Sync for Geometry {}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GeometryReference { handle: *mut c_void, kind: i32 }
impl GeometryReference {
    pub fn borrow(value: Option<&Geometry>) -> Self {
        value.map_or(Self { handle: std::ptr::null_mut(), kind: 0 },
            |v| Self { handle: v.handle.as_ptr(), kind: v.kind })
    }
    /// # Safety
    /// A non-null value must remain live in its original owner for this retain.
    pub unsafe fn retain(&self) -> Option<Geometry> {
        if !self.handle.is_null() { native_display_geometry_retain(self.handle, self.kind); }
        Geometry::adopt(self.handle, self.kind)
    }
}
impl Geometry {
    /// Original same-object toString; malformed null DisplayShape.spec keeps its NPE.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_display_geometry::geometry_validate_diagnostic(self.handle.as_ptr(), self.kind)?; }
        Ok(self.to_string().to_utf16_vec())
    }
    /// Same RoundedCorners owner, at the actual immediate getRoundedCorner/getRadius point.
    pub fn rounded_corner_radius(&self, position: i32)
        -> Result<Option<i32>, native_handler_runtime::CallbackFailure> {
        assert_eq!(self.kind, 1, "RoundedCorners required");
        unsafe { crate::native_display_geometry::rounded_corner_radius(self.as_owner_handle(), position) }
    }
    /// Original Parcelable in the same allocating class, with no new Rust-to-Rust C ABI.
    pub fn write_original_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_display_geometry::geometry_write_original(self.handle.as_ptr(), self.kind, parcel, flags) }
    }
    /// Original creator without its enclosing typed-object presence marker.
    pub fn read_original_from_parcel(parcel: &BorrowedParcel<'_>, kind: i32)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let value = crate::native_display_geometry::geometry_read_original(parcel, kind)?;
        Ok(unsafe { Self::adopt(value.cast_mut(), kind) }.expect("original geometry creator allocation"))
    }
    /// Borrows the exact allocation for a synchronous same-platform owner call;
    /// the caller must use this value's actual class and retain this lease until return.
    /// This is not an APP interface or a transfer of ownership.
    pub fn as_owner_handle(&self) -> *const c_void { self.handle.as_ptr().cast_const() }

    /// Java reference identity, used by DisplayContent's rotation caches.
    pub fn same_object(&self, other: &Self) -> bool {
        self.kind == other.kind && self.handle == other.handle
    }
    /// Original DisplayShape.setOffset. This is the same geometry allocator,
    /// not a local shape/state copy in the WindowInsets consumer.
    pub fn set_shape_offset(&self, x: i32, y: i32) -> Self {
        assert_eq!(self.kind, 0, "DisplayShape required");
        let value = unsafe { crate::native_display_geometry::display_shape_set_offset(
            self.as_owner_handle(), x, y) };
        unsafe { Self::adopt(value.cast_mut(), 0) }.expect("DisplayShape.setOffset allocation")
    }
    /// Original RoundedCorners.inset, always returning a new same-owner value.
    pub fn inset_corners(&self, insets: [i32; 4])
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        assert_eq!(self.kind, 1, "RoundedCorners required");
        let value = unsafe { crate::native_display_geometry::rounded_corners_inset(
            self.as_owner_handle(), insets, None) }?;
        Ok(unsafe { Self::adopt(value.cast_mut(), 1) }.expect("RoundedCorners.inset allocation"))
    }
    /// Original insetWithFrame computes both deltas and centers from the same
    /// rounded-corner frame, not the display frame or the old corner center.
    pub fn inset_corners_with_frame(&self, frame: crate::native_rect::Rect,
        corner_frame: crate::native_rect::Rect) -> Result<Self, native_handler_runtime::CallbackFailure> {
        assert_eq!(self.kind, 1, "RoundedCorners required");
        let insets = [frame.left.wrapping_sub(corner_frame.left),
            frame.top.wrapping_sub(corner_frame.top), corner_frame.right.wrapping_sub(frame.right),
            corner_frame.bottom.wrapping_sub(frame.bottom)];
        let value = unsafe { crate::native_display_geometry::rounded_corners_inset(
            self.as_owner_handle(), insets, Some(corner_frame)) }?;
        Ok(unsafe { Self::adopt(value.cast_mut(), 1) }.expect("RoundedCorners.insetWithFrame allocation"))
    }
    /// Executes DisplayShape.setRotation on the original shared value owner.
    pub fn set_shape_rotation(&self, rotation: i32) -> Self {
        assert_eq!(self.kind, 0, "DisplayShape required");
        let value = unsafe { native_display_shape_set_rotation(self.handle.as_ptr(), rotation) };
        unsafe { Self::adopt(value.cast_mut(), 0) }.expect("DisplayShape.setRotation allocation")
    }
    /// Executes RoundedCorners.rotate on the original shared value owner.
    pub fn rotate_corners(&self, rotation: i32, width: i32, height: i32) -> Self {
        assert_eq!(self.kind, 1, "RoundedCorners required");
        if rotation == 0 { return self.clone(); } // Original rotate(ROTATION_0) returns this.
        assert!((1..=3).contains(&rotation), "Surface rotation required");
        let value = unsafe { native_rounded_corners_rotate(
            self.handle.as_ptr(), rotation, width, height) };
        unsafe { Self::adopt(value.cast_mut(), 1) }.expect("RoundedCorners.rotate allocation")
    }
    /// The same original DisplayShape.NONE object retained by every default InsetsState.
    pub fn none_shape() -> Self {
        unsafe { Self::adopt(native_display_shape_none().cast_mut(), 0) }
            .expect("DisplayShape.NONE owner allocation")
    }
    /// The same original RoundedCorners.NO_ROUNDED_CORNERS object.
    pub fn no_rounded_corners() -> Self {
        unsafe { Self::adopt(native_rounded_corners_no_corners().cast_mut(), 1) }
            .expect("RoundedCorners.NO_ROUNDED_CORNERS owner allocation")
    }
    /// # Safety
    /// Consumes one reference allocated by the geometry owner for this kind.
    pub unsafe fn adopt(handle: *mut c_void, kind: i32) -> Option<Self> {
        NonNull::new(handle).map(|handle| Self { handle, kind })
    }
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let status = unsafe { native_display_geometry_write(self.handle.as_ptr(), self.kind, parcel.as_native_mut().cast()) };
        if status == 0 { Ok(()) } else { Err(binder::Status::from(status).transaction_error()) }
    }
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>, kind: i32) -> Result<Self, StatusCode> {
        let mut value = std::ptr::null_mut();
        let status = unsafe { native_display_geometry_read(parcel.as_native().cast_mut().cast(), kind, &mut value) };
        if status != 0 { return Err(binder::Status::from(status).transaction_error()); }
        unsafe { Self::adopt(value, kind) }.ok_or(StatusCode::UNEXPECTED_NULL)
    }
}
impl Clone for Geometry {
    fn clone(&self) -> Self {
        unsafe { native_display_geometry_retain(self.handle.as_ptr(), self.kind) };
        Self { handle: self.handle, kind: self.kind }
    }
}
impl Drop for Geometry { fn drop(&mut self) { unsafe { native_display_geometry_release(self.handle.as_ptr(), self.kind) } } }
impl std::fmt::Display for Geometry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn emit(context: *mut c_void, text: *const u8, size: usize) {
            if size != 0 { (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text, size)); }
        }
        let mut bytes = Vec::<u8>::new();
        unsafe { native_display_geometry_format(self.handle.as_ptr(), self.kind, (&mut bytes as *mut Vec<u8>).cast(), emit); }
        f.write_str(std::str::from_utf8(&bytes).expect("paired geometry text"))
    }
}
impl std::fmt::Debug for Geometry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, f) }
}
impl PartialEq for Geometry {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && unsafe { native_display_geometry_equals(self.handle.as_ptr(), other.handle.as_ptr(), self.kind) }
    }
}
/// DisplayInfo's original nullable cutout member, retaining the same original
/// ParcelableWrapper-created allocation. Resource specification parsing is separate.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout(pub DefaultCutout);

/// A strong reference to an immutable cutout in the original allocator.
pub struct DefaultCutout(NonNull<c_void>);
unsafe impl Send for DefaultCutout {}
unsafe impl Sync for DefaultCutout {}
impl DefaultCutout {
    /// Original DisplayCutout.toString over this same immutable owner allocation.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_display_geometry::cutout_diagnostic_text(self.as_owner_handle()) }
    }
    /// Retains the original static default, never a new zero-valued cutout object.
    pub fn new() -> Self {
        Self(NonNull::new(unsafe { native_display_cutout_no_cutout().cast_mut() })
            .expect("DisplayCutout.NO_CUTOUT owner allocation"))
    }

    /// Borrows this same allocation for the original allocator's platform-only methods.
    pub fn as_owner_handle(&self) -> *const c_void { self.0.as_ptr().cast_const() }

    /// Owner identity for rotation caches.
    pub fn same_object(&self, other: &Self) -> bool { self.0 == other.0 }

    /// Retains a synchronous borrow of the original cutout.
    /// # Safety
    /// Non-null handles must stay live and belong to this cutout allocator.
    pub unsafe fn retain_nullable(value: *const c_void) -> Option<Self> {
        let handle = NonNull::new(value.cast_mut())?;
        native_display_geometry_retain(handle.as_ptr(), 2);
        Some(Self(handle))
    }

    /// Applies original window-manager safe-inset and rotation rules.
    #[cfg(native_framework_libcore)]
    pub fn for_display_rotation(&self, width: i32, height: i32, rotation: i32) -> Self {
        unsafe {
            if crate::native_display_geometry::display_cutout_is_static_default(self.as_owner_handle()) {
                return self.clone();
            }
            Self::adopt(crate::native_display_geometry::display_cutout_for_rotation(
                self.as_owner_handle(), width, height, rotation as usize, rotation))
        }
    }

    /// Original DisplayCutout.getRotated, from the current extent and rotation.
    pub fn rotated(&self, width: i32, height: i32, from: i32, to: i32)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let value = self.as_owner_handle();
        if from == to || unsafe { crate::native_display_geometry::display_cutout_is_static_default(value) } {
            return Ok(self.clone());
        }
        if width == height {
            let message = format!("not implemented: display={width}x{height} cutout={self:?}").to_utf16_vec();
            return Err(native_throwable_sdk::unsupported_operation_message(Some(&message)));
        }
        let delta = to.wrapping_sub(from).rem_euclid(4) as usize;
        Ok(unsafe { Self::adopt(crate::native_display_geometry::display_cutout_for_rotation(
            value, width, height, delta, to)) })
    }

    /// Adopts one independently owned default/derived cutout from the original allocator.
    /// # Safety
    /// `value` is a nonnull owned reference returned by this cutout owner; the caller
    /// transfers that reference exactly once and does not independently release it.
    pub unsafe fn adopt(value: *const c_void) -> Self {
        Self(NonNull::new(value.cast_mut()).expect("DisplayCutout owner allocation"))
    }

    /// Original isEmpty compares the same immutable safe-inset Rect with ZERO_RECT.
    pub fn is_empty(&self) -> bool {
        unsafe { crate::native_display_geometry::display_cutout_safe_insets(self.as_owner_handle()) == [0; 4] }
    }
    /// Actual immutable safe Insets, including a value restored by the original Parcel.
    pub fn safe_insets(&self) -> [i32; 4] {
        unsafe { crate::native_display_geometry::display_cutout_safe_insets(self.as_owner_handle()) }
    }

    /// Original getWaterfallInsets on this same retained cutout value.
    pub fn waterfall_insets(&self) -> [i32; 4] {
        unsafe { crate::native_display_geometry::display_cutout_waterfall_insets(self.as_owner_handle()) }
    }
    /// Same immutable bounding values; public Rect getters copy these fields.
    pub fn bounds(&self) -> [[i32; 4]; 4] {
        unsafe { crate::native_display_geometry::display_cutout_bounds(self.as_owner_handle()) }
    }
    /// Original DisplayCutout.inset with same-object fast returns in its owner.
    pub fn inset(&self, insets: [i32; 4]) -> Self {
        unsafe { Self::adopt(crate::native_display_geometry::display_cutout_inset(
            self.as_owner_handle(), insets)) }
    }
}
impl Default for DefaultCutout { fn default() -> Self { Self::new() } }
impl Clone for DefaultCutout {
    fn clone(&self) -> Self {
        unsafe { native_display_geometry_retain(self.0.as_ptr(), 2); }
        Self(self.0)
    }
}
impl Drop for DefaultCutout {
    fn drop(&mut self) { unsafe { native_display_cutout_release_no_cutout(self.0.as_ptr()) } }
}
impl PartialEq for DefaultCutout {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_display_geometry_equals(self.0.as_ptr(), other.0.as_ptr(), 2) }
    }
}
impl Eq for DefaultCutout {}
impl std::fmt::Debug for DefaultCutout {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("same original DisplayCutout")
    }
}

/// One independently allocated DisplayCutout.ParcelableWrapper, initially referring to
/// the shared NO_CUTOUT object. A scale mutation replaces only its inner reference.
pub struct DefaultCutoutWrapper { inner: Option<DefaultCutout> }
impl DefaultCutoutWrapper {
    /// Executes the original no-argument wrapper constructor.
    pub fn new() -> Self { Self { inner: Some(DefaultCutout::new()) } }
    /// Borrows the same inner default cutout identity.
    pub fn get(&self) -> Option<&DefaultCutout> { self.inner.as_ref() }
    /// Mutates this wrapper in place, retaining its original object identity.
    pub fn set_default(&mut self) { self.inner = Some(DefaultCutout::new()); }
    /// ParcelableWrapper.set copies its inner reference without replacing the wrapper.
    pub fn set(&mut self, other: &Self) { self.inner = other.inner.clone(); }
    /// Publishes an already-created original owner value without replacing the wrapper.
    pub fn set_inner(&mut self, inner: DefaultCutout) { self.inner = Some(inner); }
    /// Same nullable inner assignment used by the original static Parcelable wrapper writer.
    pub fn set_nullable(&mut self, inner: Option<DefaultCutout>) { self.inner = inner; }
    /// Original readInto commits the new nullable inner value only after its creator succeeds.
    pub fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let inner = crate::native_display_geometry::cutout_read_original(parcel)?;
        self.inner = inner.map(|value| unsafe { DefaultCutout::adopt(value) });
        Ok(())
    }
    /// Original ParcelableWrapper does not add an outer typed-object marker.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_display_geometry::cutout_write_original(
            self.inner.as_ref().map(DefaultCutout::as_owner_handle), parcel, flags) }
    }
}
impl Default for DefaultCutoutWrapper { fn default() -> Self { Self::new() } }
