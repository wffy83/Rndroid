// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Descriptor borrowed during AnimatorSet.addListener on the callback's Looper.
use native_application_abi::Reference;
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone)]
pub struct Listener {
    pub object: Reference,
    pub identity: u64,
    /// 0=start, 1=cancel, 2=end; each is the original listener's actual method.
    pub invoke: unsafe extern "C" fn(*const c_void, &Reference, u32) -> *mut c_void,
}
