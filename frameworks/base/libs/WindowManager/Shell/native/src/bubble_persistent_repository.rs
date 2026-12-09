// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Reached BubblePersistentRepository constructor, not future overflow XML I/O.
use native_application_client::InwardApplicationContext;
use native_atomic_file_sdk::AtomicFile;
use native_context_sdk::Context;
use native_file_path_client::{FilePath, OperationError, PathError};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Same original repository and its tagged Framework AtomicFile.
pub struct BubblePersistentRepository {
    _bubble_file: AtomicFile,
}
impl BubblePersistentRepository {
    /// Original getFilesDir -> File(parent,"overflow_bubbles.xml") ->
    /// AtomicFile(file,"overflow-bubbles"). No exists, open or read occurs.
    pub fn new(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let context = Context::from_borrowed(application.as_abi());
        let directory = context.files_directory_path()
            .map_err(|error| error.into_callback_failure())?;
        let directory = FilePath::new(Some(&directory))
            .map_err(|error| path_failure(error))?;
        let name: Vec<u16> = "overflow_bubbles.xml".encode_utf16().collect();
        let file = directory.child(Some(&name))
            .map_err(|error| path_failure(error))?;
        let bubble_file = AtomicFile::with_commit_tag(file, "overflow-bubbles")?;
        Ok(Arc::new(Self { _bubble_file: bubble_file }))
    }
}
fn path_failure(error: PathError) -> CallbackFailure {
    match OperationError::from(error).into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
