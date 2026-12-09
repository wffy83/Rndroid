// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutServiceInternal, published at the FIRST constructor statement after Context.
//! The shared LocalServices component retains the same Shortcut authority; no second service,
//! registry, state projection or cross-owner C interface is introduced.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_local_services::LocalService;
use crate::native_shortcut_state::{ShortcutAuthority, ShortcutPackageListener, ShortcutChangeCallback,
    ShortcutError, ShortcutInfo, CallerIdentity};
use std::ffi::c_void;
use std::sync::Arc;

const NAME: &str = "android.content.pm.ShortcutServiceInternal";
#[repr(C)]
struct Table {
    add_listener: unsafe fn(*mut c_void, Arc<dyn ShortcutPackageListener>),
    add_change_callback: unsafe fn(*mut c_void, Arc<dyn ShortcutChangeCallback>),
    has_host_permission: unsafe fn(*mut c_void, CallerIdentity, &str, u32) -> Result<bool, ShortcutError>,
    get_shortcuts: unsafe fn(*mut c_void, CallerIdentity, &str, u32, u32, Option<&str>, u32)
        -> Result<Vec<ShortcutInfo>, ShortcutError>,
}
unsafe fn add_listener(context: *mut c_void, listener: Arc<dyn ShortcutPackageListener>) {
    (*context.cast::<ShortcutAuthority>()).add_listener(listener);
}
unsafe fn add_change_callback(context: *mut c_void, callback: Arc<dyn ShortcutChangeCallback>) {
    (*context.cast::<ShortcutAuthority>()).add_shortcut_change_callback(callback);
}
unsafe fn has_host_permission(context: *mut c_void, caller: CallerIdentity, package: &str,
    user: u32) -> Result<bool, ShortcutError> {
    (*context.cast::<ShortcutAuthority>()).has_shortcut_host_permission_original(caller, package, user)
}
unsafe fn get_shortcuts(context: *mut c_void, caller: CallerIdentity, package: &str,
    launcher_user: u32, user: u32, query_package: Option<&str>, flags: u32) -> Result<Vec<ShortcutInfo>, ShortcutError> {
    (*context.cast::<ShortcutAuthority>()).get_shortcuts_original(caller, package, launcher_user, user, query_package, flags)
}
static TABLE: Table = Table { add_listener, add_change_callback, has_host_permission, get_shortcuts };

pub(crate) fn publish(owner: Arc<ShortcutAuthority>) -> Result<(), ShortcutError> {
    let result = unsafe { native_framework::native_local_services::add_service_owned(
        NAME, owner, (&TABLE as *const Table).cast()) };
    if result == 0 { Ok(()) } else {
        Err(ShortcutError::Original(native_framework::native_throwable_sdk::illegal_state_message(
            Some(&"Overriding service registration".to_utf16_vec()))))
    }
}

/// Same captured constructor LocalService. Unselected advanced methods are not synthesized
/// from this handle or used to infer that Shortcut's Binder has been published.
#[derive(Clone)]
pub struct ShortcutServiceInternal(Arc<LocalService>);
impl ShortcutServiceInternal {
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(Arc::new).map(Self) }
    pub fn add_listener(&self, listener: Arc<dyn ShortcutPackageListener>) {
        unsafe { (self.0.table::<Table>().add_listener)(self.0.context(), listener); }
    }
    pub fn add_shortcut_change_callback(&self, callback: Arc<dyn ShortcutChangeCallback>) {
        unsafe { (self.0.table::<Table>().add_change_callback)(self.0.context(), callback); }
    }
    pub fn has_shortcut_host_permission(&self, caller: CallerIdentity, package: &str, user: u32)
        -> Result<bool, ShortcutError> {
        unsafe { (self.0.table::<Table>().has_host_permission)(self.0.context(), caller, package, user) }
    }
    pub fn get_shortcuts(&self, caller: CallerIdentity, package: &str, launcher_user: u32,
        user: u32, query_package: Option<&str>, flags: u32) -> Result<Vec<ShortcutInfo>, ShortcutError> {
        unsafe { (self.0.table::<Table>().get_shortcuts)(self.0.context(), caller, package, launcher_user, user, query_package, flags) }
    }
}
