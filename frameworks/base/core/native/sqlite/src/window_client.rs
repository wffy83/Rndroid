// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Unique handle adapter; window storage and start position remain in the Framework owner.
use std::{ffi::{c_char, c_void, CStr}, marker::PhantomData, ptr::NonNull, rc::Rc};
extern "C" {
    fn native_framework_cursor_window_create(name: *const u16, length: usize,
        error: *mut c_char, capacity: usize) -> *mut c_void;
    fn native_framework_cursor_window_drop(raw: *mut c_void);
    fn native_framework_cursor_window_bounds(raw: *const c_void, start: *mut i32, rows: *mut i32);
    fn native_framework_cursor_window_long(raw: *const c_void, row: i32, column: i32,
        value: *mut i64, error: *mut c_char, capacity: usize) -> bool;
}
/// Original CursorWindow, confined to one cursor thread; mutable filling cannot overlap reads.
pub struct CursorWindow {
    pub(in crate::native_sqlite_runtime_client) raw: NonNull<c_void>,
    _thread: PhantomData<Rc<()>>,
}
impl CursorWindow {
    /// Uses the original process-shared resource size; empty name becomes "<unnamed>".
    pub fn new(name: &[u16]) -> Result<Self, String> {
        let mut error = [0; 1024];
        let raw = unsafe { native_framework_cursor_window_create(name.as_ptr(), name.len(),
            error.as_mut_ptr(), error.len()) };
        let raw = NonNull::new(raw).ok_or_else(|| unsafe {
            CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned()
        })?;
        Ok(Self { raw, _thread: PhantomData })
    }
    /// Current absolute start position and number of stored rows (not total query count).
    pub fn bounds(&self) -> (i32, i32) {
        let (mut start, mut rows) = (0, 0);
        unsafe { native_framework_cursor_window_bounds(self.raw.as_ptr(), &mut start, &mut rows); }
        (start, rows)
    }
    /// Original native conversion, including base-0 text parsing, null=0 and BLOB rejection.
    pub fn long(&self, row: i32, column: i32) -> Result<i64, String> {
        let mut error = [0; 1024];
        let mut value = 0;
        if unsafe { native_framework_cursor_window_long(self.raw.as_ptr(), row, column,
            &mut value, error.as_mut_ptr(), error.len()) } { Ok(value) }
        else { Err(unsafe { CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned() }) }
    }
}
impl Drop for CursorWindow {
    fn drop(&mut self) { unsafe { native_framework_cursor_window_drop(self.raw.as_ptr()); } }
}
