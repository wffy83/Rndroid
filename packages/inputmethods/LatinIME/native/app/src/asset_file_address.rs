// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable AssetFileAddress: physical file or an APK asset range.
use super::binary_dictionary::{file, file_failure, delete_recursively};
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;

pub(crate) struct AssetFileAddress {
    pub(crate) filename: Vec<u16>,
    pub(crate) offset: i64,
    pub(crate) length: i64,
}
impl AssetFileAddress {
    pub(crate) fn from_file(file: &FilePath) -> Result<Option<Self>, CallbackFailure> {
        if !file.is_file().map_err(|error| file_failure(error.into()))? { return Ok(None); }
        let absolute = file.absolute_file().map_err(|error| file_failure(error.into()))?;
        let length = file.length().map_err(|error| file_failure(error.into()))?;
        Ok(Some(Self { filename: absolute.as_utf16().to_vec(), offset: 0, length }))
    }
    pub(crate) fn from_filename(filename: Option<&[u16]>)
        -> Result<Option<Self>, CallbackFailure> {
        let Some(filename) = filename else { return Ok(None); };
        Self::from_file(&file(filename)?)
    }
    pub(crate) fn from_filename_and_offset(filename: Option<&[u16]>, offset: i64, length: i64)
        -> Result<Option<Self>, CallbackFailure> {
        let Some(filename) = filename else { return Ok(None); };
        if !file(filename)?.is_file().map_err(|error| file_failure(error.into()))? {
            return Ok(None);
        }
        // Unlike makeFromFile, the original keeps the supplied filename here;
        // it does not canonicalize it or replace the APK path with /proc/self/fd.
        Ok(Some(Self { filename: filename.to_vec(), offset, length }))
    }
    pub(crate) fn points_to_physical_file(&self) -> bool { self.offset == 0 }
    pub(crate) fn delete_underlying_file(&self) -> Result<(), CallbackFailure> {
        delete_recursively(&file(&self.filename)?)?;
        Ok(())
    }
}
