// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! Stateless SurfaceControl API client; no SurfaceFlinger/libgui cache or owner copy.
use native_application_abi::{Reference, SharedReference};
/// Shared signature of the existing color-layer Builder API result.
pub type ColorLayerConstructor = unsafe extern "C" fn(*const Reference, *const Reference,
    *const u8, usize, *const u8, usize, *mut Reference) -> *mut c_void;
/// Existing ViewRootImpl.getSurfaceControl output signature, shared with its real producer.
pub type SurfaceControlGetter = unsafe extern "C" fn(*const Reference, *mut Reference) -> *mut c_void;
/// Existing InsetsSourceControl.getLeash nullable output signature.
pub type NullableSurfaceControlGetter = unsafe extern "C" fn(*const Reference, *mut Reference, *mut bool) -> *mut c_void;
#[path = "depth_client.rs"]
mod depth;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Same Frame SurfaceControl allocation; APP never reads its native handle or fields.
/// Holding table: Reference / member / same original wrapper owning reference /
/// final SDK alias ends. Explicit release mutates that wrapper, not this reference's identity.
/// The Reference-producing signatures require the matching Framework image at every API end.
#[derive(Clone)]
pub struct SurfaceControl(SharedReference);
impl SurfaceControl {
    /// Original TransitionUtil outer animation leash with no explicit SurfaceSession.
    pub fn new_visible_container_layer(parent: &Self, name: &[u16]) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_surface_control_sdk_visible_container_layer(
                parent: *const Reference, name: *const u16, length: usize,
                output: *mut Reference) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_surface_control_sdk_visible_container_layer(
            parent.as_reference(), name.as_ptr(), name.len(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }

    /// Original Shell screenshot fallback, using the real layer and start transaction.
    pub fn capture_rotation_layer(session: &native_surface_session_sdk::SurfaceSession,
        source: &Self, parent: &Self, start: &Transaction, size: [i32; 2])
        -> Result<Option<(Self, f32)>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut luma = 0.0;
        let mut present = false;
        result(unsafe { native_surface_control_sdk_capture_rotation_layer(
            session.as_reference(), source.as_reference(), parent.as_reference(), start.as_reference(),
            size[0], size[1], output.as_mut_ptr(), &mut luma, &mut present) })?;
        Ok(present.then(|| (unsafe { Self::from_owned_reference(output.assume_init()) }, luma)))
    }

    /// Original Builder.setEffectLayer over the same Frame and libgui owner.
    pub fn new_effect_layer(session: &native_surface_session_sdk::SurfaceSession,
        parent: &Self, name: &str, callsite: &str) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_surface_control_sdk_effect_layer(session.as_reference(),
            parent.as_reference(), name.as_ptr(), name.len(), callsite.as_ptr(), callsite.len(),
            output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Exact Builder(session).setParent(parent).setColorLayer().setName().setCallsite().build
    /// chain consumed by original Shell SurfaceUtils. It allocates in Frame/libgui.
    pub fn new_color_layer(session: &native_surface_session_sdk::SurfaceSession,
        parent: Option<&Self>, name: &str, callsite: &str) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_surface_control_sdk_color_layer(session.as_reference(),
            parent.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), name.as_ptr(), name.len(),
            callsite.as_ptr(), callsite.len(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Retain the original API-returned reference, not a second leash or wrapper.
    /// # Safety
    /// value was produced by an actual SurfaceControl API or typed callback of this image.
    pub unsafe fn from_reference(value: &Reference) -> Self { Self::from_owned_reference(value.clone()) }
    /// Adopt exactly one original getter-returned owned API reference.
    /// # Safety
    /// value transfers the actual SurfaceControl API result and its original owning hold.
    pub unsafe fn from_owned_reference(value: Reference) -> Self {
        // SurfaceControl's original Arc owns its synchronized native state.
        Self(SharedReference::from_owned(value))
    }
    /// Same original wrapper for a reached TaskAppearedInfo constructor/callback.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original received-leash CloseGuard callsite update on this same wrapper.
    pub fn set_unreleased_warning_call_site(&self, callsite: &str) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_unreleased_callsite(self.as_reference(), callsite.as_ptr(), callsite.len()) })
    }
    /// Original explicit release on the same shared mutable wrapper.
    pub fn release(&self) -> Result<(), CallbackFailure> { result(unsafe { native_surface_control_sdk_release(self.as_reference()) }) }
    /// Original native-handle equality, not wrapper equality.
    pub fn is_same_surface(&self, other: &Self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        result(unsafe { native_surface_control_sdk_same_surface(self.as_reference(), other.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original Java reference identity before isSameSurface is called.
    pub fn same_object(&self, other: &Self) -> bool { self.as_reference().as_ptr() == other.as_reference().as_ptr() }
    /// Original live mNativeObject != 0 test on the same wrapper.
    pub fn is_valid(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        result(unsafe { native_surface_control_sdk_is_valid(self.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original wrapper name/identity-hash rendering, not its layer/native handle.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize) {
            *output.cast::<Vec<u16>>() = if length == 0 { Vec::new() } else { std::slice::from_raw_parts(text, length).to_vec() };
        }
        let mut output = Vec::new(); result(unsafe { native_surface_control_sdk_string(self.as_reference(), receive, (&mut output as *mut Vec<u16>).cast()) })?; Ok(output)
    }
}
/// Same allocating Frame Transaction; cloning retains its original object identity.
#[derive(Clone)]
pub struct Transaction(SharedReference);
impl Transaction {
    /// Original Transaction.CREATOR, after the enclosing typed-object marker.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" {
            fn native_surface_control_sdk_transaction_read(parcel: *const c_void, output: *mut Reference) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_surface_control_sdk_transaction_read(parcel.as_native().cast(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }

    /// Original Parcelable body including its libgui-native presence marker.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" {
            fn native_surface_control_sdk_transaction_write(value: *const Reference, parcel: *mut c_void, flags: i32)
                -> *mut c_void;
        }
        result(unsafe { native_surface_control_sdk_transaction_write(self.as_reference(), parcel.as_native_mut().cast(), flags) })
    }

    /// Original checkPreconditions then setLayer on the same Transaction and surface.
    pub fn set_layer(&self, control: Option<&SurfaceControl>, layer: i32) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_layer(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), layer) })
    }
    /// Original remove: same transaction reparents null then releases the same wrapper.
    pub fn remove(&self, control: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_remove(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference)) })
    }
    /// Original setColor for this selected, exactly-three-element array consumer.
    pub fn set_color(&self, control: Option<&SurfaceControl>, color: [f32; 3]) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_color(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), color[0], color[1], color[2]) })
    }
    /// Original SurfaceControl.Transaction.getDefaultApplyToken.
    pub fn default_apply_token() -> Option<binder::SpIBinder> {
        extern "C" { fn native_surface_control_sdk_default_apply_token()
            -> *mut binder::unstable_api::AIBinder; }
        unsafe { binder::unstable_api::new_spibinder(native_surface_control_sdk_default_apply_token()) }
    }
    /// Original constructor invokes the mature shared libgui allocator once.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_surface_control_sdk_transaction_new(output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original synchronous/local callback argument retains the same Transaction.
    /// Borrows the original Framework transaction object.
    ///
    /// # Safety
    /// The reference was issued by the Framework's Transaction owner.
    pub unsafe fn from_reference(value: &Reference) -> Self {
        Self::from_owned_reference(value.clone())
    }

    unsafe fn from_owned_reference(value: Reference) -> Self {
        // TransactionObject serializes the original native Transaction under its mutex.
        Self(SharedReference::from_owned(value))
    }
    /// Same opaque identity for another actual API loan.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Java reference identity used by Pools.SimplePool's duplicate check.
    pub fn same_object(&self, other: &Self) -> bool { self.0.as_ptr() == other.0.as_ptr() }
    /// Original apply on the same wrapper/libgui transaction.
    pub fn apply(&self) -> Result<(), CallbackFailure> { result(unsafe { native_surface_control_sdk_transaction_apply(self.as_reference()) }) }
    /// Original explicit close, independent of this API reference's final release.
    pub fn close(&self) -> Result<(), CallbackFailure> { result(unsafe { native_surface_control_sdk_transaction_close(self.as_reference()) }) }
    /// Original checkPreconditions then show on the same leash.
    pub fn show(&self, control: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_show(self.as_reference(), control.map_or(std::ptr::null(), |value| value.as_reference())) })
    }
    /// Original checkPreconditions then hide on the same leash.
    pub fn hide(&self, control: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_hide(self.as_reference(), control.map_or(std::ptr::null(), |value| value.as_reference())) })
    }
    /// Original exact float coordinates, not a consumer-local native transaction.
    pub fn set_position(&self, control: Option<&SurfaceControl>, x: f32, y: f32) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_position(self.as_reference(), control.map_or(std::ptr::null(), |value| value.as_reference()), x, y) })
    }
    /// Original explicit clear retires the pending references on this same transaction.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_surface_control_sdk_transaction_clear(value: *const Reference) -> *mut c_void;
        }
        result(unsafe { native_surface_control_sdk_transaction_clear(self.as_reference()) })
    }

    /// Original merge moves pending state out of the other transaction.
    pub fn merge(&self, other: &Self) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_surface_control_sdk_transaction_merge(
                value: *const Reference, other: *const Reference,
            ) -> *mut c_void;
        }
        result(unsafe { native_surface_control_sdk_transaction_merge(self.as_reference(), other.as_reference()) })
    }

    /// Original reparent on the same transaction, with a nullable destination.
    pub fn reparent(&self, child: &SurfaceControl, parent: Option<&SurfaceControl>)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_surface_control_sdk_transaction_reparent(
                value: *const Reference, child: *const Reference, parent: *const Reference,
            ) -> *mut c_void;
        }
        result(unsafe { native_surface_control_sdk_transaction_reparent(
            self.as_reference(), child.as_reference(), parent.map_or(std::ptr::null(), |value| value.as_reference()),
        ) })
    }

    /// Original exact alpha, preserving NaN/infinity without added policy.
    pub fn set_alpha(&self, control: Option<&SurfaceControl>, alpha: f32) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_alpha(self.as_reference(), control.map_or(std::ptr::null(), |value| value.as_reference()), alpha) })
    }
    /// Original four-scalar matrix overload on the same Framework transaction.
    pub fn set_matrix(&self, control: Option<&SurfaceControl>, dsdx: f32, dtdx: f32,
        dtdy: f32, dsdy: f32) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_matrix(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference()), dsdx, dtdx, dtdy, dsdy) })
    }
    /// Original deprecated nullable Rect crop. Null restores the empty crop;
    /// nonnull coordinates are not validated by this original overload.
    pub fn set_window_crop(&self, control: Option<&SurfaceControl>, crop: Option<[i32; 4]>)
        -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_window_crop(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference()),
            crop.as_ref().map_or(std::ptr::null(), |crop| crop.as_ptr())) })
    }
    /// Original integer crop overload, including negative width/height reset values.
    pub fn set_window_crop_size(&self, control: Option<&SurfaceControl>, width: i32,
        height: i32) -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_window_crop_size(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference()), width, height) })
    }
    /// Original unmodified corner radius on this same Transaction and SurfaceControl.
    pub fn set_corner_radius(&self, control: Option<&SurfaceControl>, radius: f32)
        -> Result<(), CallbackFailure> {
        result(unsafe { native_surface_control_sdk_transaction_corner_radius(self.as_reference(),
            control.map_or(std::ptr::null(), |value| value.as_reference()), radius) })
    }
    /// Times this transaction to the original Choreographer frame.
    pub fn set_frame_timeline_vsync(&self, vsync: i64) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_surface_control_sdk_transaction_frame_timeline(value: *const Reference, vsync: i64) -> *mut c_void;
        }
        result(unsafe { native_surface_control_sdk_transaction_frame_timeline(self.as_reference(), vsync) })
    }
}
extern "C" {
    fn native_surface_control_sdk_capture_rotation_layer(session: *const Reference,
        source: *const Reference, parent: *const Reference, start: *const Reference,
        width: i32, height: i32, out: *mut Reference, luma: *mut f32, present: *mut bool) -> *mut c_void;
    fn native_surface_control_sdk_color_layer(session: *const Reference, parent: *const Reference,
        name: *const u8, length: usize, callsite: *const u8, callsite_length: usize, output: *mut Reference) -> *mut c_void;
    fn native_surface_control_sdk_effect_layer(session: *const Reference, parent: *const Reference,
        name: *const u8, length: usize, callsite: *const u8, callsite_length: usize, output: *mut Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_layer(value: *const Reference, control: *const Reference, layer: i32) -> *mut c_void;
    fn native_surface_control_sdk_transaction_remove(value: *const Reference, control: *const Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_color(value: *const Reference, control: *const Reference,
        red: f32, green: f32, blue: f32) -> *mut c_void;
    fn native_surface_control_sdk_is_valid(value: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_surface_control_sdk_transaction_matrix(value: *const Reference, control: *const Reference,
        dsdx: f32, dtdx: f32, dtdy: f32, dsdy: f32) -> *mut c_void;
    fn native_surface_control_sdk_transaction_window_crop(value: *const Reference, control: *const Reference,
        crop: *const i32) -> *mut c_void;
    fn native_surface_control_sdk_transaction_window_crop_size(value: *const Reference,
        control: *const Reference, width: i32, height: i32) -> *mut c_void;
    fn native_surface_control_sdk_transaction_corner_radius(value: *const Reference,
        control: *const Reference, radius: f32) -> *mut c_void;
    fn native_surface_control_sdk_unreleased_callsite(value: *const Reference, callsite: *const u8, length: usize) -> *mut c_void;
    fn native_surface_control_sdk_transaction_new(output: *mut Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_close(value: *const Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_apply(value: *const Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_show(value: *const Reference, control: *const Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_hide(value: *const Reference, control: *const Reference) -> *mut c_void;
    fn native_surface_control_sdk_transaction_position(value: *const Reference, control: *const Reference, x: f32, y: f32) -> *mut c_void;
    fn native_surface_control_sdk_transaction_alpha(value: *const Reference, control: *const Reference, alpha: f32) -> *mut c_void;
    fn native_surface_control_sdk_release(value: *const Reference) -> *mut c_void;
    fn native_surface_control_sdk_same_surface(first: *const Reference, second: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_surface_control_sdk_string(value: *const Reference, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), output: *mut c_void) -> *mut c_void;
}
const _: ColorLayerConstructor = native_surface_control_sdk_color_layer;
extern "C" { fn native_surface_control_sdk_get_gpu_context_priority() -> i32; }
extern "C" {
    fn native_surface_control_sdk_set_debug_usage_after_release(debug: bool) -> *mut std::ffi::c_void;
    fn native_surface_control_registry_sdk_create_process_instance(context: *const std::ffi::c_void) -> *mut std::ffi::c_void;
}
/// Original SurfaceControl.getGPUContextPriority via the same ComposerServiceAIDL.
pub fn gpu_context_priority() -> i32 {
    unsafe { native_surface_control_sdk_get_gpu_context_priority() }
}
/// ShellInit writes the shared SurfaceControl class field through its real setter.
pub fn set_debug_usage_after_release(debug: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
    result(unsafe { native_surface_control_sdk_set_debug_usage_after_release(debug) })
}
/// Original same-Context permission check, before creating the shared process registry.
pub fn create_process_instance(context: &native_application_abi::Context) -> Result<(), native_handler_runtime::CallbackFailure> {
    result(unsafe { native_surface_control_registry_sdk_create_process_instance(context.object.as_ptr()) })
}
fn result(original: *mut std::ffi::c_void) -> Result<(), native_handler_runtime::CallbackFailure> {
    if original.is_null() { Ok(()) }
    else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(original) }) }
}

mod map_data;
