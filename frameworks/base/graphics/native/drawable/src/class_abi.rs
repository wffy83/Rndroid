// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Drawable virtuals for the selected declaring APP classes.
//! Only SDK API objects cross this same-cohort table; no APP/Frame Rust layout does.
use native_application_abi::Reference;
use std::ffi::c_void;

/// Finite original Drawable class metadata carried by its existing API object.
/// This is the public C-layout prefix of the canonical resident API allocation;
/// no client sees or guesses the following owner storage. All actual readers
/// are paired with this revision, rather than querying another type registry.
#[repr(C)]
pub struct ObjectMetadata{
    /// Exact descriptor size in this same SDK cohort.
    pub struct_size:u32,
    /// Drawable API-object carrier revision, independent of the override table.
    pub version:u32,
    /// Original instanceof AdaptiveIconDrawable, not a rendered-image guess.
    pub adaptive:bool,
    /// Original declaring/built-in class name, borrowed from this same complete
    /// API result. A checkcast verifies it BEFORE invoking the class projection.
    pub class_name:*const u16,
    /// UTF-16 length of that immutable metadata value.
    pub class_name_length:usize,
    /// Original declaring APP fields for a same-object checkcast. Null for a
    /// built-in class. The actual public Drawable root covers this callback and
    /// the returned fields' use/release RETURN; the fields are not an outer root.
    pub declaring_class:Option<unsafe extern "C" fn(*const c_void,*mut Reference)->*mut c_void>,
    /// SAME original resident Drawable allocation, for original object-equality
    /// operations. This is not a wrapper pointer or Java identityHashCode.
    pub identity:usize,
    /// Identity of the original SDK class that issued its typed fields, or zero for a built-in.
    pub sdk_class_identity: usize,
}

/// Constructor-issued inward binding to the SAME resident Drawable allocation.
#[repr(C)]
#[derive(Clone)]
pub struct WeakDrawable {
    object: native_application_abi::SharedReference,
    root: unsafe extern "C" fn(*const c_void, *mut DrawableValue) -> *mut c_void,
}

impl WeakDrawable {
    /// Issues metadata from the original resident Drawable owner.
    ///
    /// # Safety
    /// `object` and `root` must be paired by the original owner. The root
    /// operation checks the declaring thread before retaining its APP payload.
    pub unsafe fn from_owner_parts(
        object: native_application_abi::SharedReference,
        root: unsafe extern "C" fn(*const c_void, *mut DrawableValue) -> *mut c_void,
    ) -> Self {
        Self { object, root }
    }

    pub(super) fn rooted(&self) -> Result<DrawableValue, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { (self.root)(self.object.as_ptr(), output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { output.assume_init() })
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
}
/// Original constructor result and its per-allocation source metadata.
#[repr(C)]
pub struct DeclaredObject {
    /// Ordinary strong same-object API result.
    pub object: DrawableValue,
    /// Only the original class's inward self/backedge uses this binding.
    pub inward: WeakDrawable,
}

/// The same canonical Drawable passed to a synchronous class callback.
#[repr(transparent)]
#[derive(Clone)]
pub struct DrawableValue(pub(super) native_application_abi::SharedReference);

impl DrawableValue {
    /// Transfers one original Drawable lease from its actual owner.
    ///
    /// # Safety
    /// The original owner issued this Drawable and permits independent retain
    /// and release, including through the owner's existing MAIN retirement queue.
    pub unsafe fn from_owner(reference: Reference) -> Self {
        Self(unsafe { native_application_abi::SharedReference::from_owned(reference) })
    }
}

/// A void virtual on this same Drawable receiver.
pub type Void = unsafe extern "C" fn(*const c_void, &DrawableValue) -> *mut c_void;
/// Original draw(Canvas), with the original concrete Canvas and its outward root.
pub type Draw = unsafe extern "C" fn(*const c_void, &DrawableValue,
    &native_canvas_sdk_abi::Canvas) -> *mut c_void;
/// Original onBoundsChange(Rect); the live base Rect is read through the receiver API.
pub type Bounds = unsafe extern "C" fn(*const c_void, &DrawableValue,
    i32, i32, i32, i32) -> *mut c_void;
/// An int-valued original getter.
pub type GetInt = unsafe extern "C" fn(*const c_void, &DrawableValue, *mut i32) -> *mut c_void;
/// An int-valued original setter.
pub type SetInt = unsafe extern "C" fn(*const c_void, &DrawableValue, i32) -> *mut c_void;
/// A boolean-valued original getter.
pub type GetBool = unsafe extern "C" fn(*const c_void, &DrawableValue, *mut bool) -> *mut c_void;
/// A boolean-valued original setter.
pub type SetBool = unsafe extern "C" fn(*const c_void, &DrawableValue, bool) -> *mut c_void;
/// Original nullable ColorFilter argument, retaining its actual shared API issuer.
pub type SetObject = unsafe extern "C" fn(*const c_void, &DrawableValue,
    *const Reference) -> *mut c_void;
/// Original nullable ColorStateList borrowed on the Drawable's declaring Looper.
pub type SetTintList = unsafe extern "C" fn(*const c_void, &DrawableValue, *const c_void)
    -> *mut c_void;
/// Original nullable PorterDuff.Mode or BlendMode virtual argument.
pub type SetTintMode = unsafe extern "C" fn(*const c_void, &DrawableValue, bool, i32)
    -> *mut c_void;
/// Original nullable ColorFilter/ConstantState result; absence leaves output uninitialized.
pub type GetObject = unsafe extern "C" fn(*const c_void, &DrawableValue,
    *mut bool, *mut Reference) -> *mut c_void;

/// Original declaring ConstantState.newDrawable(Resources), including null Resources.
pub type NewDrawable=unsafe extern "C" fn(*const c_void,
    *const native_resources_read_abi::ResourcesSdkView,*mut DrawableValue)->*mut c_void;
/// Actual declaring ConstantState fields returned by getConstantState. The
/// resident API owner adopts this SAME object; the loader guarantees code residency.
#[repr(C)]
pub struct DeclaredConstantState{
    /// Original APP ConstantState object, not a copy of its fields.
    pub instance:Reference,
    /// Original no-arg/Resources overload implementation on that same object.
    pub new_drawable:NewDrawable,
    /// The factory fields belong to their allocating Looper when true.
    pub owner_local: bool,
}
/// SDK ConstantState result, dispatched by its original resident API owner.
#[repr(C)]
#[derive(Clone)]
pub struct ConstantState{
    /// Resident lease to the actual original ConstantState allocation.
    pub object:Reference,
    /// Original newDrawable(Resources) API method.
    pub new_drawable:NewDrawable,
}
/// Original nullable getConstantState virtual result.
pub type GetConstantState=unsafe extern "C" fn(*const c_void,&DrawableValue,
    *mut bool,*mut DeclaredConstantState)->*mut c_void;

/// The SAME original nullable int[] supplied to Drawable.setState/onStateChange.
/// SDK accessors retain its resident owner and read or write that allocation;
/// a callback does not receive a copied state-vector DTO.
#[repr(C)]
#[derive(Clone)]
pub struct StateArray {
    pub(super) object: Reference,
    pub(super) length: unsafe extern "C" fn(*const c_void, *mut usize) -> *mut c_void,
    pub(super) get: unsafe extern "C" fn(*const c_void, i32, *mut i32) -> *mut c_void,
    pub(super) set: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
}

impl StateArray {
    /// Issues the original int[] and its indexed access operations together.
    ///
    /// # Safety
    /// All operations must use the same array owner. They obey the original
    /// bounds checks and write their outputs only when they succeed.
    pub unsafe fn from_owner_parts(
        object: Reference,
        length: unsafe extern "C" fn(*const c_void, *mut usize) -> *mut c_void,
        get: unsafe extern "C" fn(*const c_void, i32, *mut i32) -> *mut c_void,
        set: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    ) -> Self {
        Self { object, length, get, set }
    }

    /// Original array allocation through this issued descriptor.
    pub fn as_reference(&self) -> &Reference { &self.object }
}
/// Original protected onStateChange(int[]), preserving null and same array identity.
pub type State = unsafe extern "C" fn(*const c_void, &DrawableValue,
    *const StateArray, *mut bool) -> *mut c_void;

pub(super) const CLASS_OPERATIONS_VERSION: u32 = 8;

/// Finite original declaring-class overrides. Null slots inherit Drawable's
/// original base implementation; required abstract slots are checked at construction.
#[repr(C)]
#[derive(Clone)]
pub struct ClassOperations {
    /// Exact paired layout size, verified by the resident constructor.
    pub struct_size: u32,
    /// Same-platform SDK table revision.
    pub version: u32,
    /// Opaque original APP declaring fields; never interpreted by Frame.
    pub instance: Reference,
    /// Identity of the original typed SDK class in its declaring image.
    pub sdk_class_identity: usize,
    /// The declaring Looper owns the fields when true. Shared fields support concurrent retention.
    pub owner_local: bool,
    /// Original virtual implementations. An absent method inherits the declared superclass.
    pub overrides: OverrideTable,
}

/// Immutable original virtual implementations for an APP Drawable class.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OverrideTable {
    /// Actual draw override. None inherits the declared original superclass.
    pub draw: Option<Draw>,
    /// Original protected bounds callback.
    pub on_bounds_change: Option<Bounds>,
    /// Original abstract setAlpha implementation.
    pub set_alpha: Option<SetInt>,
    /// Original getAlpha override, otherwise base 255.
    pub get_alpha: Option<GetInt>,
    /// Original abstract setColorFilter implementation.
    pub set_color_filter: Option<SetObject>,
    /// Original getColorFilter override, otherwise null.
    pub get_color_filter: Option<GetObject>,
    /// Original optional bitmap filtering override.
    pub set_filter_bitmap: Option<SetBool>,
    /// Original abstract getOpacity implementation.
    pub get_opacity: Option<GetInt>,
    /// Original stateful predicate, otherwise false.
    pub is_stateful: Option<GetBool>,
    /// Original protected state-change callback, otherwise false.
    pub on_state_change: Option<State>,
    /// Original intrinsic width, otherwise -1.
    pub intrinsic_width: Option<GetInt>,
    /// Original intrinsic height, otherwise -1.
    pub intrinsic_height: Option<GetInt>,
    /// Original minimum width override, otherwise max(intrinsicWidth, 0).
    pub minimum_width: Option<GetInt>,
    /// Original minimum height override, otherwise max(intrinsicHeight, 0).
    pub minimum_height: Option<GetInt>,
    /// Original nullable factory state, otherwise null.
    pub get_constant_state: Option<GetConstantState>,
    /// Actual declaring four-argument inflate override. The selected original
    /// FixedScale override has an empty body and does not read any argument;
    /// Resources/parser/attrs/theme remain in their original caller, not copies.
    pub inflate_with_theme:Option<Void>,
    /// Original getOutline override on the same canonical mutable Outline
    /// argument. None inherits this allocation's actual Drawable superclass.
    pub get_outline:Option<SetObject>,
    /// Original isProjected override on this same Drawable. None explicitly
    /// inherits this allocation's actual superclass, including its true result.
    pub is_projected:Option<GetBool>,
    /// Original setTintList override. None inherits the declaring superclass.
    pub set_tint_list: Option<SetTintList>,
    /// Original legacy setTintMode override.
    pub set_tint_mode: Option<SetTintMode>,
    /// Original setTintBlendMode override.
    pub set_tint_blend_mode: Option<SetTintMode>,
}
