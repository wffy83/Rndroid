// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DscpPolicyTracker constructor: original two pinned BpfMap opens, with caught errno.
//! The active-policy and interface maps stay in this owner and are not populated at startup.

use std::ffi::c_void;
use std::io;
use std::ptr::NonNull;

extern "C" {
    fn native_connectivity_dscp_tracker_new(error: *mut i32) -> *mut c_void;
    fn native_connectivity_dscp_tracker_delete(tracker: *mut c_void);
}

/// Owns both opened maps. The Java constructor's no-rules/no-attached-interfaces state is
/// preserved; later policy events must extend this same owner rather than a parallel map.
pub struct DscpPolicyTracker(NonNull<c_void>);
// The C++ tracker currently owns only two BorrowedBpfMap<int32_t, Value> views (integer FDs,
// owned by the process BpfMap cache), with no callback or thread-affine allocator. Moving the
// sole owner for CS publication/destruction is safe; access remains serialized by the one
// CS-owned Mutex and future policy operations remain on the original Handler thread.
unsafe impl Send for DscpPolicyTracker {}

impl DscpPolicyTracker {
    /// `new DscpPolicyTracker()` either returns both maps or the exact opening errno.
    pub fn new() -> Result<Self, io::Error> {
        let mut error = 0;
        let tracker = unsafe { native_connectivity_dscp_tracker_new(&mut error) };
        match NonNull::new(tracker) {
            Some(tracker) => Ok(Self(tracker)),
            None => Err(io::Error::from_raw_os_error(error)),
        }
    }
}

impl Drop for DscpPolicyTracker {
    fn drop(&mut self) {
        unsafe { native_connectivity_dscp_tracker_delete(self.0.as_ptr()) }
    }
}
