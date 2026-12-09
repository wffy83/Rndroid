// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UMS's original local Binder interface, retaining its actual authority without another map.
use super::NativeUserAuthority;
use native_framework::native_user_manager_mode_abi::{Complete, StatusRef, USER_DESCRIPTOR, UserModeTable};
use std::{ffi::c_void, sync::Arc};
unsafe extern "C" fn mode(owner: *mut c_void, complete: Complete, output: *mut c_void) {
    match super::headless_mode(&*owner.cast::<Arc<NativeUserAuthority>>()) {
        Ok(mode) => complete(output, StatusRef::OK, mode, 0),
        Err(status) => complete(output, StatusRef::borrow(&status), false, 0),
    }
}
unsafe extern "C" fn release(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<Arc<NativeUserAuthority>>()));
}
static TABLE: UserModeTable = UserModeTable { is_headless: mode };
pub(crate) fn attach(binder: &binder::SpIBinder, owner: &Arc<NativeUserAuthority>) -> bool {
    unsafe { native_framework::native_framework_binder_client::attach_interface(binder, USER_DESCRIPTOR,
        Box::into_raw(Box::new(owner.clone())).cast(),
        (&TABLE as *const UserModeTable).cast(), release) }
}
