// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless API projections on the same original cached PackageManager.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_activity_info_query_sdk::ActivityInfo;
use std::{ffi::c_void,mem::MaybeUninit};
impl super::PackageManager{
    /// Resolves the same original Intent to its nullable ActivityInfo result.
    pub fn resolve_activity_info(&self,intent:Option<&native_intent_sdk::Intent>,flags:i64)->Result<Option<ActivityInfo>,CallbackFailure>{unsafe{
        let mut out=MaybeUninit::uninit();let mut found=false;
        check(native_context_sdk_package_manager_resolve_activity_info(self.0.as_ptr(),intent.map_or(std::ptr::null(),|v|v.as_reference()),flags,out.as_mut_ptr(),&mut found))?;
        Ok(if found{Some(ActivityInfo::from_owned_reference(out.assume_init()))}else{None})
    }}
    /// Reads the original ActivityInfo for this component on the same cached manager.
    pub fn activity_info(&self,component:Option<&native_component_name_sdk::ComponentName>,flags:i64)->Result<ActivityInfo,CallbackFailure>{unsafe{
        let mut out=MaybeUninit::uninit();check(native_context_sdk_package_manager_activity_info(self.0.as_ptr(),
            component.map_or(std::ptr::null(),|v|v.as_reference()),flags,out.as_mut_ptr()))?;Ok(ActivityInfo::from_owned_reference(out.assume_init()))
    }}
}
unsafe fn check(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}}
extern "C"{
    fn native_context_sdk_package_manager_resolve_activity_info(owner:*const c_void,intent:*const Reference,flags:i64,out:*mut Reference,found:*mut bool)->*mut c_void;
    fn native_context_sdk_package_manager_activity_info(owner:*const c_void,component:*const Reference,flags:i64,out:*mut Reference)->*mut c_void;
}
