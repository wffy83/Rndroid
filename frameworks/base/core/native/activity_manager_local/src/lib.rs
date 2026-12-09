// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached `com.android.server.am.ActivityManagerLocal` LocalManager surface.
//!
//! The table deliberately contains only operations with a Native system-server consumer in the
//! current path.  It is not a second AMS state owner: every call remains synchronous on the
//! registered ActivityManager owner and carries its original failure handle.
#![allow(missing_docs)]
use native_handler_runtime::CallbackFailure;
use native_local_manager_registry::LocalManager;
pub use native_local_manager_registry::DuplicateManager;
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "com.android.server.am.ActivityManagerLocal";

#[repr(C)]
pub struct ActivityManagerLocalTable {
    pub can_start_foreground_service: unsafe extern "C" fn(*mut c_void, i32, u32, *const u8, usize, *mut bool) -> *mut c_void,
    pub can_allow_while_in_use_permission_in_fgs: unsafe extern "C" fn(*mut c_void, i32, u32, *const u8, usize, *mut bool) -> *mut c_void,
    pub temp_allow_while_in_use_permission_in_fgs: unsafe extern "C" fn(*mut c_void, i32, i64) -> *mut c_void,
}

/// # Safety
/// The context/table/release triple remains valid for every registry lease and release never unwinds.
pub unsafe fn publish(context: *mut c_void, table: &'static ActivityManagerLocalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateManager> {
    native_local_manager_registry::add_manager(NAME, context,
        (table as *const ActivityManagerLocalTable).cast(), release)
}

#[derive(Clone)]
pub struct ActivityManagerLocal(Arc<LocalManager>);
impl ActivityManagerLocal {
    pub fn get() -> Option<Self> { LocalManager::get(NAME).map(|value| Self(Arc::new(value))) }
    pub fn can_start_foreground_service(&self, pid: i32, uid: u32, package: &str)
        -> Result<bool, CallbackFailure> {
        self.query(|table, context, output| unsafe {
            (table.can_start_foreground_service)(context, pid, uid, package.as_ptr(), package.len(), output)
        })
    }
    pub fn can_allow_while_in_use_permission_in_fgs(&self, pid: i32, uid: u32, package: &str)
        -> Result<bool, CallbackFailure> {
        self.query(|table, context, output| unsafe {
            (table.can_allow_while_in_use_permission_in_fgs)(context, pid, uid, package.as_ptr(), package.len(), output)
        })
    }
    fn query(&self, call: impl FnOnce(&ActivityManagerLocalTable, *mut c_void, *mut bool) -> *mut c_void)
        -> Result<bool, CallbackFailure> {
        let mut value = false;
        let error = unsafe { call(self.0.table::<ActivityManagerLocalTable>(), self.0.context(), &mut value) };
        if error.is_null() { Ok(value) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
    pub fn temp_allow_while_in_use_permission_in_fgs(&self, uid: i32, duration_millis: i64)
        -> Result<(), CallbackFailure> {
        let error = unsafe { (self.0.table::<ActivityManagerLocalTable>().temp_allow_while_in_use_permission_in_fgs)(
            self.0.context(), uid, duration_millis) };
        if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
}
