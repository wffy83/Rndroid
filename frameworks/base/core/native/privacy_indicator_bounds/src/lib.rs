// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.view.PrivacyIndicatorBounds' original four-rotation value.

#[cfg(not(native_framework_libcore))]
extern crate self as native_privacy_indicator_bounds;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};

/// Original nullable Rect array; rotation results retain these mutable members.
pub type StaticBounds = Option<Arc<Vec<Option<Arc<Mutex<Rect>>>>>>;

/// One independently allocated value; the initial array contains four null
/// Rect references and its rotation is Surface.ROTATION_0.
#[derive(Clone, Debug)]
pub struct PrivacyIndicatorBounds {
    #[allow(dead_code)] // First read is reached after DisplayContent is attached.
    static_bounds: StaticBounds,
    #[allow(dead_code)] // Rotation-dependent updates are later consumers.
    rotation: i32,
}

impl PrivacyIndicatorBounds {
    /// Original toString selects the nullable static bound using the original rotation.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let static_bounds = self.static_bounds.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = static_bounds.get(self.rotation as usize).ok_or_else(||
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={}; index={}", static_bounds.len(), self.rotation).to_utf16_vec())))?;
        Ok(format!("PrivacyIndicatorBounds {{static bounds={} rotation={}}}",
            bounds.as_ref().map_or_else(|| "null".to_owned(), |rect| rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_string_native()), self.rotation)
            .to_utf16_vec())
    }
    /// Executes the original no-argument constructor without filling null
    /// bounds, normalizing the array, or reading display state.
    pub fn new() -> Self {
        Self::with_rotation(0)
    }

    /// The separate `(new Rect[4], rotation)` constructor used when
    /// DisplayContent initializes its current bounds from DisplayInfo.
    pub fn with_rotation(rotation: i32) -> Self {
        Self { static_bounds: Some(Arc::new(vec![None; 4])), rotation }
    }

    /// Original explicit constructor used by updateStaticBounds. Unlike the
    /// generated Parcel constructor it accepts a null array without validation.
    /// The immutable received IPC array is shared by rotation-cache results.
    pub fn update_static_bounds(self: &Arc<Self>, bounds: StaticBounds) -> Arc<Self> {
        Arc::new(Self { static_bounds: bounds, rotation: self.rotation })
    }

    /// Original `rotate`: zero returns the same object, other rotations create
    /// a new object retaining the original four static bounds references.
    pub fn rotate(self: &Arc<Self>, rotation: i32) -> Arc<Self> {
        if rotation == 0 {
            return Arc::clone(self);
        }
        Arc::new(Self { static_bounds: self.static_bounds.clone(), rotation })
    }

    /// Original scale retains this allocation at one, otherwise copies each
    /// nonnull Rect and scales it, preserving every null entry and the rotation.
    pub fn scale(self: &Arc<Self>, scale: f32) -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        if scale == 1.0 { return Ok(Arc::clone(self)); }
        let static_bounds = self.static_bounds.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.iter().map(|original| {
            original.as_ref().map(|bounds| {
                let mut bounds = *bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                bounds.scale(scale); Arc::new(Mutex::new(bounds))
            })
        }).collect();
        Ok(Arc::new(Self { static_bounds: Some(Arc::new(static_bounds)), rotation: self.rotation }))
    }
    /// Original inset preserves this object at zero. Otherwise each nonnull
    /// Rect is a new clamped value, preserving nulls/array length/current rotation.
    pub fn inset(self: &Arc<Self>, insets: [i32; 4]) -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        if insets == [0; 4] { return Ok(self.clone()); }
        let [inset_left, inset_top, inset_right, inset_bottom] = insets;
        let bounds = self.static_bounds.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.iter().map(|original| original.as_ref().map(|original| {
            let original = *original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let left = original.left.wrapping_sub(inset_left).max(0);
            let top = original.top.wrapping_sub(inset_top).max(0);
            Arc::new(Mutex::new(Rect { left, top, right: original.right.wrapping_sub(inset_right).max(left),
                bottom: original.bottom.wrapping_sub(inset_bottom).max(top) }))
        })).collect();
        Ok(Arc::new(Self { static_bounds: Some(Arc::new(bounds)), rotation: self.rotation }))
    }

    /// Original generated constructor: read the nullable typed array and rotation
    /// before AnnotationValidations rejects a null array. Array length is not normalized.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy;
        let count = proxy::read_int(parcel);
        let bounds = if count < 0 { None } else {
            let mut bounds = Vec::new();
            bounds.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for _ in 0..count {
                bounds.push(if proxy::read_int(parcel) == 0 { None } else {
                    Some(Arc::new(Mutex::new(Rect { left: proxy::read_int(parcel), top: proxy::read_int(parcel),
                        right: proxy::read_int(parcel), bottom: proxy::read_int(parcel) })))
                });
            }
            Some(bounds)
        };
        let rotation = proxy::read_int(parcel);
        let static_bounds = Some(Arc::new(bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?));
        Ok(Arc::new(Self { static_bounds, rotation }))
    }

    /// Original generated typed-array envelope, including nullable Rect elements.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, _flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy;
        let original = native_binder_failure_sdk::status_to_callback_failure;
        proxy::write_int(parcel, self.static_bounds.as_ref().map_or(-1, |bounds| bounds.len() as i32)).map_err(original)?;
        for bounds in self.static_bounds.iter().flat_map(|bounds| bounds.iter()) {
            proxy::write_int(parcel, i32::from(bounds.is_some())).map_err(original)?;
            if let Some(bounds) = bounds {
                let bounds = *bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                for value in [bounds.left, bounds.top, bounds.right, bounds.bottom] {
                    proxy::write_int(parcel, value).map_err(original)?;
                }
            }
        }
        proxy::write_int(parcel, self.rotation).map_err(original)
    }
}

impl Default for PrivacyIndicatorBounds {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for PrivacyIndicatorBounds {
    fn eq(&self, other: &Self) -> bool {
        if self.rotation != other.rotation { return false; }
        match (&self.static_bounds, &other.static_bounds) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || (a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| {
                match (a, b) {
                    (None, None) => true,
                    (Some(a), Some(b)) => {
                        if Arc::ptr_eq(a, b) { return true; }
                        let a = *a.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        let b = *b.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        a == b
                    }
                    _ => false,
                }
            })),
            _ => false,
        }
    }
}
impl Eq for PrivacyIndicatorBounds {}
