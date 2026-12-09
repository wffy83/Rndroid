// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original ViewTreeObserver window-listener SDK views.
use super::{checked, ViewTreeObserver};
use crate::observer_listener_abi::WindowListener;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_view_tree_observer_sdk_add_window_focus(observer: *const Reference, listener: *const WindowListener) -> *mut c_void;
    fn native_view_tree_observer_sdk_remove_window_focus(observer: *const Reference, listener: *const Reference) -> *mut c_void;
    fn native_view_tree_observer_sdk_add_window_visibility(observer: *const Reference, listener: *const WindowListener) -> *mut c_void;
    fn native_view_tree_observer_sdk_remove_window_visibility(observer: *const Reference, listener: *const Reference) -> *mut c_void;
}
impl ViewTreeObserver {
    /// # Safety
    /// Actual nullable listener, capture Fields and independent code on MAIN.
    pub(in super::super) unsafe fn add_on_window_focus_change_listener(&self, listener: Option<&WindowListener>) -> Result<(), CallbackFailure> {
        checked(native_view_tree_observer_sdk_add_window_focus(&self.0, listener.map_or(std::ptr::null(), |value| value)))
    }
    /// # Safety
    /// Same original nullable callback allocation and serialized hierarchy.
    pub(in super::super) unsafe fn remove_on_window_focus_change_listener(&self, listener: Option<&Reference>) -> Result<(), CallbackFailure> {
        checked(native_view_tree_observer_sdk_remove_window_focus(&self.0, listener.map_or(std::ptr::null(), |value| value)))
    }
    /// # Safety
    /// Same original callback/Fields/code; raw APP Rc is not moved off MAIN.
    pub(in super::super) unsafe fn add_on_window_visibility_change_listener(&self, listener: Option<&WindowListener>) -> Result<(), CallbackFailure> {
        checked(native_view_tree_observer_sdk_add_window_visibility(&self.0, listener.map_or(std::ptr::null(), |value| value)))
    }
    /// # Safety
    /// Same original nullable callback identity on MAIN.
    pub(in super::super) unsafe fn remove_on_window_visibility_change_listener(&self, listener: Option<&Reference>) -> Result<(), CallbackFailure> {
        checked(native_view_tree_observer_sdk_remove_window_visibility(&self.0, listener.map_or(std::ptr::null(), |value| value)))
    }
}
