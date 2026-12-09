// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Activity argument operations for the bundled SDK's actual retained predicates.
//! These synchronous reads never move the Activity/filter authority into the OEM artifact.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{abi::ActivityView, owner::boundary};
use native_framework::{native_activity::ActivityBaseReference, native_application_abi::Reference,
    native_handler_runtime::CallbackFailure};
use std::ffi::c_void;

pub(crate) fn activity_view(activity: &Reference) -> ActivityView {
    ActivityView { activity, component, intent_action, intent_component, intent_package }
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):getComponentName
unsafe extern "C" fn component(activity: *const Reference, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, *const u16, usize, bool)) -> *mut c_void {
    let result = (|| {
        let activity = ActivityBaseReference::from_borrowed_activity_reference(&*activity)
            .ok_or_else(|| boundary("Window predicate Activity is not owner-issued"))?;
        if let Some(component) = activity.component_name() {
            let package = component.package_name().to_utf16_vec();
            let class = component.class_name().to_utf16_vec();
            emit(output, package.as_ptr(), package.len(), class.as_ptr(), class.len(), true);
        } else { emit(output, std::ptr::null(), 0, std::ptr::null(), 0, false); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):getIntentAction
unsafe extern "C" fn intent_action(activity: *const Reference, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)) -> *mut c_void {
    let result = (|| {
        let activity = ActivityBaseReference::from_borrowed_activity_reference(&*activity)
            .ok_or_else(|| boundary("Window predicate Activity is not owner-issued"))?;
        // Read the same mutable original Intent allocation, only at the SDK's request.
        let action = activity.launch_intent().and_then(|intent| intent.lock()
            .unwrap_or_else(|e| e.into_inner()).value.action.clone());
        if let Some(action) = action {
            let units = action.to_utf16_vec();
            emit(output, units.as_ptr(), units.len(), true);
        } else { emit(output, std::ptr::null(), 0, false); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):getIntentComponent
unsafe extern "C" fn intent_component(activity: *const Reference, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, *const u16, usize, bool, bool)) -> *mut c_void {
    let result = (|| {
        let activity = ActivityBaseReference::from_borrowed_activity_reference(&*activity)
            .ok_or_else(|| boundary("Window predicate Activity is not owner-issued"))?;
        let intent = activity.launch_intent();
        let component = intent.as_ref().and_then(|intent| intent.lock()
            .unwrap_or_else(|e| e.into_inner()).value.component.clone());
        if let Some(component) = component {
            let package = component.package_name().to_utf16_vec();
            let class = component.class_name().to_utf16_vec();
            emit(output, package.as_ptr(), package.len(), class.as_ptr(), class.len(), true, true);
        } else { emit(output, std::ptr::null(), 0, std::ptr::null(), 0, false, intent.is_some()); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):getIntentPackage
unsafe extern "C" fn intent_package(activity: *const Reference, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)) -> *mut c_void {
    let result = (|| {
        let activity = ActivityBaseReference::from_borrowed_activity_reference(&*activity)
            .ok_or_else(|| boundary("Window predicate Activity is not owner-issued"))?;
        let package = activity.launch_intent().and_then(|intent| intent.lock()
            .unwrap_or_else(|e| e.into_inner()).value.package_name.clone());
        if let Some(package) = package {
            let units = package.to_utf16_vec();
            emit(output, units.as_ptr(), units.len(), true);
        } else { emit(output, std::ptr::null(), 0, false); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
