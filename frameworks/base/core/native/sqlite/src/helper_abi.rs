// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteOpenHelper's synchronous Context/schema callbacks. No Rust object ABI crosses a DSO.
use std::ffi::c_void;
/// Every successful path sink is called synchronously with borrowed UTF-16 units.
pub type PathSink = unsafe extern "C" fn(*mut c_void, *const u16, usize);
/// The callback object is owned by the helper until drop. Error outputs transfer SQLite errors.
#[repr(C)]
pub struct Callbacks {
    /// Original subclass/Context object, never held in a global registry.
    pub context: *mut c_void,
    /// Context.getDatabasePath for the original named helper.
    pub path: unsafe extern "C" fn(*mut c_void, *const u16, usize, *mut c_void, PathSink,
        *mut *mut c_void) -> bool,
    /// Original onConfigure callback.
    pub configure: unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> bool,
    /// Original onCreate callback.
    pub create: unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> bool,
    /// Original onUpgrade/onDowngrade callbacks, selected by the helper's version comparison.
    pub upgrade: unsafe extern "C" fn(*mut c_void, *const c_void, i32, i32, *mut *mut c_void) -> bool,
    /// Original onDowngrade callback.
    pub downgrade: unsafe extern "C" fn(*mut c_void, *const c_void, i32, i32, *mut *mut c_void) -> bool,
    /// Original onOpen callback.
    pub open: unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> bool,
    /// Original onBeforeDelete, before closing/deleting an obsolete database.
    pub before_delete: unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> bool,
    /// Releases the callback object exactly once, after the helper's database reference.
    pub drop: unsafe extern "C" fn(*mut c_void),
}
