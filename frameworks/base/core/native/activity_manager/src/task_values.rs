// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework TaskDescription values shared by Activity, ACC and WMS Task.
//! Bitmap and resource Icons remain owned by Framework's Icon implementation.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_manager_task_values;
#[cfg(not(native_framework_libcore))]
extern crate native_picture_in_picture_params;
#[cfg(not(native_framework_libcore))]
extern crate native_window_container_token_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;


/// Original Framework TaskInfo snapshots; mutable Task/ActivityRecord authority stays in WMS.
#[cfg(target_os = "android")]
pub mod task_info;
#[cfg(target_os = "android")]
mod task_description_xml;
#[cfg(target_os = "android")]
mod task_description_sdk;

use native_handler_runtime::CallbackFailure;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy::{read_int, read_string16, write_int, write_string16};
use std::any::Any;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone)]
struct DescriptionFields {
    // Java String contents stay UTF-16, including null, empty and isolated surrogates.
    label: Option<Vec<u16>>,
    icon: Option<Arc<dyn Any + Send + Sync>>,
    icon_filename: Option<Vec<u16>>,
    color_primary: i32,
    color_background: i32,
    color_background_floating: i32,
    status_bar_color: i32,
    navigation_bar_color: i32,
    ensure_status_bar_contrast_when_transparent: bool,
    ensure_navigation_bar_contrast_when_transparent: bool,
    resize_mode: i32,
    min_width: i32,
    min_height: i32,
}

/// The original mutable TaskDescription allocation. Cloning its Arc does not create another
/// description. Short field borrows protect memory only; no borrow spans Icon, Binder, APP,
/// Task listener or persister execution, and no new Android object monitor is introduced.
pub struct TaskDescription {
    fields: Mutex<DescriptionFields>,
}

impl TaskDescription {
    /// Original equals: nullable UTF16 labels, same Icon identity, and every color,
    /// contrast/resize/minimum field. Icon.equals is deliberately not invoked.
    pub fn equals(&self, other: &Self) -> bool {
        // Each original field pair is read at its own short-circuit point. Do not
        // freeze either mutable object or hold both storage guards (self==other is legal).
        macro_rules! same_ref { ($field:ident) => {{
            let left = self.fields().$field.clone(); let right = other.fields().$field.clone(); left == right
        }} }
        macro_rules! same_copy { ($field:ident) => {{
            let left = self.fields().$field; let right = other.fields().$field; left == right
        }} }
        same_ref!(label) && same_ref!(icon_filename) && {
            let left = self.fields().icon.clone(); let right = other.fields().icon.clone();
            match (&left, &right) {
                (None, None) => true,
                (Some(left), Some(right)) => std::ptr::eq(Arc::as_ptr(left) as *const (), Arc::as_ptr(right) as *const ()),
                _ => false,
            }
        } && same_copy!(color_primary) && same_copy!(color_background) && same_copy!(status_bar_color)
            && same_copy!(navigation_bar_color) && same_copy!(ensure_status_bar_contrast_when_transparent)
            && same_copy!(ensure_navigation_bar_contrast_when_transparent) && same_copy!(resize_mode)
            && same_copy!(min_width) && same_copy!(min_height) && same_copy!(color_background_floating)
    }
    fn fields(&self) -> MutexGuard<'_, DescriptionFields> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Original empty constructor, including resizeable mode and unspecified minima.
    pub fn new_default() -> Arc<Self> { Self::new_for_task(2, -1, -1) }

    /// Original legacy TaskDescription(label, bitmap, primaryColor) constructor.
    #[cfg(target_os = "android")]
    pub fn new_with_bitmap(label: Option<Vec<u16>>, bitmap: Option<Arc<crate::native_bitmap::Bitmap>>,
        primary_color: i32) -> Result<Arc<Self>, CallbackFailure> {
        let description = Self::new_default();
        description.set_label(label);
        if let Some(bitmap) = bitmap {
            description.set_raw_icon(Some(crate::native_icon_owner::Icon::create_with_bitmap(Some(bitmap))?));
        }
        description.set_primary_color(primary_color)?;
        Ok(description)
    }

    /// Activity's original task-description resize on assignment of a different object.
    #[cfg(target_os = "android")]
    pub fn set_scaled_bitmap_icon(&self, bitmap: &Arc<crate::native_bitmap::Bitmap>, size: i32)
        -> Result<(), CallbackFailure> {
        let scaled = bitmap.scaled_with_filter(size, size, true)?;
        self.set_raw_icon(Some(crate::native_icon_owner::Icon::create_with_bitmap(Some(scaled))?));
        Ok(())
    }

    /// The existing Task-owned empty description with its real resize/minimum dimensions.
    pub fn new_for_task(resize_mode: i32, min_width: i32, min_height: i32) -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(DescriptionFields {
            label: None, icon: None, icon_filename: None,
            color_primary: 0, color_background: 0, color_background_floating: 0,
            status_bar_color: 0, navigation_bar_color: 0,
            ensure_status_bar_contrast_when_transparent: false,
            ensure_navigation_bar_contrast_when_transparent: false,
            resize_mode, min_width, min_height,
        }) })
    }

    /// Original copyFrom, retaining the same Icon reference and all hidden values.
    pub fn copy_from(&self, other: &Self) {
        if std::ptr::eq(self, other) { return; }
        let replacement = other.fields().clone();
        let previous = std::mem::replace(&mut *self.fields(), replacement);
        drop(previous);
    }

    /// Original copyFromPreserveHiddenFields. Public fields are always overwritten;
    /// hidden zero/resizeable/-1 values do not overwrite this description's old fields.
    pub fn copy_from_preserve_hidden_fields(&self, other: &Self) {
        if std::ptr::eq(self, other) { return; }
        let source = other.fields().clone();
        let old = {
            let mut fields = self.fields();
            let old = (std::mem::replace(&mut fields.label, source.label),
                std::mem::replace(&mut fields.icon, source.icon),
                std::mem::replace(&mut fields.icon_filename, source.icon_filename));
            fields.color_primary = source.color_primary;
            if source.color_background != 0 { fields.color_background = source.color_background; }
            if source.status_bar_color != 0 { fields.status_bar_color = source.status_bar_color; }
            if source.navigation_bar_color != 0 { fields.navigation_bar_color = source.navigation_bar_color; }
            fields.ensure_status_bar_contrast_when_transparent =
                source.ensure_status_bar_contrast_when_transparent;
            fields.ensure_navigation_bar_contrast_when_transparent =
                source.ensure_navigation_bar_contrast_when_transparent;
            if source.resize_mode != 2 { fields.resize_mode = source.resize_mode; }
            if source.min_width != -1 { fields.min_width = source.min_width; }
            if source.min_height != -1 { fields.min_height = source.min_height; }
            if source.color_background_floating != 0 {
                fields.color_background_floating = source.color_background_floating;
            }
            old
        };
        drop(old);
    }

    /// Original nullable label contents, without interpreting them as UTF-8.
    pub fn label(&self) -> Option<Vec<u16>> { self.fields().label.clone() }
    /// Stores the original nullable label contents.
    pub fn set_label(&self, label: Option<Vec<u16>>) {
        let previous = std::mem::replace(&mut self.fields().label, label);
        drop(previous);
    }
    /// Original raw Icon reference, never a lazy Bitmap load. Its non-null concrete owner
    /// still has to be paired by the selected Icon producer, not inferred from Any.
    pub fn raw_icon(&self) -> Option<Arc<dyn Any + Send + Sync>> { self.fields().icon.clone() }
    /// Original getInMemoryIcon. Adaptive bitmap and resource Icon payloads do not qualify.
    #[cfg(target_os = "android")]
    pub fn in_memory_icon(&self) -> Result<Option<Arc<crate::native_bitmap::Bitmap>>, CallbackFailure> {
        match self.icon()?.filter(|icon| icon.kind() == 1) {
            Some(icon) => icon.bitmap(),
            None => Ok(None),
        }
    }

    #[cfg(target_os = "android")]
    fn icon(&self) -> Result<Option<Arc<crate::native_icon_owner::Icon>>, CallbackFailure> {
        self.raw_icon().map(|icon| icon.downcast::<crate::native_icon_owner::Icon>()
            .map_err(|_| CallbackFailure::new(UnpairedIcon))).transpose()
    }
    /// Stores exactly the supplied Icon reference; it does not allocate a Bitmap or Icon.
    pub fn set_raw_icon(&self, icon: Option<Arc<dyn Any + Send + Sync>>) {
        let previous = std::mem::replace(&mut self.fields().icon, icon);
        drop(previous);
    }
    /// Original nullable persisted filename contents.
    pub fn icon_filename(&self) -> Option<Vec<u16>> { self.fields().icon_filename.clone() }
    /// Original setIconFilename clears the in-memory Icon only for a non-null filename.
    pub fn set_icon_filename(&self, filename: Option<Vec<u16>>) {
        let previous = {
            let mut fields = self.fields();
            let old_icon = if filename.is_some() { fields.icon.take() } else { None };
            (std::mem::replace(&mut fields.icon_filename, filename), old_icon)
        };
        drop(previous);
    }
    /// Original primary color.
    pub fn primary_color(&self) -> i32 { self.fields().color_primary }
    /// Original background color.
    pub fn background_color(&self) -> i32 { self.fields().color_background }
    /// Original floating background color.
    pub fn background_color_floating(&self) -> i32 { self.fields().color_background_floating }
    /// Original status-bar color.
    pub fn status_bar_color(&self) -> i32 { self.fields().status_bar_color }
    /// Original navigation-bar color.
    pub fn navigation_bar_color(&self) -> i32 { self.fields().navigation_bar_color }

    /// Original opacity check precedes assignment and throws the true RuntimeException.
    /// This constructor is a required shared Throwable SDK pairing, not an IAE fallback.
    pub fn set_primary_color(&self, color: i32) -> Result<(), CallbackFailure> {
        opaque(color, "A TaskDescription's primary color should be opaque")?;
        self.fields().color_primary = color;
        Ok(())
    }
    /// Original background opacity check, preserving the old value on failure.
    pub fn set_background_color(&self, color: i32) -> Result<(), CallbackFailure> {
        opaque(color, "A TaskDescription's background color should be opaque")?;
        self.fields().color_background = color;
        Ok(())
    }
    /// Original floating-background opacity check, with its distinct message.
    pub fn set_background_color_floating(&self, color: i32) -> Result<(), CallbackFailure> {
        opaque(color, "A TaskDescription's background color floating should be opaque")?;
        self.fields().color_background_floating = color;
        Ok(())
    }
    /// Status-bar color has no opacity check.
    pub fn set_status_bar_color(&self, color: i32) { self.fields().status_bar_color = color; }
    /// Navigation-bar color has no opacity check.
    pub fn set_navigation_bar_color(&self, color: i32) { self.fields().navigation_bar_color = color; }
    /// Original status-bar contrast flag.
    pub fn ensure_status_bar_contrast_when_transparent(&self) -> bool {
        self.fields().ensure_status_bar_contrast_when_transparent
    }
    /// Original navigation-bar contrast flag.
    pub fn ensure_navigation_bar_contrast_when_transparent(&self) -> bool {
        self.fields().ensure_navigation_bar_contrast_when_transparent
    }
    /// Original status-bar contrast assignment.
    pub fn set_ensure_status_bar_contrast_when_transparent(&self, value: bool) {
        self.fields().ensure_status_bar_contrast_when_transparent = value;
    }
    /// Original navigation-bar contrast assignment.
    pub fn set_ensure_navigation_bar_contrast_when_transparent(&self, value: bool) {
        self.fields().ensure_navigation_bar_contrast_when_transparent = value;
    }
    /// Original resize mode.
    pub fn resize_mode(&self) -> i32 { self.fields().resize_mode }
    /// Original Task resize-mode assignment.
    pub fn set_resize_mode(&self, value: i32) { self.fields().resize_mode = value; }
    /// Original minimum width, including -1.
    pub fn min_width(&self) -> i32 { self.fields().min_width }
    /// Original Task minimum-width assignment.
    pub fn set_min_width(&self, value: i32) { self.fields().min_width = value; }
    /// Original minimum height, including -1.
    pub fn min_height(&self) -> i32 { self.fields().min_height }
    /// Original Task minimum-height assignment.
    pub fn set_min_height(&self, value: i32) { self.fields().min_height = value; }

    /// Original TaskDescription.writeToParcel field order, including the same Framework Icon.
    /// Writers preserve the original partially written Parcel when a later operation fails.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let label = self.label();
        write_int(parcel, i32::from(label.is_some())).map_err(parcel_failure)?;
        if let Some(label) = label { write_string16(parcel, Some(&label)).map_err(parcel_failure)?; }
        #[cfg(target_os = "android")]
        {
            let icon = self.icon()?;
            write_int(parcel, i32::from(icon.is_some())).map_err(parcel_failure)?;
            if let Some(icon) = icon { icon.write_to_parcel(parcel, 0)?; }
        }
        #[cfg(not(target_os = "android"))]
        {
            if self.raw_icon().is_some() { return Err(CallbackFailure::new(UnpairedIcon)); }
            write_int(parcel, 0).map_err(parcel_failure)?;
        }
        write_int(parcel, self.primary_color()).map_err(parcel_failure)?;
        write_int(parcel, self.background_color()).map_err(parcel_failure)?;
        write_int(parcel, self.status_bar_color()).map_err(parcel_failure)?;
        write_int(parcel, self.navigation_bar_color()).map_err(parcel_failure)?;
        write_int(parcel, i32::from(self.ensure_status_bar_contrast_when_transparent()))
            .map_err(parcel_failure)?;
        write_int(parcel, i32::from(self.ensure_navigation_bar_contrast_when_transparent()))
            .map_err(parcel_failure)?;
        write_int(parcel, self.resize_mode()).map_err(parcel_failure)?;
        write_int(parcel, self.min_width()).map_err(parcel_failure)?;
        write_int(parcel, self.min_height()).map_err(parcel_failure)?;
        let filename = self.icon_filename();
        write_int(parcel, i32::from(filename.is_some())).map_err(parcel_failure)?;
        if let Some(filename) = filename {
            write_string16(parcel, Some(&filename)).map_err(parcel_failure)?;
        }
        write_int(parcel, self.background_color_floating()).map_err(parcel_failure)
    }

    /// Original Parcelable constructor reads values, without applying setter opacity checks.
    /// readInt/readString retain Framework's short-read/null behavior, not AIDL strict scalars.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let value = Self::new_default();
        value.read_into_from_parcel(parcel)?;
        Ok(value)
    }

    /// Original public readFromParcel mutates this same object in field order. A zero Icon
    /// presence does not clear an existing Icon: the original reader assigns it only for >0.
    pub fn read_into_from_parcel(&self, parcel: &BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        self.set_label(if read_int(parcel) > 0 { read_string16(parcel) } else { None });
        if read_int(parcel) > 0 {
            #[cfg(target_os = "android")]
            self.set_raw_icon(Some(crate::native_icon_owner::Icon::read_from_parcel(parcel)?));
            #[cfg(not(target_os = "android"))]
            return Err(CallbackFailure::new(UnpairedIcon));
        }
        let value = read_int(parcel);
        self.fields().color_primary = value;
        let value = read_int(parcel);
        self.fields().color_background = value;
        let value = read_int(parcel);
        self.fields().status_bar_color = value;
        let value = read_int(parcel);
        self.fields().navigation_bar_color = value;
        self.set_ensure_status_bar_contrast_when_transparent(read_int(parcel) != 0);
        self.set_ensure_navigation_bar_contrast_when_transparent(read_int(parcel) != 0);
        self.set_resize_mode(read_int(parcel));
        self.set_min_width(read_int(parcel));
        self.set_min_height(read_int(parcel));
        // readFromParcel assigns the filename directly; unlike setIconFilename, it does
        // not clear an Icon retained from the original >0 branch above.
        let filename = if read_int(parcel) > 0 { read_string16(parcel) } else { None };
        let previous = std::mem::replace(&mut self.fields().icon_filename, filename);
        drop(previous);
        let value = read_int(parcel);
        self.fields().color_background_floating = value;
        Ok(())
    }
}

/// Original ActivityManager.getLauncherLargeIconSizeInner on the caller's display Resources.
#[cfg(target_os = "android")]
pub fn launcher_large_icon_size(resources: &native_system_resources_client::Resources)
    -> Result<i32, CallbackFailure> {
    use native_system_resources_client::{styleables::APP_ICON_SIZE, ResourceReadError};
    let size = resources.dimension(APP_ICON_SIZE).map_err(ResourceReadError::into_callback_failure)?;
    if resources.configuration()?.smallest_screen_width_dp()? < 600 { return Ok(size); }
    let (numerator, denominator) = match resources.display_metrics()?.density_dpi() {
        120 => (160, 120),
        160 => (240, 160),
        213 | 240 => (320, 240),
        320 => (480, 320),
        480 => (640, 480),
        _ => return Ok((size as f32 * 1.5 + 0.5) as i32),
    };
    Ok(size.wrapping_mul(numerator) / denominator)
}

fn parcel_failure(status: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(status)
}

#[derive(Debug)]
struct UnpairedIcon;
impl std::fmt::Display for UnpairedIcon {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native TaskDescription's non-null Icon/Bitmap Parcel owner is unpaired")
    }
}
impl std::error::Error for UnpairedIcon {}

fn opaque(color: i32, message: &str) -> Result<(), CallbackFailure> {
    if color != 0 && (color as u32 >> 24) != 255 {
        return Err(native_throwable_sdk::runtime_exception_message(
            Some(&message.to_utf16_vec())));
    }
    Ok(())
}

/// Original nullable persisted-snapshot geometry, distinct from TaskDescription.
#[derive(Default, Clone)]
pub struct PersistedTaskSnapshotData {
    /// Same nullable Point object as TaskSnapshot's task size.
    #[cfg(target_os = "android")]
    pub task_size: Option<Arc<Mutex<crate::native_graphics_point_client::Point>>>,
    /// Same nullable Rect object as TaskSnapshot's content insets.
    #[cfg(target_os = "android")]
    pub content_insets: Option<Arc<Mutex<crate::native_rect::Rect>>>,
    /// Nullable buffer dimensions captured for the last snapshot.
    #[cfg(target_os = "android")]
    pub buffer_size: Option<Arc<Mutex<crate::native_graphics_point_client::Point>>>,
}
impl PersistedTaskSnapshotData {
    /// Original three-null constructor, without a synthetic snapshot or geometry.
    pub fn new_default() -> Arc<Self> {
        Arc::new(Self::default())
    }
}
