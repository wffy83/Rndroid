// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque SDK for the original Framework prediction value objects.
//! No AppTarget/Event state or builder implementation is linked into an APP.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

#[derive(Clone)]
/// Owned original AppTargetId, not a copied identifier object.
pub struct AppTargetId(Reference);
#[derive(Clone)]
/// Owned original AppTarget allocation returned by its real builder.
pub struct AppTarget(Reference);
#[derive(Clone)]
/// Owned original AppTargetEvent allocation and captures.
pub struct AppTargetEvent(SharedReference);
/// Mutable SDK lease of the original Framework AppTarget.Builder.
pub struct AppTargetBuilder(Reference);
/// Mutable SDK lease of the original Framework AppTargetEvent.Builder.
pub struct AppTargetEventBuilder(Reference);
impl AppTargetId {
    /// Creates the original identifier; a null String stays null.
    pub fn new(id: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut out = MaybeUninit::uninit();
        checked(unsafe { native_app_target_id_sdk_new(id.map_or(std::ptr::null(), <[u16]>::as_ptr),
            id.map_or(0, <[u16]>::len), id.is_some(), out.as_mut_ptr()) })?;
        Ok(Self(unsafe { out.assume_init() }))
    }
}
impl AppTargetBuilder {
    /// Constructs the original builder, preserving its null-check order.
    pub fn new(id: Option<&AppTargetId>, package: Option<&[u16]>, user: Option<i32>)
        -> Result<Self, CallbackFailure> {
        let mut out = MaybeUninit::uninit();
        checked(unsafe { native_app_target_builder_sdk_new(id.map_or(std::ptr::null(), |id| &id.0 as *const Reference),
            package.map_or(std::ptr::null(), <[u16]>::as_ptr), package.map_or(0, <[u16]>::len),
            package.is_some(), user.unwrap_or(0), user.is_some(), out.as_mut_ptr()) })?;
        Ok(Self(unsafe { out.assume_init() }))
    }
    /// Sets this same builder's class name through the original owner.
    pub fn set_class_name(&self, name: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        checked(unsafe { native_app_target_builder_sdk_set_class(&self.0,
            name.map_or(std::ptr::null(), <[u16]>::as_ptr), name.map_or(0, <[u16]>::len), name.is_some()) })?;
        Ok(self)
    }
    /// Builds a distinct target retaining the same original identifier.
    pub fn build(&self) -> Result<AppTarget, CallbackFailure> {
        let mut out = MaybeUninit::uninit();
        checked(unsafe { native_app_target_builder_sdk_build(&self.0, out.as_mut_ptr()) })?;
        Ok(AppTarget(unsafe { out.assume_init() }))
    }
}
impl AppTargetEventBuilder {
    /// Constructs the original event builder with this nullable target.
    pub fn new(target: Option<&AppTarget>, action: i32) -> Result<Self, CallbackFailure> {
        let mut out = MaybeUninit::uninit();
        checked(unsafe { native_app_target_event_builder_sdk_new(
            target.map_or(std::ptr::null(), |target| &target.0 as *const Reference), action, out.as_mut_ptr()) })?;
        Ok(Self(unsafe { out.assume_init() }))
    }
    /// Sets this same builder's nullable launch-location String.
    pub fn set_launch_location(&self, location: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        checked(unsafe { native_app_target_event_builder_sdk_set_location(&self.0,
            location.map_or(std::ptr::null(), <[u16]>::as_ptr), location.map_or(0, <[u16]>::len), location.is_some()) })?;
        Ok(self)
    }
    /// Builds a distinct event retaining the builder's same target.
    pub fn build(&self) -> Result<AppTargetEvent, CallbackFailure> {
        let mut out = MaybeUninit::uninit();
        checked(unsafe { native_app_target_event_builder_sdk_build(&self.0, out.as_mut_ptr()) })?;
        Ok(AppTargetEvent(unsafe { SharedReference::from_owned(out.assume_init()) }))
    }
}
impl AppTargetEvent {
    /// Same original event identity when held by the original Handler message.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_app_target_id_sdk_new(data: *const u16, length: usize, present: bool, output: *mut Reference) -> *mut c_void;
    fn native_app_target_builder_sdk_new(id: *const Reference, package: *const u16,
        length: usize, package_present: bool, user: i32, user_present: bool, output: *mut Reference) -> *mut c_void;
    fn native_app_target_builder_sdk_set_class(receiver: *const Reference,
        data: *const u16, length: usize, present: bool) -> *mut c_void;
    fn native_app_target_builder_sdk_build(receiver: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_app_target_event_builder_sdk_new(target: *const Reference, action: i32, output: *mut Reference) -> *mut c_void;
    fn native_app_target_event_builder_sdk_set_location(receiver: *const Reference,
        data: *const u16, length: usize, present: bool) -> *mut c_void;
    fn native_app_target_event_builder_sdk_build(receiver: *const Reference, output: *mut Reference) -> *mut c_void;
}
