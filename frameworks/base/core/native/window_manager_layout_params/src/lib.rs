// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WindowManager.LayoutParams, folded only into the shared Framework artifact.
//! Window, WindowManagerImpl/Global and ViewRoot retain this exact class, not copied facades.

#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_window_manager_layout_params;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_insets;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_source;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_window_insets;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;

/// Original InsetsFrameProvider objects used by this class's providedInsets field.
pub mod insets_frame_provider;
mod parcel;
mod sdk;
mod insets_sdk;
use binder::SpIBinder;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64};

/// Original final LayoutParams.insetsFlags object, separate from inset-fitting masks.
pub struct InsetsFlags {
    /// Original system-bar appearance request.
    pub appearance: AtomicI32,
    /// Original behavior, initially BEHAVIOR_DEFAULT.
    pub behavior: AtomicI32,
}
impl Default for InsetsFlags {
    fn default() -> Self { Self { appearance: AtomicI32::new(0), behavior: AtomicI32::new(1) } }
}

/// The original mutable LayoutParams object, shared by its actual Window and attach readers.
#[repr(transparent)]
pub struct WindowAttributes { storage: std::mem::ManuallyDrop<WindowAttributesData> }

/// Original LayoutParams fields, retired once in their declaring owner.
#[doc(hidden)]
pub struct WindowAttributesData {
    /// Original LayoutParams.width, initially MATCH_PARENT.
    pub width: AtomicI32,
    /// Original LayoutParams.height, initially MATCH_PARENT.
    pub height: AtomicI32,
    /// Original horizontal offset, initially zero.
    pub x: AtomicI32,
    /// Original vertical offset, initially zero.
    pub y: AtomicI32,
    /// Original placement gravity, initially unspecified.
    pub gravity: AtomicI32,
    /// Original fractional horizontal margin, not a computed pixel offset.
    pub horizontal_margin: Mutex<f32>,
    /// Original fractional vertical margin, not a computed pixel offset.
    pub vertical_margin: Mutex<f32>,
    /// Original final mutable surfaceInsets rectangle.
    pub surface_insets: Mutex<crate::native_rect::Rect>,
    /// Original horizontal layout weight.
    pub horizontal_weight: Mutex<f32>,
    /// Original vertical layout weight.
    pub vertical_weight: Mutex<f32>,
    /// Original LayoutParams.type, initially TYPE_APPLICATION.
    pub window_type: AtomicI32,
    /// Original LayoutParams.format, initially OPAQUE.
    pub format: AtomicI32,
    /// Original mutable LayoutParams.flags bitmask.
    pub flags: AtomicI32,
    /// LayoutParams.privateFlags, mutated on this same original attribute object.
    pub private_flags: AtomicI32,
    /// Original LayoutParams.softInputMode, initially unspecified.
    pub soft_input_mode: AtomicI32,
    /// LayoutParams.windowAnimations, initially no animation resource.
    pub window_animations: AtomicI32,
    /// Original deprecated memoryType field. It is still locally writable;
    /// original Parcel and copyFrom do not transfer this unused field.
    pub memory_type: AtomicI32,
    /// LayoutParams.dimAmount's original floating-point storage.
    pub dim_amount: Mutex<f32>,
    /// Original alpha, initially one, copied into the same WindowStateAnimator.
    pub alpha: Mutex<f32>,
    /// Original screen brightness override, initially BRIGHTNESS_OVERRIDE_NONE.
    pub screen_brightness: Mutex<f32>,
    /// Original button brightness override, initially BRIGHTNESS_OVERRIDE_NONE.
    pub button_brightness: Mutex<f32>,
    /// Original screenOrientation, initially UNSPECIFIED.
    pub screen_orientation: AtomicI32,
    /// Original rotation animation, initially ROTATE.
    pub rotation_animation: AtomicI32,
    /// Original preferred frame rate.
    pub preferred_refresh_rate: Mutex<f32>,
    /// Original preferred display mode identifier.
    pub preferred_display_mode_id: AtomicI32,
    /// Original minimum display refresh rate preference.
    pub preferred_min_display_refresh_rate: Mutex<f32>,
    /// Original maximum display refresh rate preference.
    pub preferred_max_display_refresh_rate: Mutex<f32>,
    /// Original private display flags.
    pub display_flags: AtomicI32,
    /// Original legacy system UI visibility, distinct from subtree visibility.
    pub system_ui_visibility: AtomicI32,
    /// Original collected subtree system UI visibility.
    pub subtree_system_ui_visibility: AtomicI32,
    /// Original presence of system UI visibility listeners.
    pub has_system_ui_listeners: AtomicBool,
    /// Original cutout-mode field, not a separate display policy.
    pub layout_in_display_cutout_mode: AtomicI32,
    /// Original LayoutParams inset fitting masks.
    pub fit_insets_types: AtomicI32,
    /// Original LayoutParams inset fitting sides.
    pub fit_insets_sides: AtomicI32,
    /// Original getFitInsetsIgnoringVisibility state, initially false.
    pub fit_insets_ignoring_visibility: AtomicBool,
    /// Original inputFeatures; NO_INPUT_CHANNEL is read from these live attributes.
    pub input_features: AtomicI32,
    /// Original user-activity timeout, initially minus one.
    pub user_activity_timeout: AtomicI64,
    /// Original manual-surface-inset flag.
    pub has_manual_surface_insets: AtomicBool,
    /// Original receiveInsetsIgnoringZOrder flag.
    pub receive_insets_ignoring_z_order: AtomicBool,
    /// Original nullable providedInsets array, including nullable typed elements.
    pub provided_insets: Mutex<Option<insets_frame_provider::InsetsFrameProviders>>,
    /// Original preservePreviousSurfaceInsets, initially true.
    pub preserve_previous_surface_insets: AtomicBool,
    /// Original accessibility anchor node identity, initially UNDEFINED_NODE_ID.
    pub accessibility_id_of_anchor: AtomicI64,
    /// Original creation-time hide timeout, initially minus one.
    pub hide_timeout_milliseconds: AtomicI64,
    /// Original final InsetsFlags allocation.
    pub insets_flags: InsetsFlags,
    /// Original rounded-corner-frame flag.
    pub insets_rounded_corner_frame: AtomicBool,
    /// Original wallpaper touch-event choice, initially true.
    pub wallpaper_touch_events_enabled: AtomicBool,
    /// Original private blur-behind radius.
    pub blur_behind_radius: AtomicI32,
    /// Original nullable LayoutParams.token.
    pub token: Mutex<Option<SpIBinder>>,
    /// Same nullable LayoutParams.mWindowContextToken, assigned by WindowManagerImpl.
    pub window_context_token: Mutex<Option<SpIBinder>>,
    /// Original nullable immutable LayoutParams.packageName String allocation.
    /// Copies retain the same String, rather than an unrooted character-buffer address.
    pub package_name: Mutex<Option<Arc<[u16]>>>,
    /// Original LayoutParams color mode, initially default.
    pub color_mode: AtomicI32,
    /// Original minimal post-processing request, initially false.
    pub prefer_minimal_post_processing: AtomicBool,
    /// LayoutParams.mTitle's same immutable String, initially null. getTitle's
    /// empty projection does not change this field or its Parcel representation.
    pub title: Mutex<Option<Arc<[u16]>>>,
    /// LayoutParams.accessibilityTitle, distinct from mTitle and initially null.
    pub accessibility_title: Mutex<Option<Vec<u16>>>,
    // Same nullable typed-array allocation. The reached Parcel constructor creates an
    // acyclic tree; no unpaired public mutator exposes a new owning back edge.
    params_for_rotation: Mutex<Option<Arc<Vec<Option<WindowAttributesReference>>>>>,
    // Original mCompatibilityParamsBackup, allocated on the first backup only.
    // Neither Parcel nor copyFrom copies this receiver's private backup object.
    compatibility_params_backup: Mutex<Option<[i32; 4]>>,
}
impl std::ops::Deref for WindowAttributes {
    type Target = WindowAttributesData;
    #[inline(always)]
    fn deref(&self) -> &WindowAttributesData { &self.storage }
}
impl std::ops::DerefMut for WindowAttributes {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut WindowAttributesData { &mut self.storage }
}
impl Drop for WindowAttributes {
    #[inline(never)]
    fn drop(&mut self) {
        // The transparent inline fields are initialized and retired exactly once.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
impl Default for WindowAttributes {
    fn default() -> Self { Self { storage: std::mem::ManuallyDrop::new(WindowAttributesData { width: AtomicI32::new(-1), height: AtomicI32::new(-1),
        x: AtomicI32::new(0), y: AtomicI32::new(0), gravity: AtomicI32::new(0),
        horizontal_margin: Mutex::new(0.0), vertical_margin: Mutex::new(0.0),
        surface_insets: Mutex::new(crate::native_rect::Rect::default()),
        horizontal_weight: Mutex::new(0.0), vertical_weight: Mutex::new(0.0),
        window_type: AtomicI32::new(2), format: AtomicI32::new(-1),
        flags: AtomicI32::new(0), private_flags: AtomicI32::new(0),
        soft_input_mode: AtomicI32::new(0), window_animations: AtomicI32::new(0), memory_type: AtomicI32::new(0),
        dim_amount: Mutex::new(1.0), layout_in_display_cutout_mode: AtomicI32::new(0),
        alpha: Mutex::new(1.0), screen_brightness: Mutex::new(-1.0),
        button_brightness: Mutex::new(-1.0), screen_orientation: AtomicI32::new(-1),
        rotation_animation: AtomicI32::new(0), preferred_refresh_rate: Mutex::new(0.0),
        preferred_display_mode_id: AtomicI32::new(0), preferred_min_display_refresh_rate: Mutex::new(0.0),
        preferred_max_display_refresh_rate: Mutex::new(0.0), display_flags: AtomicI32::new(0),
        system_ui_visibility: AtomicI32::new(0), subtree_system_ui_visibility: AtomicI32::new(0),
        has_system_ui_listeners: AtomicBool::new(false),
        fit_insets_types: AtomicI32::new(519), fit_insets_sides: AtomicI32::new(15),
        fit_insets_ignoring_visibility: AtomicBool::new(false), input_features: AtomicI32::new(0),
        user_activity_timeout: AtomicI64::new(-1), has_manual_surface_insets: AtomicBool::new(false),
        receive_insets_ignoring_z_order: AtomicBool::new(false),
        provided_insets: Mutex::new(None),
        preserve_previous_surface_insets: AtomicBool::new(true),
        accessibility_id_of_anchor: AtomicI64::new(0x7fff_ffff_7fff_ffff),
        hide_timeout_milliseconds: AtomicI64::new(-1), insets_flags: InsetsFlags::default(),
        insets_rounded_corner_frame: AtomicBool::new(false), wallpaper_touch_events_enabled: AtomicBool::new(true),
        blur_behind_radius: AtomicI32::new(0),
        token: Mutex::new(None), window_context_token: Mutex::new(None),
        package_name: Mutex::new(None), color_mode: AtomicI32::new(0),
        prefer_minimal_post_processing: AtomicBool::new(false), title: Mutex::new(None),
        accessibility_title: Mutex::new(None), params_for_rotation: Mutex::new(None),
        compatibility_params_backup: Mutex::new(None) }), } }
}

impl WindowAttributes {
    /// Original compatibility scale, in x/y/positive-width/positive-height order.
    /// Arithmetic is float before Java's saturating float-to-int cast; nonpositive
    /// layout size sentinels remain unchanged, including MATCH_PARENT/WRAP_CONTENT.
    pub fn scale(&self, scale: f32) {
        use std::sync::atomic::Ordering::Relaxed;
        self.x.store((self.x.load(Relaxed) as f32 * scale + 0.5_f32) as i32, Relaxed);
        self.y.store((self.y.load(Relaxed) as f32 * scale + 0.5_f32) as i32, Relaxed);
        if self.width.load(Relaxed) > 0 {
            self.width.store((self.width.load(Relaxed) as f32 * scale + 0.5_f32) as i32, Relaxed);
        }
        if self.height.load(Relaxed) > 0 {
            self.height.store((self.height.load(Relaxed) as f32 * scale + 0.5_f32) as i32, Relaxed);
        }
    }

    /// Original setSurfaceInsets after the caller's actual View.getZ evaluation.
    /// Multiplication is float before Math.ceil promotes it to double; the cast
    /// preserves Java's NaN/overflow saturation, and only zero clears old insets.
    pub fn set_surface_insets(&self, z: f32, manual: bool, preserve: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        let inset = f64::from(z * 2.0).ceil() as i32;
        {
            let mut bounds = self.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if inset == 0 { *bounds = crate::native_rect::Rect::default(); }
            else {
                bounds.left = inset.max(bounds.left);
                bounds.top = inset.max(bounds.top);
                bounds.right = inset.max(bounds.right);
                bounds.bottom = inset.max(bounds.bottom);
            }
        }
        self.has_manual_surface_insets.store(manual, Relaxed);
        self.preserve_previous_surface_insets.store(preserve, Relaxed);
    }

    /// Original four-field compatibility backup; reuse this receiver's array.
    pub fn backup(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        let mut backup = self.compatibility_params_backup.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let backup = backup.get_or_insert([0; 4]);
        backup[0] = self.x.load(Relaxed);
        backup[1] = self.y.load(Relaxed);
        backup[2] = self.width.load(Relaxed);
        backup[3] = self.height.load(Relaxed);
    }

    /// Original restore: no-op before backup, otherwise only coordinates/size.
    pub fn restore(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(backup) = *self.compatibility_params_backup.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            self.x.store(backup[0], Relaxed);
            self.y.store(backup[1], Relaxed);
            self.width.store(backup[2], Relaxed);
            self.height.store(backup[3], Relaxed);
        }
    }

    /// Original getTitle projection; nullable mTitle remains unchanged for Parcel.
    pub fn get_title(&self) -> Vec<u16> {
        self.title.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref().map_or_else(Vec::new, <[u16]>::to_vec)
    }

    /// Original copyFrom order, including assignment before the rotation-array
    /// recursion check. Earlier mutations survive the original exception.
    pub fn copy_from(&self, other: &Self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        use std::sync::atomic::Ordering::Relaxed;
        let mut changes = 0_i32;
        macro_rules! scalar {
            ($field:ident, $mask:expr) => {{
                let incoming = other.$field.load(Relaxed);
                if self.$field.load(Relaxed) != incoming {
                    self.$field.store(incoming, Relaxed);
                    changes |= $mask;
                }
            }};
        }
        macro_rules! float {
            ($field:ident, $mask:expr) => {{
                let incoming = *other.$field.lock().unwrap();
                let mut current = self.$field.lock().unwrap();
                if *current != incoming { *current = incoming; changes |= $mask; }
            }};
        }
        scalar!(width, 1);
        scalar!(height, 1);
        scalar!(x, 1);
        scalar!(y, 1);
        float!(horizontal_weight, 1);
        float!(vertical_weight, 1);
        float!(horizontal_margin, 1);
        float!(vertical_margin, 1);
        scalar!(window_type, 1 << 1);
        let incoming_flags = other.flags.load(Relaxed);
        let old_flags = self.flags.load(Relaxed);
        if old_flags != incoming_flags {
            if (old_flags ^ incoming_flags) & (0x0400_0000 | 0x0800_0000) != 0 {
                changes |= 1 << 19;
            }
            self.flags.store(incoming_flags, Relaxed);
            changes |= 1 << 2;
        }
        scalar!(private_flags, 1 << 17);
        scalar!(soft_input_mode, 1 << 9);
        scalar!(layout_in_display_cutout_mode, 1);
        scalar!(gravity, 1);
        scalar!(format, 1 << 3);
        scalar!(window_animations, 1 << 4);
        if self.token.lock().unwrap().is_none() {
            let incoming = other.token.lock().unwrap().clone();
            *self.token.lock().unwrap() = incoming;
        }
        if self.window_context_token.lock().unwrap().is_none() {
            let incoming = other.window_context_token.lock().unwrap().clone();
            *self.window_context_token.lock().unwrap() = incoming;
        }
        if self.package_name.lock().unwrap().is_none() {
            let incoming = other.package_name.lock().unwrap().clone();
            *self.package_name.lock().unwrap() = incoming;
        }
        let incoming_title = other.title.lock().unwrap().clone();
        let old_title = {
            let mut current = self.title.lock().unwrap();
            if *current != incoming_title && incoming_title.is_some() {
                changes |= 1 << 6;
                Some(std::mem::replace(&mut *current, incoming_title))
            } else { None }
        };
        drop(old_title);
        float!(alpha, 1 << 7);
        float!(dim_amount, 1 << 5);
        float!(screen_brightness, 1 << 11);
        float!(button_brightness, 1 << 13);
        scalar!(rotation_animation, 1 << 12);
        scalar!(screen_orientation, 1 << 10);
        float!(preferred_refresh_rate, 1 << 21);
        scalar!(preferred_display_mode_id, 1 << 23);
        float!(preferred_min_display_refresh_rate, 1 << 30);
        float!(preferred_max_display_refresh_rate, i32::MIN);
        scalar!(display_flags, 1 << 22);
        if self.system_ui_visibility.load(Relaxed) != other.system_ui_visibility.load(Relaxed)
            || self.subtree_system_ui_visibility.load(Relaxed)
                != other.subtree_system_ui_visibility.load(Relaxed) {
            self.system_ui_visibility.store(other.system_ui_visibility.load(Relaxed), Relaxed);
            self.subtree_system_ui_visibility.store(other.subtree_system_ui_visibility.load(Relaxed), Relaxed);
            changes |= 1 << 14;
        }
        scalar!(has_system_ui_listeners, 1 << 15);
        scalar!(input_features, 1 << 16);
        scalar!(user_activity_timeout, 1 << 18);
        let incoming_insets = *other.surface_insets.lock().unwrap();
        let mut current_insets = self.surface_insets.lock().unwrap();
        if *current_insets != incoming_insets {
            *current_insets = incoming_insets;
            changes |= 1 << 20;
        }
        drop(current_insets);
        scalar!(has_manual_surface_insets, 1 << 20);
        scalar!(receive_insets_ignoring_z_order, 1 << 20);
        scalar!(preserve_previous_surface_insets, 1 << 20);
        scalar!(accessibility_id_of_anchor, 1 << 24);
        let incoming_title = other.accessibility_title.lock().unwrap().clone();
        let old_title = {
            let mut current = self.accessibility_title.lock().unwrap();
            if incoming_title.is_some() && *current != incoming_title {
                changes |= 1 << 25;
                Some(std::mem::replace(&mut *current, incoming_title))
            } else { None }
        };
        drop(old_title);
        scalar!(color_mode, 1 << 26);
        scalar!(prefer_minimal_post_processing, 1 << 28);
        scalar!(blur_behind_radius, 1 << 29);
        self.hide_timeout_milliseconds.store(other.hide_timeout_milliseconds.load(Relaxed), Relaxed);
        for (current, incoming) in [
            (&self.insets_flags.appearance, &other.insets_flags.appearance),
            (&self.insets_flags.behavior, &other.insets_flags.behavior),
        ] {
            let value = incoming.load(Relaxed);
            if current.load(Relaxed) != value {
                current.store(value, Relaxed);
                changes |= 1 << 27;
            }
        }
        scalar!(fit_insets_types, 1);
        scalar!(fit_insets_sides, 1);
        scalar!(fit_insets_ignoring_visibility, 1);
        let incoming = other.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let current = self.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !insets_frame_provider::providers_equal(&current, &incoming) {
            let previous = std::mem::replace(&mut *self.provided_insets.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), incoming);
            changes |= 1;
            drop(previous);
        }
        scalar!(insets_rounded_corner_frame, 1);
        let incoming = other.params_for_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let current = self.params_for_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let same = match (&current, &incoming) {
            (None, None) => true,
            (Some(current), Some(incoming)) => Arc::ptr_eq(current, incoming),
            _ => false,
        };
        if !same {
            // Native ownership cannot keep an illegal direct self-cycle alive
            // after the original recursive-params failure. Earlier fields keep
            // their original committed prefix; reject only this owning edge.
            if incoming.as_ref().is_some_and(|values| values.iter().flatten()
                .any(|value| std::ptr::eq(value.attributes(), self))) {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"Params cannot contain params recursively.".to_utf16_vec())));
            }
            if changes & 1 == 0 {
                match (&current, &incoming) {
                    (Some(current), Some(incoming)) if current.len() == incoming.len() => {
                        for (current, incoming) in current.iter().zip(incoming.iter()).rev() {
                            let current = current.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            let incoming = incoming.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            if current.attributes().has_layout_diff(incoming.attributes()) {
                                changes |= 1;
                                break;
                            }
                        }
                    }
                    _ => changes |= 1,
                }
            }
            let previous = std::mem::replace(&mut *self.params_for_rotation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), incoming);
            drop(previous);
            self.check_non_recursive_params()?;
        }
        scalar!(wallpaper_touch_events_enabled, 1);
        Ok(changes)
    }
    fn has_layout_diff(&self, other: &Self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        for (first, second) in [(&self.width, &other.width), (&self.height, &other.height),
            (&self.x, &other.x), (&self.y, &other.y)] {
            if first.load(Relaxed) != second.load(Relaxed) { return true; }
        }
        for (first, second) in [(&self.horizontal_margin, &other.horizontal_margin),
            (&self.vertical_margin, &other.vertical_margin)] {
            let first = *first.lock().unwrap();
            let second = *second.lock().unwrap();
            if first != second { return true; }
        }
        if self.layout_in_display_cutout_mode.load(Relaxed) != other.layout_in_display_cutout_mode.load(Relaxed)
            || self.gravity.load(Relaxed) != other.gravity.load(Relaxed) { return true; }
        let first = self.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let second = other.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        !insets_frame_provider::providers_equal(&first, &second)
            || self.fit_insets_types.load(Relaxed) != other.fit_insets_types.load(Relaxed)
            || self.fit_insets_sides.load(Relaxed) != other.fit_insets_sides.load(Relaxed)
            || self.fit_insets_ignoring_visibility.load(Relaxed) != other.fit_insets_ignoring_visibility.load(Relaxed)
    }
    fn check_non_recursive_params(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let values = self.params_for_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(values) = values {
            for value in values.iter().rev() {
                let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if value.attributes().params_for_rotation.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&
                        "Params cannot contain params recursively.".to_utf16_vec())));
                }
            }
        }
        Ok(())
    }
    /// Original LayoutParams.isFullscreen reads offsets before the two MATCH_PARENT
    /// dimensions. It is not inferred from flags, actual frame size or parent bounds.
    pub fn is_fullscreen(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        self.x.load(Relaxed) == 0 && self.y.load(Relaxed) == 0
            && self.width.load(Relaxed) == -1 && self.height.load(Relaxed) == -1
    }
}

/// SDK lease to Window.getAttributes()'s actual final LayoutParams object. Cloning retains
/// that object, so synchronous APP changes remain visible to H/addView and later callbacks.
#[derive(Clone)]
pub struct WindowAttributesReference(Arc<WindowAttributes>);
impl WindowAttributesReference {
    /// Original forRotation preserves the selected LayoutParams allocation.
    pub fn for_rotation(&self, rotation: i32) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let values = self.0.params_for_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(values) = values else { return Ok(self.clone()); };
        if values.len() as i64 <= i64::from(rotation) { return Ok(self.clone()); }
        if rotation < 0 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={}; index={rotation}", values.len()).encode_utf16().collect::<Vec<_>>())));
        }
        Ok(values[rotation as usize].clone().unwrap_or_else(|| self.clone()))
    }
    /// Roots this same constructor-owned LayoutParams allocation; it does not copy fields.
    pub fn from_attributes(attributes: Arc<WindowAttributes>) -> Self { Self(attributes) }
    /// Borrow this exact original mutable attribute object.
    pub fn attributes(&self) -> &WindowAttributes { &self.0 }
    /// Compare original LayoutParams allocation identity, not its current values.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    /// Retain this same Window.getAttributes SDK object without reading or
    /// copying any of its mutable fields.
    /// # Safety
    /// reference is live and issued by this exact LayoutParams owner. Matching
    /// operations alone cannot make an arbitrary foreign payload valid.
    pub unsafe fn from_borrowed_reference(reference: &native_application_abi::Reference) -> Option<Self> {
        if !reference.has_class(ATTRIBUTES_REFERENCE_CLASS.identity()) { return None; }
        Arc::increment_strong_count(reference.as_ptr().cast::<WindowAttributes>());
        Some(Self(Arc::from_raw(reference.as_ptr().cast::<WindowAttributes>())))
    }
    /// One outward SDK lease to these same mutable LayoutParams.
    pub fn as_reference(&self) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts( Arc::into_raw(Arc::clone(&self.0)).cast(),
            retain_attributes, release_attributes, ATTRIBUTES_REFERENCE_CLASS.identity()) }
    }
}

// Returned ownership operations of this original public API, not private object getters.
// API: M:android.view.Window#getAttributes()
unsafe extern "C" fn retain_attributes(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<WindowAttributes>());
}
// API: M:android.view.Window#getAttributes()
unsafe extern "C" fn release_attributes(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<WindowAttributes>()));
}

fn diagnostic_ascii(text:&mut Vec<u16>,value:&str){text.extend(value.encode_utf16());}
fn diagnostic_separator(text:&mut Vec<u16>,prefix:&[u16],name:&str){
    let separator=native_system::line_separator();
    match &separator{Some(value)=>text.extend_from_slice(value.units()),None=>diagnostic_ascii(text,"null")}
    text.extend_from_slice(prefix);diagnostic_ascii(text,name);
}
fn diagnostic_soft_input_mode(mode:i32)->Result<String,native_handler_runtime::CallbackFailure>{
    let mut text=String::new();let state=mode&0x0f;
    if state!=0{
        text.push_str("state=");
        text.push_str(&match state{1=>"unchanged".to_owned(),2=>"hidden".to_owned(),3=>"always_hidden".to_owned(),
            4=>"visible".to_owned(),5=>"always_visible".to_owned(),value=>value.to_string()});text.push(' ');
    }
    let adjust=mode&0xf0;
    if adjust!=0{
        text.push_str("adjust=");text.push_str(&match adjust{0x10=>"resize".to_owned(),0x20=>"pan".to_owned(),
            0x30=>"nothing".to_owned(),value=>value.to_string()});text.push(' ');
    }
    if mode&0x100!=0{text.push_str("forwardNavigation ");}
    if text.pop().is_none(){
        // Existing Android constructor ABI, not a new seam: original
        // StringBuilder.deleteCharAt(-1) throws this actual int constructor.
        extern "C"{fn native_string_index_out_of_bounds_exception_sdk_new_index(index:i32)->native_throwable_sdk::ConstructorResult;}
        return Err(unsafe{native_throwable_sdk::constructor_failure(
            native_string_index_out_of_bounds_exception_sdk_new_index(-1))});
    }
    Ok(text)
}
impl WindowAttributes {
    /// Original LayoutParams.toString(prefix), reading this same mutable owner.
    /// Field storage loans end before shared formatter/Core calls; original
    /// conditions, unknown enum values, UTF-16 prefix and line separator remain.
    pub fn diagnostic_text(&self,prefix:&[u16])->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
        use std::sync::atomic::Ordering::Relaxed;
        use crate::native_view_debug::{FlagField,flags_to_string};
        let mut text=Vec::new();diagnostic_ascii(&mut text,"{(");
        diagnostic_ascii(&mut text,&self.x.load(Relaxed).to_string());diagnostic_ascii(&mut text,",");
        diagnostic_ascii(&mut text,&self.y.load(Relaxed).to_string());diagnostic_ascii(&mut text,")(");
        let width=self.width.load(Relaxed);diagnostic_ascii(&mut text,&match width{-1=>"fill".to_owned(),-2=>"wrap".to_owned(),v=>v.to_string()});
        diagnostic_ascii(&mut text,"x");let height=self.height.load(Relaxed);
        diagnostic_ascii(&mut text,&match height{-1=>"fill".to_owned(),-2=>"wrap".to_owned(),v=>v.to_string()});diagnostic_ascii(&mut text,")");
        for (field,label,default) in [(&self.horizontal_margin," hm=",0.0),(&self.vertical_margin," vm=",0.0)]{
            let value=*field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if value!=default{diagnostic_ascii(&mut text,label);let value=*field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                diagnostic_ascii(&mut text,&native_float_client::to_string(value));}
        }
        if self.gravity.load(Relaxed)!=0{diagnostic_ascii(&mut text," gr=");
            diagnostic_ascii(&mut text,&crate::native_view_gravity::to_string(self.gravity.load(Relaxed)));}
        if self.soft_input_mode.load(Relaxed)!=0{diagnostic_ascii(&mut text," sim={");
            diagnostic_ascii(&mut text,&diagnostic_soft_input_mode(self.soft_input_mode.load(Relaxed))?);diagnostic_ascii(&mut text,"}");}
        if self.layout_in_display_cutout_mode.load(Relaxed)!=0{
            diagnostic_ascii(&mut text," layoutInDisplayCutoutMode=");
            let value=self.layout_in_display_cutout_mode.load(Relaxed);
            diagnostic_ascii(&mut text,&match value{0=>"default".to_owned(),1=>"shortEdges".to_owned(),2=>"never".to_owned(),3=>"always".to_owned(),v=>format!("unknown({v})")});
        }
        diagnostic_ascii(&mut text," ty=");diagnostic_ascii(&mut text,&crate::native_view_debug::window_type_to_string(self.window_type.load(Relaxed)));
        if self.format.load(Relaxed)!=-1{diagnostic_ascii(&mut text," fmt=");
            diagnostic_ascii(&mut text,&crate::native_graphics_pixel_format::format_to_string(self.format.load(Relaxed)));}
        if self.window_animations.load(Relaxed)!=0{diagnostic_ascii(&mut text," wanim=0x");
            diagnostic_ascii(&mut text,&format!("{:x}",self.window_animations.load(Relaxed)));}
        if self.screen_orientation.load(Relaxed)!=-1{diagnostic_ascii(&mut text," or=");
            diagnostic_ascii(&mut text,&native_activity_info_config::screen_orientation_to_string(self.screen_orientation.load(Relaxed)));}
        for (field,label,default) in [(&self.alpha," alpha=",1.0),(&self.screen_brightness," sbrt=",-1.0),(&self.button_brightness," bbrt=",-1.0)]{
            let value=*field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if value!=default{diagnostic_ascii(&mut text,label);let value=*field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                diagnostic_ascii(&mut text,&native_float_client::to_string(value));}
        }
        if self.rotation_animation.load(Relaxed)!=0{
            diagnostic_ascii(&mut text," rotAnim=");let value=self.rotation_animation.load(Relaxed);
            diagnostic_ascii(&mut text,&match value{-1=>"UNSPECIFIED".to_owned(),0=>"ROTATE".to_owned(),1=>"CROSSFADE".to_owned(),2=>"JUMPCUT".to_owned(),3=>"SEAMLESS".to_owned(),v=>v.to_string()});
        }
        let refresh=*self.preferred_refresh_rate.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if refresh!=0.0{diagnostic_ascii(&mut text," preferredRefreshRate=");let value=*self.preferred_refresh_rate.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            diagnostic_ascii(&mut text,&native_float_client::to_string(value));}
        if self.preferred_display_mode_id.load(Relaxed)!=0{diagnostic_ascii(&mut text," preferredDisplayMode=");
            diagnostic_ascii(&mut text,&self.preferred_display_mode_id.load(Relaxed).to_string());}
        for (field,label) in [(&self.preferred_min_display_refresh_rate," preferredMinDisplayRefreshRate="),(&self.preferred_max_display_refresh_rate," preferredMaxDisplayRefreshRate=")]{
            let value=*field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if value!=0.0{diagnostic_ascii(&mut text,label);let value=*field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                diagnostic_ascii(&mut text,&native_float_client::to_string(value));}
        }
        if self.display_flags.load(Relaxed)!=0{diagnostic_ascii(&mut text," displayFlags=0x");diagnostic_ascii(&mut text,&format!("{:x}",self.display_flags.load(Relaxed)));}
        if self.has_system_ui_listeners.load(Relaxed){diagnostic_ascii(&mut text," sysuil=");diagnostic_ascii(&mut text,&self.has_system_ui_listeners.load(Relaxed).to_string());}
        if self.input_features.load(Relaxed)!=0{
            diagnostic_ascii(&mut text," if=");let mut value=self.input_features.load(Relaxed);let mut names=Vec::new();
            for (flag,name) in [(1,"INPUT_FEATURE_NO_INPUT_CHANNEL"),(2,"INPUT_FEATURE_DISABLE_USER_ACTIVITY"),(4,"INPUT_FEATURE_SPY")]{
                if value&flag!=0{value&=!flag;names.push(name.to_owned());}
            }
            if value!=0{names.push(format!("{value:x}"));}diagnostic_ascii(&mut text,&names.join(" | "));
        }
        if self.user_activity_timeout.load(Relaxed)>=0{diagnostic_ascii(&mut text," userActivityTimeout=");diagnostic_ascii(&mut text,&self.user_activity_timeout.load(Relaxed).to_string());}
        let insets=*self.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if insets.left!=0 || insets.top!=0 || insets.right!=0 || insets.bottom!=0
            || self.has_manual_surface_insets.load(Relaxed) || !self.preserve_previous_surface_insets.load(Relaxed){
            diagnostic_ascii(&mut text," surfaceInsets=");let insets=*self.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            diagnostic_ascii(&mut text,&insets.to_string_native());
            if self.has_manual_surface_insets.load(Relaxed){diagnostic_ascii(&mut text," (manual)");}
            if !self.preserve_previous_surface_insets.load(Relaxed){diagnostic_ascii(&mut text," (!preservePreviousSurfaceInsets)");}
        }
        if self.receive_insets_ignoring_z_order.load(Relaxed){diagnostic_ascii(&mut text," receive insets ignoring z-order");}
        if self.color_mode.load(Relaxed)!=0{diagnostic_ascii(&mut text," colorMode=");diagnostic_ascii(&mut text,&native_activity_info_config::color_mode_to_string(self.color_mode.load(Relaxed)));}
        if self.prefer_minimal_post_processing.load(Relaxed){diagnostic_ascii(&mut text," preferMinimalPostProcessing=");diagnostic_ascii(&mut text,&self.prefer_minimal_post_processing.load(Relaxed).to_string());}
        if self.blur_behind_radius.load(Relaxed)!=0{diagnostic_ascii(&mut text," blurBehindRadius=");diagnostic_ascii(&mut text,&self.blur_behind_radius.load(Relaxed).to_string());}
        diagnostic_separator(&mut text,prefix,"  fl=");diagnostic_ascii(&mut text,&flags_to_string(FlagField::WindowFlags,self.flags.load(Relaxed)));
        for (field,name,kind,default) in [(&self.private_flags,"  pfl=",FlagField::WindowPrivateFlags,0),(&self.system_ui_visibility,"  sysui=",FlagField::ViewSystemUiVisibility,0),
            (&self.subtree_system_ui_visibility,"  vsysui=",FlagField::ViewSystemUiVisibility,0),(&self.insets_flags.appearance,"  apr=",FlagField::InsetsAppearance,0),
            (&self.insets_flags.behavior,"  bhv=",FlagField::InsetsBehavior,0),(&self.fit_insets_types,"  fitTypes=",FlagField::FitInsetsTypes,0),(&self.fit_insets_sides,"  fitSides=",FlagField::FitInsetsSides,15)]{
            if field.load(Relaxed)!=default{diagnostic_separator(&mut text,prefix,name);diagnostic_ascii(&mut text,&flags_to_string(kind,field.load(Relaxed)));}
        }
        if self.fit_insets_ignoring_visibility.load(Relaxed){diagnostic_separator(&mut text,prefix,"  fitIgnoreVis");}
        let provided=self.provided_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(provided)=provided{
            diagnostic_separator(&mut text,prefix,"  providedInsets:");
            let count=provided.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..count{
                diagnostic_separator(&mut text,prefix,"    ");
                let value=provided.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                match value{Some(value)=>text.extend(value.diagnostic_text()),None=>diagnostic_ascii(&mut text,"null")}
            }
        }
        if self.insets_rounded_corner_frame.load(Relaxed){diagnostic_ascii(&mut text," insetsRoundedCornerFrame=");diagnostic_ascii(&mut text,&self.insets_rounded_corner_frame.load(Relaxed).to_string());}
        let rotations=self.params_for_rotation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(rotations)=rotations.filter(|values|!values.is_empty()){
            diagnostic_separator(&mut text,prefix,"  paramsForRotation:");
            let mut child_prefix=prefix.to_vec();child_prefix.extend("    ".encode_utf16());
            for (index,value) in rotations.iter().enumerate(){
                diagnostic_separator(&mut text,prefix,"    ");
                diagnostic_ascii(&mut text,&match index{0=>"ROTATION_0".to_owned(),1=>"ROTATION_90".to_owned(),2=>"ROTATION_180".to_owned(),3=>"ROTATION_270".to_owned(),v=>v.to_string()});
                diagnostic_ascii(&mut text,"=");let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                text.extend(value.attributes().diagnostic_text(&child_prefix)?);
            }
        }
        text.push(u16::from(b'}'));Ok(text)
    }
}

static ATTRIBUTES_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
