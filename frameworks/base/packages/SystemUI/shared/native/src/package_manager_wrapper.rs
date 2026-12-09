// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/system/PackageManagerWrapper.java
// Copyright (C) 2015 The Android Open Source Project

//! Original SystemUI shared PackageManagerWrapper singleton, statically linked
//! with its Launcher consumer. It is not a SystemUI-process service/APP copy.
pub use native_package_manager_home_sdk::HomeCandidate;
use native_component_name_sdk::ComponentName;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original shared PackageManagerWrapper around the same AppGlobals package manager.
pub struct PackageManagerWrapper{package_manager:Option<native_package_manager_home_sdk::PackageManager>}
/// Original class-static singleton slot, with no independent service authority.
pub struct ClassStatics{instance:once_cell::sync::OnceCell<Arc<PackageManagerWrapper>>}
impl ClassStatics{
    /// Constructs this class's original uninitialized singleton slot.
    pub fn new()->Self{Self{instance:once_cell::sync::OnceCell::new()}}
    /// Returns or initializes the original singleton and same AppGlobals manager.
    pub fn instance(&self)->Result<Arc<PackageManagerWrapper>,CallbackFailure>{
        self.instance.get_or_try_init(||Ok(Arc::new(PackageManagerWrapper{
            package_manager:native_package_manager_home_sdk::PackageManager::app_globals_package_manager()?
        }))).cloned()
    }
}
impl Default for ClassStatics{fn default()->Self{Self::new()}}
impl PackageManagerWrapper{
    /// Fills the supplied original candidate list and returns the same selected home;
    /// only the original remote-exception catch prints and returns null.
    pub fn get_home_activities(&self,candidates:&mut Vec<HomeCandidate>)->Result<Option<ComponentName>,CallbackFailure>{
        let manager=self.package_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match manager.get_home_activities(candidates){
            Ok(home)=>Ok(home),
            Err(error)if error.remote_exception=>{
                native_throwable_sdk::print_callback_failure(&error.failure)?;Ok(None)
            },
            Err(error)=>Err(error.failure),
        }
    }
}
