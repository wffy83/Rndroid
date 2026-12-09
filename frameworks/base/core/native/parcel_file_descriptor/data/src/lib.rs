// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ParcelFileDescriptor.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.os.ParcelFileDescriptor.java's complete deprecated fromData method.
//! The original MemoryFile owns its mapping and FD; this function neither copies
//! the ashmem engine nor introduces another owner or an owner-to-owner C seam.
use native_handler_runtime::CallbackFailure;
use crate::native_memory_file::MemoryFile;
use crate::native_parcel_file_descriptor::ParcelFileDescriptor;
use std::sync::Arc;

/// Original null early return, MemoryFile create/write/deactivate/getFD/dup,
/// followed by its unconditional close. The local MemoryFile is never exposed;
/// the successful duplicate outlives its mapping and original descriptor.
pub fn from_data(data: Option<&[u8]>, name: Option<&[u16]>)
    -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
    let Some(data) = data else { return Ok(None); };
    let length = i32::try_from(data.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let file = MemoryFile::new(name, length)?;
    let body = (|| {
        if !data.is_empty() {
            // This local-only mapping has no concurrent access or escaped alias.
            unsafe { file.write_bytes(data.as_ptr(), data.len(), 0, 0, length) }?;
        }
        unsafe { file.deactivate() }?;
        let descriptor = file.get_file_descriptor();
        unsafe { ParcelFileDescriptor::dup(descriptor.as_raw()) }.map(Some)
    })();
    // Original finally replaces an earlier failure if close itself fails.
    unsafe { file.close() }?;
    body
}
