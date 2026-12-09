// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/statusbar/StatusBarIcon.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless StatusBarIcon SDK; mutable fields and referenced API objects stay in Framework.
#![deny(missing_docs)]
#[path = "abi.rs"] mod abi;
use abi::FieldsView;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_icon_sdk::Icon;
use native_spannable_client::CharSequence;
use native_user_handle_sdk::UserHandle;
use std::ffi::c_void;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
#[path = "array_client.rs"] pub mod arrays;
#[path = "register_client.rs"] pub mod registration;
#[path = "attributes_client.rs"] pub mod attributes;

/// Original Framework StatusBarIcon. Clone retains the same object; copy calls
/// the original StatusBarIcon.clone constructor to allocate a distinct descriptor.
#[derive(Clone)]
pub struct StatusBarIcon(SharedReference);

// SAFETY: Frame and SDK use the canonical reference of the same StatusBarIcon
// class. Transport retains that owner only; no descriptor fields are copied.
unsafe impl native_array_map_sdk::MapData for StatusBarIcon {
    fn with_input<R>(&self, receive: impl FnOnce(&native_array_map_sdk::data::Input<'_>)
        -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let input = unsafe { native_array_map_sdk::data::Input::resident(self.0.as_reference(), [].as_ptr(), 0, 0) };
        receive(&input)
    }
    unsafe fn from_borrowed(value: &native_array_map_sdk::data::Borrowed<'_>) -> Result<Self, CallbackFailure> {
        let value = value.reference().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "NativeBoundary: icon map member omitted its owner")))?;
        Ok(Self(SharedReference::from_owned(value.clone())))
    }
}

/// One immediate field-read result, retaining the actual referenced objects.
pub struct Fields {
    /// Original nullable UserHandle object.
    pub user: Option<UserHandle>,
    /// Original nullable pkg String contents.
    pub package: Option<Vec<u16>>,
    /// Original nullable Icon object.
    pub icon: Option<Icon>,
    /// Original iconLevel field.
    pub icon_level: i32,
    /// Original visible field at this read.
    pub visible: bool,
    /// Original number field.
    pub number: i32,
    /// Original nullable mutable/spanned CharSequence, without flattening.
    pub content_description: Option<CharSequence>,
}
impl StatusBarIcon {
    /// Original CREATOR body on the same Binder Parcel, after any caller-owned presence flag.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_from_parcel(source: *mut c_void,
            output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_status_bar_icon_sdk_from_parcel(source.as_native().cast_mut().cast(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original writeToParcel body with the caller's flags and committed-write prefix.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_write_to_parcel(value: *const Reference,
            destination: *mut c_void, flags: i32) -> *mut c_void; }
        result(unsafe { native_status_bar_icon_sdk_write_to_parcel(self.0.as_reference(), destination.as_native_mut().cast(), flags) })
    }
    /// Original constructor with an Icon, retaining each actual object.
    pub fn new(user: Option<&UserHandle>, package: Option<&[u16]>, icon: Option<&Icon>,
        icon_level: i32, number: i32, description: Option<&CharSequence>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_new(user: *const Reference,
            package: *const u16, length: usize, present: bool, icon: *const Reference,
            level: i32, number: i32, description: *const Reference, output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_status_bar_icon_sdk_new(
            user.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            package.map_or(std::ptr::null(), <[u16]>::as_ptr), package.map_or(0, <[u16]>::len), package.is_some(),
            icon.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), icon_level, number,
            description.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }

    /// Reads live fields, retaining the same original Icon/UserHandle/Text objects.
    pub fn fields(&self) -> Result<Fields, CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_fields(value: *const Reference, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const FieldsView) -> *mut c_void) -> *mut c_void; }
        // API: F:com.android.internal.statusbar.StatusBarIcon#user, F:com.android.internal.statusbar.StatusBarIcon#pkg, F:com.android.internal.statusbar.StatusBarIcon#icon, F:com.android.internal.statusbar.StatusBarIcon#iconLevel, F:com.android.internal.statusbar.StatusBarIcon#visible, F:com.android.internal.statusbar.StatusBarIcon#number, F:com.android.internal.statusbar.StatusBarIcon#contentDescription
        unsafe extern "C" fn receive(context: *mut c_void, view: *const FieldsView) -> *mut c_void {
            let view = &*view;
            let package = if view.package_present {
                let mut text = Vec::new();
                if text.try_reserve_exact(view.package_length).is_err() {
                    return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
                }
                if view.package_length != 0 {
                    text.extend_from_slice(std::slice::from_raw_parts(view.package, view.package_length));
                }
                Some(text)
            } else { None };
            *context.cast::<Option<Fields>>() = Some(Fields {
                user: view.user.as_ref().map(|value| UserHandle::from_borrowed_reference(value)), package,
                icon: view.icon.as_ref().map(|value| Icon::from_owned_reference(value.clone())),
                icon_level: view.icon_level, visible: view.visible, number: view.number,
                content_description: view.content_description.as_ref().map(|value| CharSequence::from_reference(value.clone())),
            });
            std::ptr::null_mut()
        }
        let mut output = None;
        result(unsafe { native_status_bar_icon_sdk_fields(self.0.as_reference(),
            (&mut output as *mut Option<Fields>).cast(), receive) })?;
        Ok(output.expect("synchronous original StatusBarIcon field output"))
    }

    /// Original visible field read, without a permanent SDK-side cached state.
    pub fn visible(&self) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_visible(value: *const Reference, output: *mut bool) -> *mut c_void; }
        let mut output = false;
        result(unsafe { native_status_bar_icon_sdk_visible(self.0.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original visible field write on this same Framework descriptor.
    pub fn set_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_set_visible(value: *const Reference, visible: bool) -> *mut c_void; }
        result(unsafe { native_status_bar_icon_sdk_set_visible(self.0.as_reference(), visible) })
    }
    /// Original shallow descriptor clone, including constructor validation.
    pub fn copy(&self) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_copy(value: *const Reference, output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_status_bar_icon_sdk_copy(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original descriptor diagnostic text.
    pub fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        extern "C" { fn native_status_bar_icon_sdk_description(value: *const Reference, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void; }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> *mut c_void {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(text, length)); }
            std::ptr::null_mut()
        }
        let mut text = Vec::new();
        result(unsafe { native_status_bar_icon_sdk_description(self.0.as_reference(),
            (&mut text as *mut Vec<u16>).cast(), receive) })?;
        Ok(text)
    }
    /// Borrows the same Framework API object for another Android API.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Adopts a Framework-issued StatusBarIcon result.
    /// # Safety
    /// reference is an owned result of the actual StatusBarIcon owner.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self { Self(SharedReference::from_owned(reference)) }
}
fn result(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
