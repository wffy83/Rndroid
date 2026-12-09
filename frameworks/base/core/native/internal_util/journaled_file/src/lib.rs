// Copyright (C) 2009 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! core/java/com/android/internal/util/JournaledFile.java, all declared members.
//! The original internal.util.JournaledFile, with the same rename/delete
//! outcomes and partial state. This does not replace it with AtomicFile policy.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_journaled_file;

pub mod sized_input_stream;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
#[cfg(target_os = "android")]
pub use native_core_oj::native_file_path_owner::FilePath;
#[cfg(target_os = "android")]
use native_core_oj::native_file_path_owner::{OperationError, QueryError};
#[cfg(not(target_os = "android"))]
pub use native_file_path_client::FilePath;
#[cfg(not(target_os = "android"))]
use native_file_path_client::{OperationError, QueryError};
fn query_failure(error: QueryError) -> CallbackFailure {
    #[cfg(target_os = "android")]
    let error = {
        if matches!(&error, QueryError::Allocation(_))
            || matches!(&error, QueryError::FileSystem(query) if query.view().status == 3) {
            return native_throwable_sdk::out_of_memory_failure();
        }
        OperationError::from(error).into_policy_uncaught()
    };
    #[cfg(not(target_os = "android"))]
    let error = OperationError::from(error).into_uncaught();
    match error {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}

/// Original one real/temp pair and its uncommitted-writing state. The caller
/// supplies the original serialization, as required by JournaledFile.java.
/// - real / member, nullable Arc of the original File / committed pathname / final journal drop.
/// - temporary / member, nullable Arc of the original File / tentative pathname / final journal drop.
/// Returned File handles retain the same File independently of this journal.
/// The caller still owns locking, stream close, commit and rollback. Dropping a
/// journal never commits or rolls back an unfinished write. File storage releases
/// on its last Native holder instead of Java GC; the immutable File owns no FD.
pub struct JournaledFile {
    real: Option<Arc<FilePath>>, temporary: Option<Arc<FilePath>>, writing: bool,
}
fn required<'a>(file:&'a Option<Arc<FilePath>>,method:&str)->Result<&'a Arc<FilePath>,CallbackFailure>{
    file.as_ref().ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
        &format!("Attempt to invoke virtual method 'boolean java.io.File.{method}' on a null object reference").to_utf16_vec())))
}
fn illegal_state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(
        Some(&message.to_utf16_vec()))
}
impl JournaledFile {
    /// Constructs without touching either file.
    pub fn new(real: Option<Arc<FilePath>>, temporary: Option<Arc<FilePath>>) -> Self {
        Self { real, temporary, writing: false }
    }
    /// Performs original recovery/cleanup and chooses the original File object.
    pub fn choose_for_read(&self) -> Result<Arc<FilePath>, CallbackFailure> {
        if required(&self.real,"exists()")?.exists().map_err(query_failure)? {
            let result=self.real.as_ref().expect("same File field after exists").clone();
            if required(&self.temporary,"exists()")?.exists().map_err(query_failure)? {
                let _ = required(&self.temporary,"delete()")?.delete().map_err(query_failure)?;
            }
            Ok(result)
        } else if required(&self.temporary,"exists()")?.exists().map_err(query_failure)? {
            let result=self.temporary.as_ref().expect("same File field after exists").clone();
            // Original returns the temporary File even if renameTo succeeded.
            let _ = required(&self.temporary,"renameTo(java.io.File)")?.rename_to(
                self.real.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?).map_err(query_failure)?;
            Ok(result)
        } else { Ok(self.real.as_ref().expect("same File field after exists").clone()) }
    }
    /// Sets writing only after original real/temp preparation succeeds.
    pub fn choose_for_write(&mut self) -> Result<Arc<FilePath>, CallbackFailure> {
        if self.writing { return Err(illegal_state("uncommitted write already in progress")); }
        if !required(&self.real,"exists()")?.exists().map_err(query_failure)? {
            match required(&self.real,"createNewFile()")?.create_new_file() {
                Ok(_) => {},
                Err(error) => {
                    #[cfg(target_os = "android")]
                    let io = matches!(&error, QueryError::FileSystem(query) if query.view().status == 4);
                    #[cfg(not(target_os = "android"))]
                    let io = matches!(&error, QueryError::FileSystem(error) if error.is_io());
                    if io { /* original IOException catch */ }
                    else {
                    let original=query_failure(error);
                    if !native_throwable_sdk::has_catch_membership(&original,
                        native_throwable_sdk::CatchMembership::IOException){return Err(original);}
                    // Policy failures carry the real thrown object too. The
                    // catch matches its class hierarchy, not its source code.
                    drop(original);
                    }
                },
            }
        }
        if required(&self.temporary,"exists()")?.exists().map_err(query_failure)? {
            let _ = required(&self.temporary,"delete()")?.delete().map_err(query_failure)?;
        }
        self.writing = true;
        Ok(self.temporary.as_ref().expect("same File field after exists").clone())
    }
    /// Clears writing before the original best-effort rename.
    pub fn commit(&mut self) -> Result<(), CallbackFailure> {
        if !self.writing { return Err(illegal_state("no file to commit")); }
        self.writing = false;
        let _ = required(&self.temporary,"renameTo(java.io.File)")?.rename_to(
            self.real.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?).map_err(query_failure)?;
        Ok(())
    }
    /// Clears writing before the original best-effort delete.
    pub fn rollback(&mut self) -> Result<(), CallbackFailure> {
        if !self.writing { return Err(illegal_state("no file to roll back")); }
        self.writing = false;
        let _ = required(&self.temporary,"delete()")?.delete().map_err(query_failure)?;
        Ok(())
    }
}
