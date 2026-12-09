// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LayoutParams' original ordered Parcelable. Selected Home title producers use
//! plain CharSequence; a styled title remains an explicit missing original owner,
//! never silently flattened into the plain representation.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, atomic::Ordering::Relaxed};
use super::{WindowAttributes, WindowAttributesReference, insets_frame_provider};

pub(super) fn original<T>(result: binder::Result<T>) -> Result<T, CallbackFailure> {
    result.map_err(native_binder_failure_sdk::status_to_callback_failure)
}
fn write_text(parcel: &mut BorrowedParcel<'_>, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
    original(proxy::write_int(parcel, 1))?;
    original(proxy::write_string8_utf16(parcel, text))
}
fn read_text(parcel: &BorrowedParcel<'_>) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let kind = proxy::read_int(parcel);
    let text = proxy::read_string8_utf16(parcel);
    if text.is_none() || kind == 1 { return Ok(text); }
    Err(CallbackFailure::new(StyledTitleOwnerMissing))
}
#[derive(Debug)]
struct StyledTitleOwnerMissing;
impl std::fmt::Display for StyledTitleOwnerMissing {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("unpaired original TextUtils/SpannableString title owner")
    }
}
impl std::error::Error for StyledTitleOwnerMissing {}

impl WindowAttributes {
    /// Original LayoutParams.writeToParcel; fields are read at their original write
    /// point, not copied into a different snapshot or written under an object guard.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        macro_rules! integer { ($field:ident) => { original(proxy::write_int(parcel, self.$field.load(Relaxed)))? }; }
        macro_rules! boolean { ($field:ident) => { original(proxy::write_int(parcel, i32::from(self.$field.load(Relaxed))))? }; }
        macro_rules! float { ($field:ident) => {{ let value = *self.$field.lock().unwrap(); original(proxy::write_float(parcel, value))?; }}; }
        macro_rules! long { ($field:ident) => { original(proxy::write_long(parcel, self.$field.load(Relaxed)))? }; }
        integer!(width); integer!(height); integer!(x); integer!(y); integer!(window_type);
        integer!(flags); integer!(private_flags); integer!(soft_input_mode);
        integer!(layout_in_display_cutout_mode); integer!(gravity);
        float!(horizontal_margin); float!(vertical_margin); integer!(format);
        integer!(window_animations); float!(alpha); float!(dim_amount);
        float!(screen_brightness); float!(button_brightness); integer!(rotation_animation);
        let token = self.token.lock().unwrap().clone();
        original(proxy::write_strong_binder(parcel, token.as_ref()))?;
        let token = self.window_context_token.lock().unwrap().clone();
        original(proxy::write_strong_binder(parcel, token.as_ref()))?;
        let package = self.package_name.lock().unwrap().clone();
        original(proxy::write_string16(parcel, package.as_deref()))?;
        let title = self.title.lock().unwrap().clone();
        write_text(parcel, title.as_deref())?;
        integer!(screen_orientation); float!(preferred_refresh_rate); integer!(preferred_display_mode_id);
        float!(preferred_min_display_refresh_rate); float!(preferred_max_display_refresh_rate);
        integer!(system_ui_visibility); integer!(subtree_system_ui_visibility);
        boolean!(has_system_ui_listeners); integer!(input_features); long!(user_activity_timeout);
        let insets = *self.surface_insets.lock().unwrap();
        for value in [insets.left, insets.top, insets.right, insets.bottom] {
            original(proxy::write_int(parcel, value))?;
        }
        boolean!(has_manual_surface_insets); boolean!(receive_insets_ignoring_z_order);
        boolean!(preserve_previous_surface_insets); long!(accessibility_id_of_anchor);
        let title = self.accessibility_title.lock().unwrap().clone();
        write_text(parcel, title.as_deref())?;
        integer!(color_mode); long!(hide_timeout_milliseconds);
        original(proxy::write_int(parcel, self.insets_flags.appearance.load(Relaxed)))?;
        original(proxy::write_int(parcel, self.insets_flags.behavior.load(Relaxed)))?;
        integer!(fit_insets_types); integer!(fit_insets_sides); boolean!(fit_insets_ignoring_visibility);
        boolean!(prefer_minimal_post_processing); integer!(blur_behind_radius);
        boolean!(insets_rounded_corner_frame); boolean!(wallpaper_touch_events_enabled);
        let providers = self.provided_insets.lock().unwrap().clone();
        insets_frame_provider::write_array(parcel, providers.as_ref(), 0)?;
        self.check_non_recursive_params()?;
        let rotations = self.params_for_rotation.lock().unwrap().clone();
        original(proxy::write_int(parcel, rotations.as_ref().map_or(-1, |values| values.len() as i32)))?;
        if let Some(rotations) = rotations {
            for value in rotations.iter() {
                original(proxy::write_int(parcel, i32::from(value.is_some())))?;
                if let Some(value) = value { value.attributes().write_to_parcel(parcel, 0)?; }
            }
        }
        integer!(display_flags);
        let _ = flags; // Original providedInsets/paramsForRotation use flags=0.
        Ok(())
    }

    /// Original Parcel constructor. Null CharSequence and typed-array elements are
    /// retained, and recursive arrays are not prematurely validated while reading.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>)
        -> Result<WindowAttributesReference, CallbackFailure> {
        let attributes = Self::default();
        macro_rules! integer { ($field:ident) => { attributes.$field.store(proxy::read_int(parcel), Relaxed) }; }
        macro_rules! boolean { ($field:ident) => { attributes.$field.store(proxy::read_int(parcel) != 0, Relaxed) }; }
        macro_rules! float { ($field:ident) => { *attributes.$field.lock().unwrap() = proxy::read_float(parcel) }; }
        macro_rules! long { ($field:ident) => { attributes.$field.store(proxy::read_long(parcel), Relaxed) }; }
        integer!(width); integer!(height); integer!(x); integer!(y); integer!(window_type);
        integer!(flags); integer!(private_flags); integer!(soft_input_mode);
        integer!(layout_in_display_cutout_mode); integer!(gravity);
        float!(horizontal_margin); float!(vertical_margin); integer!(format);
        integer!(window_animations); float!(alpha); float!(dim_amount);
        float!(screen_brightness); float!(button_brightness); integer!(rotation_animation);
        *attributes.token.lock().unwrap() = proxy::read_strong_binder(parcel);
        *attributes.window_context_token.lock().unwrap() = proxy::read_strong_binder(parcel);
        *attributes.package_name.lock().unwrap() = proxy::read_string16(parcel).map(std::sync::Arc::from);
        *attributes.title.lock().unwrap() = read_text(parcel)?.map(std::sync::Arc::from);
        integer!(screen_orientation); float!(preferred_refresh_rate); integer!(preferred_display_mode_id);
        float!(preferred_min_display_refresh_rate); float!(preferred_max_display_refresh_rate);
        integer!(system_ui_visibility); integer!(subtree_system_ui_visibility);
        boolean!(has_system_ui_listeners); integer!(input_features); long!(user_activity_timeout);
        *attributes.surface_insets.lock().unwrap() = crate::native_rect::Rect {
            left: proxy::read_int(parcel), top: proxy::read_int(parcel),
            right: proxy::read_int(parcel), bottom: proxy::read_int(parcel),
        };
        boolean!(has_manual_surface_insets); boolean!(receive_insets_ignoring_z_order);
        boolean!(preserve_previous_surface_insets); long!(accessibility_id_of_anchor);
        *attributes.accessibility_title.lock().unwrap() = read_text(parcel)?;
        integer!(color_mode); long!(hide_timeout_milliseconds);
        attributes.insets_flags.appearance.store(proxy::read_int(parcel), Relaxed);
        attributes.insets_flags.behavior.store(proxy::read_int(parcel), Relaxed);
        integer!(fit_insets_types); integer!(fit_insets_sides); boolean!(fit_insets_ignoring_visibility);
        boolean!(prefer_minimal_post_processing); integer!(blur_behind_radius);
        boolean!(insets_rounded_corner_frame); boolean!(wallpaper_touch_events_enabled);
        *attributes.provided_insets.lock().unwrap() = insets_frame_provider::read_array(parcel)?;
        let count = proxy::read_int(parcel);
        if count >= 0 {
            let mut rotations = Vec::new();
            rotations.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for _ in 0..count {
                rotations.push(if proxy::read_int(parcel) == 0 { None } else { Some(Self::read_from_parcel(parcel)?) });
            }
            *attributes.params_for_rotation.lock().unwrap() = Some(Arc::new(rotations));
        }
        integer!(display_flags);
        Ok(WindowAttributesReference::from_attributes(Arc::new(attributes)))
    }
}
