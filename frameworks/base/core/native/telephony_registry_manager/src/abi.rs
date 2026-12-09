// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_void;
pub use native_context_abi::StatusRef;
use crate::native_telephony_callback::DisplayInfo;
pub const DESCRIPTOR: &str = "com.android.internal.telephony.ITelephonyRegistry";
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef);
/// Synchronous borrowed original listenWithEventList arguments; tag null differs from empty.
#[repr(C)]
pub struct ListenRequest {
    pub renounce_fine: bool, pub renounce_coarse: bool, pub sub_id: i32,
    pub package: *const u8, pub package_len: usize,
    pub tag: *const u8, pub tag_len: usize,
    pub callback: *mut c_void, pub events: *const i32, pub events_len: usize, pub notify_now: bool,
}
#[repr(C)]
pub struct LocalRegistry {
    pub listen: unsafe extern "C" fn(*mut c_void, *const ListenRequest, Complete, *mut c_void),
    pub carrier: unsafe extern "C" fn(*mut c_void, bool, i32, *mut c_void, *const u8, usize,
        Complete, *mut c_void),
    pub subscriptions: unsafe extern "C" fn(*mut c_void, *const SubscriptionChange, Complete, *mut c_void),
    pub display_info: unsafe extern "C" fn(*mut c_void, i32, i32, *const DisplayInfo,
        Complete, *mut c_void),
}

#[repr(C)]
pub struct SubscriptionChange {
    pub add: bool, pub callback: *mut c_void,
    pub package: *const u8, pub package_len: usize,
    pub tag: *const u8, pub tag_len: usize,
}
