// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Only this APP image's original PackageManagerWrapper class-static binding.
pub use native_systemui_shared::package_manager_wrapper::ClassStatics;
pub fn get_home_activities(candidates:&mut Vec<native_systemui_shared::package_manager_wrapper::HomeCandidate>)
    ->Result<Option<native_component_name_sdk::ComponentName>,native_handler_runtime::CallbackFailure>{
    crate::image::class_fields()?.package_manager_wrapper_fields.instance()?.get_home_activities(candidates)
}
