// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure FileDescriptor.sync API operations on the same producer-owned descriptor.
use native_file_path_client::Failure;
use std::ffi::c_void;
/// Original descriptor reference; this reference never independently owns OS closure.
#[repr(C)]
pub struct Reference {
    data: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    sync: unsafe extern "C" fn(*const c_void) -> bool,
}
impl Reference {
    /// Transfers one owned descriptor reference from the original producer.
    ///
    /// # Safety
    /// The data owns a live reference paired with these operations. The producer
    /// permits each operation on this thread and remains loaded through release.
    pub unsafe fn from_owned_parts(
        data: *const c_void,
        retain: unsafe extern "C" fn(*const c_void),
        release: unsafe extern "C" fn(*const c_void),
        sync: unsafe extern "C" fn(*const c_void) -> bool,
    ) -> Self {
        Self { data, retain, release, sync }
    }
}
impl Clone for Reference {
    fn clone(&self) -> Self {
        unsafe { (self.retain)(self.data) };
        Self { data: self.data, retain: self.retain, release: self.release, sync: self.sync }
    }
}
impl Drop for Reference {
    fn drop(&mut self) { unsafe { (self.release)(self.data) }; }
}
/// Retained original descriptor object, not a copied raw fd.
pub struct FileDescriptor(Reference);
impl FileDescriptor {
    /// Adopts the producer-issued descriptor and its lifetime operations.
    pub fn from_owned(reference: Reference) -> Self { Self(reference) }
    /// Original FileDescriptor.sync, including SyncFailedException category.
    pub fn sync(&self) -> Result<(), Failure> {
        if unsafe { (self.0.sync)(self.0.data) } { Ok(()) } else { Err(Failure::sync_failed()) }
    }
}
