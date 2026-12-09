// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsHistory's private owner-local handle to libbinder Parcel, not a second codec.
use super::{Error, Result};
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_battery_history_parcel_new() -> *mut c_void;
    fn native_battery_history_parcel_delete(p: *mut c_void);
    fn native_battery_history_parcel_data(p: *const c_void) -> *const u8;
    fn native_battery_history_parcel_size(p: *const c_void) -> usize;
    fn native_battery_history_parcel_position(p: *const c_void) -> usize;
    fn native_battery_history_parcel_resize(p: *mut c_void, size: usize) -> i32;
    fn native_battery_history_parcel_capacity(p: *mut c_void, size: usize) -> i32;
    fn native_battery_history_parcel_seek(p: *mut c_void, pos: usize);
    fn native_battery_history_parcel_set_data(p: *mut c_void, data: *const u8, size: usize) -> i32;
    fn native_battery_history_parcel_append(
        p: *mut c_void,
        from: *const c_void,
        offset: usize,
        size: usize,
    ) -> i32;
    fn native_battery_history_parcel_i32(p: *mut c_void, value: i32) -> i32;
    fn native_battery_history_parcel_i64(p: *mut c_void, value: i64) -> i32;
    fn native_battery_history_parcel_f64(p: *mut c_void, value: f64) -> i32;
    fn native_battery_history_parcel_string16(p: *mut c_void, value: *const u16, len: usize)
        -> i32;
    fn native_battery_history_parcel_read_i32(p: *mut c_void) -> i32;
    fn native_battery_history_parcel_read_i64(p: *mut c_void) -> i64;
    fn native_battery_history_parcel_read_string16(
        p: *mut c_void,
        context: *mut c_void,
        copy: extern "C" fn(*mut c_void, *const u16, usize) -> i32,
    ) -> i32;
}

/// The original libbinder Parcel used by BatteryStatsHistory and its owning BatteryStatsImpl.
pub struct Parcel(NonNull<c_void>);
// Like the original Parcel, a buffer may move between threads but requires its owner's lock.
unsafe impl Send for Parcel {}
impl Drop for Parcel {
    fn drop(&mut self) {
        unsafe {
            native_battery_history_parcel_delete(self.0.as_ptr());
        }
    }
}
fn status(value: i32) -> Result<()> {
    if value == 0 {
        Ok(())
    } else {
        Err(Error::Parcel(value))
    }
}
impl Parcel {
    pub fn new() -> Result<Self> {
        NonNull::new(unsafe { native_battery_history_parcel_new() })
            .map(Self)
            .ok_or(Error::Parcel(-libc::ENOMEM))
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut p = Self::new()?;
        status(unsafe {
            native_battery_history_parcel_set_data(p.0.as_ptr(), bytes.as_ptr(), bytes.len())
        })?;
        p.seek(0);
        Ok(p)
    }
    pub fn bytes(&self) -> &[u8] {
        if self.size() == 0 {
            return &[];
        }
        unsafe {
            std::slice::from_raw_parts(
                native_battery_history_parcel_data(self.0.as_ptr()),
                self.size(),
            )
        }
    }
    pub fn size(&self) -> usize {
        unsafe { native_battery_history_parcel_size(self.0.as_ptr()) }
    }
    pub fn position(&self) -> usize {
        unsafe { native_battery_history_parcel_position(self.0.as_ptr()) }
    }
    pub(crate) fn resize(&mut self, size: usize) -> Result<()> {
        status(unsafe { native_battery_history_parcel_resize(self.0.as_ptr(), size) })
    }
    pub(crate) fn capacity(&mut self, size: usize) -> Result<()> {
        status(unsafe { native_battery_history_parcel_capacity(self.0.as_ptr(), size) })
    }
    pub fn seek(&mut self, pos: usize) {
        unsafe {
            native_battery_history_parcel_seek(self.0.as_ptr(), pos);
        }
    }
    pub(crate) fn append(&mut self, from: &Self, offset: usize, size: usize) -> Result<()> {
        status(unsafe {
            native_battery_history_parcel_append(self.0.as_ptr(), from.0.as_ptr(), offset, size)
        })
    }
    pub fn i32(&mut self, value: i32) -> Result<()> {
        status(unsafe { native_battery_history_parcel_i32(self.0.as_ptr(), value) })
    }
    pub fn i64(&mut self, value: i64) -> Result<()> {
        status(unsafe { native_battery_history_parcel_i64(self.0.as_ptr(), value) })
    }
    pub fn f64(&mut self, value: f64) -> Result<()> {
        status(unsafe { native_battery_history_parcel_f64(self.0.as_ptr(), value) })
    }
    pub fn string16(&mut self, value: Option<&[u16]>) -> Result<()> {
        // Preserve null, empty, and truncated surrogate code units independently.
        let (ptr, len) = value.map_or((std::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        status(unsafe { native_battery_history_parcel_string16(self.0.as_ptr(), ptr, len) })
    }
    pub fn read_i32(&mut self) -> i32 {
        // Same value overload and cursor behavior as android.os.Parcel.readInt/readLong.
        // Append/unmarshal/write errors are still propagated through their status interfaces.
        unsafe { native_battery_history_parcel_read_i32(self.0.as_ptr()) }
    }
    pub fn read_i64(&mut self) -> i64 {
        unsafe { native_battery_history_parcel_read_i64(self.0.as_ptr()) }
    }
    pub fn read_string16(&mut self) -> Result<Option<Vec<u16>>> {
        extern "C" fn collect(context: *mut c_void, value: *const u16, len: usize) -> i32 {
            let output = unsafe { &mut *(context as *mut Option<Vec<u16>>) };
            if value.is_null() {
                *output = None;
                return 0;
            }
            let mut copied = Vec::new();
            if copied.try_reserve_exact(len).is_err() {
                return -libc::ENOMEM;
            }
            copied.extend_from_slice(unsafe { std::slice::from_raw_parts(value, len) });
            *output = Some(copied);
            0
        }
        let mut output = None;
        status(unsafe {
            native_battery_history_parcel_read_string16(
                self.0.as_ptr(),
                &mut output as *mut _ as *mut c_void,
                collect,
            )
        })?;
        Ok(output)
    }
}
