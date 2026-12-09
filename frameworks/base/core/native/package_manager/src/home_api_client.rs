// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackageManager.java
// Copyright (C) 2006 The Android Open Source Project

//! Pure IPackageManager API receiver for SystemUI shared's original wrapper.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[path = "home_api_wire.rs"]
mod wire;
use wire::CandidateOutput;

/// One original ResolveInfo received from PackageManager in the home candidate list.
pub struct HomeCandidate {
    _owner: SharedReference,
}

/// SDK reference to the original IPackageManager endpoint selected by AppGlobals.
pub struct PackageManager(SharedReference);
/// Original call failure together with its RemoteException classification.
pub struct BinderTransactionFailure{
    /// Whether the original failure is a RemoteException caught by the caller.
    pub remote_exception:bool,
    /// The original failure, retaining its source through final release return.
    pub failure:CallbackFailure}
impl PackageManager{
    /// Returns the actual nullable package-manager endpoint from AppGlobals.
    pub fn app_globals_package_manager()->Result<Option<Self>,CallbackFailure>{unsafe{
        let mut out=MaybeUninit::uninit();let mut found=false;check(native_app_globals_sdk_package_manager(out.as_mut_ptr(),&mut found))?;
        Ok(if found{Some(Self(SharedReference::from_owned(out.assume_init())))}else{None})
    }}
    /// Fills the supplied candidates and returns the nullable preferred ComponentName.
    pub fn get_home_activities(&self, candidates: &mut Vec<HomeCandidate>)
        -> Result<Option<native_component_name_sdk::ComponentName>, BinderTransactionFailure> {
        let list = CandidateOutput {
            context: (candidates as *mut Vec<HomeCandidate>).cast(),
            assign: assign_candidate,
            finish: finish_candidates,
        };
        let mut out = MaybeUninit::uninit();
        let mut found = false;
        let mut remote_exception = false;
        // Frame borrows output and assigns synchronously before returning the selected home.
        unsafe {
            let error = native_package_manager_sdk_home_activities(
                self.0.as_reference(), &list, out.as_mut_ptr(), &mut found, &mut remote_exception,
            );
            check(error).map_err(|failure| BinderTransactionFailure { remote_exception, failure })?;
            if found {
                Ok(Some(native_component_name_sdk::ComponentName::from_owned_reference(out.assume_init())))
            } else {
                Ok(None)
            }
        }
    }
}

// API: M:android.content.pm.IPackageManager#getHomeActivities(java.util.List<android.content.pm.ResolveInfo>)
unsafe extern "C" fn assign_candidate(context: *mut c_void, index: usize, value: *const Reference)
    -> bool {
    // CandidateOutput retains the unique Vec borrow. The original owner emits
    // indices in order and retains each ResolveInfo through this callback.
    let candidates = unsafe { &mut *context.cast::<Vec<HomeCandidate>>() };
    if index > candidates.len() {
        return false;
    }
    if index == candidates.len() && candidates.try_reserve(1).is_err() {
        return false;
    }
    let owner = unsafe { SharedReference::from_owned((*value).clone()) };
    let candidate = HomeCandidate { _owner: owner };
    if let Some(slot) = candidates.get_mut(index) {
        *slot = candidate;
    } else {
        candidates.push(candidate);
    }
    true
}

// API: M:android.content.pm.IPackageManager#getHomeActivities(java.util.List<android.content.pm.ResolveInfo>)
unsafe extern "C" fn finish_candidates(context: *mut c_void, count: usize) {
    let candidates = unsafe { &mut *context.cast::<Vec<HomeCandidate>>() };
    if count < candidates.len() {
        for candidate in candidates.drain(count..) {
            drop(candidate);
        }
    }
}

unsafe fn check(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}}
extern "C"{
    fn native_app_globals_sdk_package_manager(out:*mut Reference,found:*mut bool)->*mut c_void;
    fn native_package_manager_sdk_home_activities(input:*const Reference,list:*const CandidateOutput,out:*mut Reference,found:*mut bool,remote:*mut bool)->*mut c_void;
}
