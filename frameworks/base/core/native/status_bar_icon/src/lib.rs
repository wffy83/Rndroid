// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original com.android.internal.statusbar.StatusBarIcon data and construction.
//! The selected resource-icon/plain-description Parcel path uses the original
//! declaring Icon/UserHandle/TextUtils owners and the same shared Parcel cursor.

#[cfg(not(native_framework_libcore))]
extern crate self as native_status_bar_icon;
#[cfg(not(native_framework_libcore))]
extern crate native_appearance_region;
#[cfg(not(native_framework_libcore))]
extern crate native_letterbox_details;
#[cfg(not(native_framework_libcore))]
extern crate native_rect_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_some_args;
#[cfg(not(native_framework_libcore))]
extern crate native_user_handle_object;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_icon_owner::Icon;
use crate::native_spannable::TextRef;
use crate::native_user_handle_object::UserHandle;
use std::sync::{Arc, Mutex, MutexGuard};

mod sdk;
mod parcel;
pub use parcel::CREATOR;
mod map_value;
pub use map_value::StatusBarIconReference;
pub mod register_result;
pub mod arrays;
mod array_sdk;
mod register_sdk;
mod attributes_sdk;

/// The original public mutable fields. String is an immutable UTF-16 value,
/// while Icon, UserHandle and CharSequence retain their original allocations.
#[derive(Clone)]
pub struct Fields {
    /// Same original nullable UserHandle object.
    pub user: Option<Arc<UserHandle>>,
    /// Original nullable pkg String value.
    pub package: Option<Arc<[u16]>>,
    /// Same original nullable drawable Icon object.
    pub icon: Option<Arc<Icon>>,
    /// Original iconLevel integer.
    pub icon_level: i32,
    /// Original mutable visible field.
    pub visible: bool,
    /// Original number field.
    pub number: i32,
    /// Original nullable CharSequence, retaining its actual text allocation.
    pub content_description: Option<TextRef>,
}

/// Holding table:
/// * fields.user / strong / same original UserHandle / field replacement or drop.
/// * fields.package / immutable value / original pkg / field replacement or drop.
/// * fields.icon / strong / original or repaired resource Icon / replacement or drop.
/// * fields.content_description / resident text / original CharSequence including
///   spans and mutation identity / replacement or drop.
/// * a field read snapshot / temporary strong borrows / API/constructor arguments /
///   end of that synchronous call, with all final releases outside field guards.
pub struct StatusBarIcon { fields: Mutex<Fields> }

impl StatusBarIcon {
    /// Constructor-issued reference to this same descriptor for Android SDK consumers.
    pub fn as_reference(self: &Arc<Self>) -> Reference { sdk::reference(self.clone()) }
    /// Reads the actual class-owned reference without re-creating its public fields.
    pub fn from_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> { sdk::original(value) }
    /// Original Icon overload with empty resource-package repair and original null failure.
    pub fn new(user: Option<Arc<UserHandle>>, package: Option<Arc<[u16]>>,
        icon: Option<Arc<Icon>>, icon_level: i32, number: i32,
        content_description: Option<TextRef>) -> Result<Arc<Self>, CallbackFailure> {
        let mut icon = icon.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if icon.kind() == 2 && icon.resource_package()?.map_or(true, <[u16]>::is_empty) {
            // The real Framework Icon is replaced only in the original repair
            // branch. A nonempty package retains the supplied Icon identity.
            let repaired = Icon::create_with_resource(package.as_deref(), icon.resource_id()?)?;
            icon = repaired;
        }
        Ok(Arc::new(Self { fields: Mutex::new(Fields { user, package,
            icon: Some(icon), icon_level, visible: true, number, content_description }) }))
    }

    /// Original resource-ID overload, creating the real resource Icon before delegation.
    pub fn from_resource(package: Option<Arc<[u16]>>, user: Option<Arc<UserHandle>>,
        icon_id: i32, icon_level: i32, number: i32, content_description: Option<TextRef>)
        -> Result<Arc<Self>, CallbackFailure> {
        let icon = Icon::create_with_resource(package.as_deref(), icon_id)?;
        Self::new(user, package, Some(icon), icon_level, number, content_description)
    }

    /// Original clone invokes the real constructor again, including package
    /// repair/null failures, then copies visible. It is a distinct StatusBarIcon
    /// allocation with shared user/icon/description objects.
    pub fn copy(&self) -> Result<Arc<Self>, CallbackFailure> {
        let fields = self.fields();
        let copy = Self::new(fields.user, fields.package, fields.icon,
            fields.icon_level, fields.number, fields.content_description)?;
        copy.set_visible(self.visible());
        Ok(copy)
    }

    /// Immediate field loan retaining each actual object outside the storage guard.
    pub fn fields(&self) -> Fields { lock(&self.fields).clone() }
    /// Original visible field read without copying unrelated referenced fields.
    pub fn visible(&self) -> bool { lock(&self.fields).visible }
    /// Original visible field assignment on this same descriptor.
    pub fn set_visible(&self, visible: bool) { lock(&self.fields).visible = visible; }

    /// Original descriptor toString, preserving the order of field/getter reads.
    pub fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        // Original concatenation reads icon first; its toString can fail before
        // any subsequent level/visibility/user/number field is evaluated.
        let icon = lock(&self.fields).icon.clone();
        let mut text = "StatusBarIcon(icon=".encode_utf16().collect::<Vec<_>>();
        match icon { Some(icon) => text.extend(icon.description()?),
            None => text.extend("null".encode_utf16()) }
        let level = lock(&self.fields).icon_level;
        if level != 0 { text.extend(format!(" level={level}").encode_utf16()); }
        if self.visible() { text.extend(" visible".encode_utf16()); }
        text.extend(" user=".encode_utf16());
        let user = lock(&self.fields).user.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        text.extend(user.identifier().to_string().encode_utf16());
        let number = lock(&self.fields).number;
        if number != 0 { text.extend(format!(" num={number}").encode_utf16()); }
        text.extend(" )".encode_utf16());
        Ok(text)
    }

    /// Original no-FD contents of this descriptor's Parcelable implementation.
    pub fn describe_contents(&self) -> i32 { 0 }

    /// Applies field writes only. This is not the constructor and must not
    /// re-run resource-package repair when a caller modifies public fields.
    pub fn replace_fields(&self, fields: Fields) {
        let retired = std::mem::replace(&mut *lock(&self.fields), fields);
        drop(retired);
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
