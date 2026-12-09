// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original InsetsSourceControl and its mutable AIDL Array output wrapper.
//! SurfaceControls remain owned by libgui and their original Framework class;
//! no control provider, new leash, insets policy or alternate registry lives here.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_insets_source_control;
#[cfg(not(native_framework_libcore))]
extern crate native_surface_control_client;
#[cfg(not(native_framework_libcore))]
extern crate native_window_insets;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy::{read_int, write_int};
use crate::native_graphics_point_client::Point;
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::SurfaceControl;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
mod sdk_owner;

/// The same control supplied by InsetsSourceProvider. Arc cloning retains this
/// object; it is not the separate original copy constructor, which also copies
/// a nonnull native SurfaceControl and clears the source's skip-animation flag.
pub struct InsetsSourceControl {
    id: i32,
    source_type: i32,
    leash: Option<Arc<SurfaceControl>>,
    initially_visible: bool,
    surface_position: Option<Arc<Mutex<Point>>>,
    insets_hint: Mutex<Option<[i32; 4]>>,
    skip_animation_once: AtomicBool,
    parcelable_flags: AtomicI32,
}
impl InsetsSourceControl {
    /// Original six-argument constructor retains its Point and immutable Insets
    /// arguments, including true null values, without copying the mutable Point.
    pub fn new(id: i32, source_type: i32, leash: Option<Arc<SurfaceControl>>,
        initially_visible: bool, surface_position: Option<Arc<Mutex<Point>>>,
        insets_hint: Option<[i32; 4]>) -> Self {
        Self { id, source_type, leash, initially_visible, surface_position,
            insets_hint: Mutex::new(insets_hint), skip_animation_once: AtomicBool::new(false),
            parcelable_flags: AtomicI32::new(0) }
    }

    /// Original copy constructor: independently copy the native leash and Point,
    /// retain the immutable Insets value, then consume the source's one-shot flag.
    /// Parcelable flags are the new object's original zero field initializer.
    pub fn copy_of(other: &Self) -> Result<Self, CallbackFailure> {
        let leash = match &other.leash {
            Some(leash) => Some(SurfaceControl::copy_of(leash, "InsetsSourceControl")?),
            None => None,
        };
        let point = other.surface_position.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let point = *point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let hint = other.insets_hint();
        let copy = Self::new(other.id, other.source_type, leash, other.initially_visible,
            Some(Arc::new(Mutex::new(point))), hint);
        copy.skip_animation_once.store(other.get_and_clear_skip_animation_once(), Ordering::Relaxed);
        Ok(copy)
    }

    /// Same immutable provider-assigned source ID.
    pub fn id(&self) -> i32 { self.id }
    /// Same original InsetsType, not inferred from the ID during transport.
    pub fn source_type(&self) -> i32 { self.source_type }
    /// Same nullable control leash, independently rooted across its consumer call.
    pub fn leash(&self) -> Option<Arc<SurfaceControl>> { self.leash.clone() }
    /// The visibility copied at creation, not current InsetsSource visibility.
    pub fn initially_visible(&self) -> bool { self.initially_visible }
    /// Original Objects.hash of the seven fields, in argument order. Null
    /// Point/Insets hash as zero and the live one-shot flag is not consumed.
    pub fn hash_code(&self) -> Result<i32, CallbackFailure> {
        let leash = self.leash.as_ref().map_or(0, |leash| leash.identity_hash_code());
        let point = self.surface_position.as_ref().map_or(0, |point| {
            let point = point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            point.x.wrapping_mul(31).wrapping_add(point.y)
        });
        let hint = self.insets_hint().map_or(0, |hint| hint.into_iter().reduce(|hash, value|
            hash.wrapping_mul(31).wrapping_add(value)).unwrap());
        let boolean_hash = |value| if value { 1231 } else { 1237 };
        let values = [self.id, self.source_type, leash, boolean_hash(self.initially_visible),
            point, hint, boolean_hash(self.skip_animation_once.load(Ordering::Relaxed))];
        Ok(values.into_iter().fold(1i32, |hash, value| hash.wrapping_mul(31).wrapping_add(value)))
    }
    /// Original equals with its short-circuit order and live skip-animation read.
    /// Leash equality uses the original SurfaceControl mNativeHandle, not wrapper identity.
    pub fn equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        if std::ptr::eq(self, other) { return Ok(true); }
        if self.id != other.id || self.source_type != other.source_type { return Ok(false); }
        let leash_equal = match (&self.leash, &other.leash) {
            (None, None) => true,
            (Some(first), Some(second)) => Arc::ptr_eq(first, second) || first.is_same_surface(second),
            _ => false,
        };
        if !leash_equal || self.initially_visible != other.initially_visible { return Ok(false); }
        let first = self.surface_position.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let first = *first.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(second) = other.surface_position.as_ref() else { return Ok(false); };
        let second = *second.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if first != second { return Ok(false); }
        let first = self.insets_hint().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(first) != other.insets_hint() { return Ok(false); }
        Ok(self.skip_animation_once.load(Ordering::Relaxed) == other.skip_animation_once.load(Ordering::Relaxed))
    }
    /// Returns the same mutable Point allocation, not a computed frame position.
    pub fn surface_position(&self) -> Option<Arc<Mutex<Point>>> { self.surface_position.clone() }
    /// Mutates that same Point only when its two coordinates differ.
    pub fn set_surface_position(&self, left: i32, top: i32) -> Result<bool, CallbackFailure> {
        let point = self.surface_position.as_ref().ok_or_else(||
            native_throwable_sdk::null_pointer_message(Some(&
                "Attempt to invoke virtual method 'boolean android.graphics.Point.equals(int, int)' on a null object reference"
                    .to_utf16_vec())))?;
        let mut point = point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if point.x == left && point.y == top { return Ok(false); }
        point.set(left, top);
        Ok(true)
    }
    /// Same nullable immutable Insets value. This does not derive a hint from the frame.
    pub fn insets_hint(&self) -> Option<[i32; 4]> {
        *self.insets_hint.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original nullable Insets setter, without an animation or provider side effect.
    pub fn set_insets_hint(&self, hint: Option<[i32; 4]>) {
        *self.insets_hint.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = hint;
    }
    /// Original setter does not consume the flag.
    pub fn set_skip_animation_once(&self, skip: bool) {
        self.skip_animation_once.store(skip, Ordering::Relaxed);
    }

    /// Original toString fields, including the live flag without consuming it.
    pub fn description_utf16(&self) -> Vec<u16> {
        self.describe(false)
    }

    /// The provider's detailed dump includes its current leash and both boolean fields.
    pub fn dump_line_utf16(&self) -> Vec<u16> {
        self.describe(true)
    }

    fn describe(&self, detailed: bool) -> Vec<u16> {
        let kind = crate::native_window_insets::types_to_string(self.source_type);
        let position = self.surface_position.as_ref().map_or_else(|| "null".into(), |point| {
            let point = point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            format!("Point({}, {})", point.x, point.y)
        });
        let hint = self.insets_hint().map_or_else(|| "null".into(), |[left, top, right, bottom]|
            format!("Insets{{left={left}, top={top}, right={right}, bottom={bottom}}}"));
        let skip = self.skip_animation_once.load(Ordering::Relaxed);
        let id = self.id as u32;
        if detailed {
            let mut text = format!("InsetsSourceControl mId={id:x} mType={kind} mLeash=").to_utf16_vec();
            match &self.leash {
                Some(leash) => text.extend(leash.description_utf16()),
                None => text.extend("null".encode_utf16()),
            }
            text.extend(format!(" mInitiallyVisible={} mSurfacePosition={position} mInsetsHint={hint} mSkipAnimationOnce={skip}",
                self.initially_visible).encode_utf16());
            text
        } else {
            let visible = if self.initially_visible { " initiallyVisible" } else { "" };
            let skip = if skip { " skipAnimationOnce" } else { "" };
            format!("InsetsSourceControl: {{{id:x} mType={kind}{visible} mSurfacePosition={position} mInsetsHint={hint}{skip}}}")
                .to_utf16_vec()
        }
    }
    /// The original single read followed by clearing this same control's flag.
    pub fn get_and_clear_skip_animation_once(&self) -> bool {
        let skip = self.skip_animation_once.load(Ordering::Relaxed);
        self.skip_animation_once.store(false, Ordering::Relaxed);
        skip
    }
    /// Flags applied to the three nested typed-object writers, not the Array's flags.
    pub fn set_parcelable_flags(&self, flags: i32) {
        self.parcelable_flags.store(flags, Ordering::Relaxed);
    }
    /// Original release only calls the supplied consumer for a nonnull leash.
    /// The control itself and its Point/Insets fields are not reset on this call.
    pub fn release(&self, consumer: impl FnOnce(&SurfaceControl) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if let Some(leash) = &self.leash { consumer(leash)?; }
        Ok(())
    }

    /// Original Parcelable constructor order. Each nested typed object has its
    /// independent presence word; null Point/Insets are not replaced with zero.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let id = read_int(parcel);
        let source_type = read_int(parcel);
        let leash = if read_int(parcel) == 0 { None } else {
            let leash = SurfaceControl::new_uninitialized();
            leash.read_from_parcel(Some(parcel))?;
            Some(leash)
        };
        let initially_visible = read_int(parcel) != 0;
        let surface_position = if read_int(parcel) == 0 { None } else {
            // Point.CREATOR's two field reads retain their original x-then-y order.
            let point = Point { x: read_int(parcel), y: read_int(parcel) };
            Some(Arc::new(Mutex::new(point)))
        };
        let insets_hint = if read_int(parcel) == 0 { None } else {
            // Insets.CREATOR uses new Insets, not Insets.of's static NONE choice.
            Some([read_int(parcel), read_int(parcel), read_int(parcel), read_int(parcel)])
        };
        let skip = read_int(parcel) != 0;
        let control = Self::new(id, source_type, leash, initially_visible,
            surface_position, insets_hint);
        control.skip_animation_once.store(skip, Ordering::Relaxed);
        Ok(control)
    }

    /// Original seven-field writer. The outer Parcelable flags do not replace
    /// mParcelableFlags; SurfaceControl's return-value release occurs in its own
    /// writer before this control continues with Point/Insets/skip fields.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let write = |parcel: &mut BorrowedParcel<'_>, value|
            write_int(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure);
        write(parcel, self.id)?;
        write(parcel, self.source_type)?;
        write(parcel, i32::from(self.leash.is_some()))?;
        if let Some(leash) = &self.leash {
            leash.write_to_parcel(parcel, self.parcelable_flags.load(Ordering::Relaxed))?;
        }
        write(parcel, i32::from(self.initially_visible))?;
        write(parcel, i32::from(self.surface_position.is_some()))?;
        if let Some(point) = &self.surface_position {
            let point = *point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            write(parcel, point.x)?;
            write(parcel, point.y)?;
        }
        let hint = self.insets_hint();
        write(parcel, i32::from(hint.is_some()))?;
        if let Some(hint) = hint { for value in hint { write(parcel, value)?; } }
        write(parcel, i32::from(self.skip_animation_once.load(Ordering::Relaxed)))
    }
}

/// Original fixed-length InsetsSourceControl[] allocation. Local Binder calls
/// retain this same array: copying a control at one index changes that element
/// for every alias, without replacing the array or snapshotting its later reads.
pub struct ControlList {
    controls: Mutex<Vec<Option<Arc<InsetsSourceControl>>>>,
    length: usize,
}
impl ControlList {
    /// Original mutable array allocation retained across a direct Binder call.
    pub fn as_reference(self: &Arc<Self>) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts( Arc::into_raw(self.clone()).cast(),
            retain_list, release_list, LIST_REFERENCE_CLASS.identity()) }
    }
    /// Retain the same array without copying its live elements or controls.
    /// # Safety
    /// value is a live synchronous constructor-issued loan from this version.
    pub unsafe fn from_borrowed_reference(value: &native_application_abi::Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(LIST_REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "InsetsSourceControl array has another allocating issuer")));
        }
        retain_list(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
    /// Adopt the newly allocated array's elements and immutable length.
    pub fn new(controls: Vec<Option<Arc<InsetsSourceControl>>>) -> Self {
        let length = controls.len();
        Self { controls: Mutex::new(controls), length }
    }
    /// Same immutable Java array length, unaffected by replacing its elements.
    pub fn len(&self) -> usize { self.length }
    /// Whether the actual array length is zero, independently of null elements.
    pub fn is_empty(&self) -> bool { self.length == 0 }
    /// Read the element anew; retaining it does not freeze other array elements.
    /// # Safety
    /// The internal caller must supply an index less than this fixed array's len.
    pub unsafe fn get(&self, index: usize) -> Option<Arc<InsetsSourceControl>> {
        self.controls.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone()
    }
    /// Replace one element of this same array, releasing the former element only
    /// after the private borrow ends, including native leash/CloseGuard cleanup.
    /// # Safety
    /// The internal caller must supply an index less than this fixed array's len.
    pub unsafe fn set(&self, index: usize, control: Option<Arc<InsetsSourceControl>>) {
        let previous = std::mem::replace(&mut self.controls.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)[index], control);
        drop(previous);
    }
    /// Original createTypedArray nullable length and per-element presence words.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        let count = read_int(parcel);
        if count < 0 { return Ok(None); }
        let mut controls = Vec::new();
        for _ in 0..count {
            controls.push(if read_int(parcel) == 0 { None }
                else { Some(Arc::new(InsetsSourceControl::read_from_parcel(parcel)?)) });
        }
        Ok(Some(Arc::new(Self::new(controls))))
    }
    /// Original writeTypedArray, including actual null array and live elements.
    pub fn write_to_parcel(controls: Option<&Self>, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        write_int(parcel, controls.map_or(-1, |controls| controls.len() as i32))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if let Some(controls) = controls {
            for index in 0..controls.len() {
                let control = unsafe { controls.get(index) };
                write_int(parcel, i32::from(control.is_some()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(control) = control { control.write_to_parcel(parcel)?; }
            }
        }
        Ok(())
    }
}

// API: M:android.view.IDisplayWindowInsetsController#insetsControlChanged(android.view.InsetsState,android.view.InsetsSourceControl[])
unsafe extern "C" fn retain_list(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<ControlList>());
}
// API: M:android.view.IDisplayWindowInsetsController#insetsControlChanged(android.view.InsetsState,android.view.InsetsSourceControl[])
unsafe extern "C" fn release_list(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<ControlList>()));
}

/// Original InsetsSourceControl.Array, initially holding a null array. Its Arc
/// list is the actual mutable array identity; null, empty and null elements remain
/// distinct. The wrapper is never replaced by an AIDL out-parameter read.
#[derive(Default)]
pub struct Array {
    controls: Mutex<Option<Arc<ControlList>>>,
}
impl Array {
    /// Original setter assigns this same list reference, without copying its controls.
    pub fn set(&self, controls: Option<Arc<ControlList>>) {
        let previous = std::mem::replace(&mut *self.controls.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), controls);
        // A control's last release can invoke original Surface/CloseGuard code.
        // No extra fields guard may span that callback or owner destruction.
        drop(previous);
    }
    /// Original getter retains that same array allocation.
    pub fn get(&self) -> Option<Arc<ControlList>> {
        self.controls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Parcel.createTypedArray uses a negative length for null. Failure leaves the
    /// old mControls assignment unchanged, while successfully read local elements
    /// retain their SurfaceControl roots through constructor errors and final release.
    pub fn read_from_parcel(&self, parcel: &BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let controls = ControlList::read_from_parcel(parcel)?;
        self.set(controls);
        Ok(())
    }
    /// Original nullable typed-array writer; element presence and each element's
    /// private parcelable flags are preserved independently of the outer flags.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let controls = self.get();
        ControlList::write_to_parcel(controls.as_deref(), parcel)
    }
}

static LIST_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
