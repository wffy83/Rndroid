// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK view of the original FileWriter used as a Writer argument.
use std::ffi::c_void;

/// SDK reference to the original CoreOj FileWriter object used as a Writer
/// argument. This contains no encoder, monitor, file state or allocating owner.
#[derive(Clone)]
pub struct SdkFileWriter(native_application_abi::Reference);
impl SdkFileWriter {
    /// Original FileWriter(File,boolean), with the real File and append flag.
    pub fn open(file: &native_file_path_client::FilePath, append: bool)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_file_writer_sdk_open(file: *const native_file_path_client::FileReference,
            append: bool, output: *mut native_application_abi::Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let original = unsafe { native_file_writer_sdk_open(file.as_reference(), append, output.as_mut_ptr()) };
        if original.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(original) }) }
    }
    /// Same original Writer argument; the receiving CoreOj owner checks issuer.
    pub fn as_reference(&self) -> &native_application_abi::Reference { &self.0 }
}
