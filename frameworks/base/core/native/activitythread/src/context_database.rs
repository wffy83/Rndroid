// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl's database-path branch; directory caches share the original Context mSync.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_file_path_client::FilePath;

impl NativeApplicationContext {
    /// Original getFileStreamPath: getFilesDir is evaluated before makeFilename
    /// inspects the nullable name, and the path policy runs after File creation.
    pub fn get_file_stream_path_utf16(&self, name: Option<&[u16]>)
        -> Result<FilePath, CallbackFailure> {
        let directory = self.get_files_dir()?;
        let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if name.contains(&47) {
            let mut message: Vec<u16> = "File ".to_utf16_vec();
            message.extend_from_slice(name);
            message.extend(" contains a path separator".encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let directory = FilePath::from_native_path(&directory.path)
            .map_err(context_failure::file_io)?;
        let file = directory.child(Some(name)).map_err(context_failure::file)?;
        let path = file.as_utf16();
        context_app_data_effects::policy_result(path_operation(Some(path)))?;
        Ok(file)
    }

    pub(super) fn checked_data_directory(&self, state: &LoadedApplicationContextState)
        -> Result<PathBuf, CallbackFailure> {
        let directory = state.paths.selected_data_dir(self.storage_kind)
            .map_err(context_failure::boundary)?.to_path_buf();
        let file = FilePath::from_native_path(&directory).map_err(context_failure::file_io)?;
        extern "C" { fn getuid() -> u32; }
        if !file.exists().map_err(context_failure::file)? && unsafe { getuid() } == 1_000 {
            crate::native_log_wtf::wtf(crate::native_log_wtf::MAIN, "ContextImpl",
                &format!("Data directory doesn't exist for package {}", state.paths.package_name),
                Some(&std::backtrace::Backtrace::force_capture().to_string()));
        }
        Ok(directory)
    }

    fn databases_directory(&self) -> Result<FilePath, CallbackFailure> {
        let directories = self.directories.lock();
        if directories.borrow().databases.is_none() {
            // Original ContextImpl checks getPackageName before getDataDir. The system
            // Context intentionally has no APP data binding or CE/DE storage receipt.
            let directory = if self.package_name() == "android" {
                PathBuf::from("/data/system")
            } else {
                let state = lock_unpoisoned(&self.inner.state).as_ref().cloned()
                    .ok_or_else(|| context_failure::boundary("Context.getDataDir called before LoadedApk binding"))?;
                self.checked_data_directory(&state)?.join("databases")
            };
            directories.borrow_mut().databases = Some(directory);
        }
        // Release the RefCell borrow before a policy/OS callback can reenter this Context.
        let cached = directories.borrow().databases.as_ref().expect("database directory cached").clone();
        // Same original static ensurePrivateDirExists, not an APP identity/installd effect.
        // Existing-path, errno/EEXIST and policy-failure behavior is shared with getFilesDir.
        context_app_data_effects::ensure_private_dir_exists(&cached, PRIVATE_FILES_DIRECTORY_MODE)?;
        FilePath::from_native_path(&cached).map_err(context_failure::file_io)
    }

    /// ContextImpl.getDatabasePath, including its absolute-name branch and delayed makeFilename
    /// validation. Returns the actual File spelling, not a guessed Settings-private data path.
    pub fn get_database_path(&self, name: &str) -> Result<FilePath, CallbackFailure> {
        let mut buffer = [0; 64];
        self.get_database_path_utf16(&native_utf16::encode_utf16_in(name, &mut buffer))
    }

    /// Original UTF-16 filename path for SQLiteOpenHelper callers. Preserve File's spelling
    /// (including unpaired units) instead of converting a database name through lossy UTF-8.
    pub fn get_database_path_utf16(&self, name: &[u16]) -> Result<FilePath, CallbackFailure> {
        if name.is_empty() {
            return Err(context_failure::boundary("database name index-0 original StringIndexOutOfBoundsException producer is not paired"));
        }
        if name.first() == Some(&47) {
            let separator = name.iter().rposition(|unit| *unit == 47).expect("absolute name separator");
            let directory = FilePath::new(Some(&name[..separator])).map_err(context_failure::file)?;
            let file = directory.child(Some(&name[separator..])).map_err(context_failure::file)?;
            if !directory.is_directory().map_err(context_failure::file)?
                && directory.mkdir().map_err(context_failure::file)? {
                let _ = crate::native_file_utils::set_permissions(directory.as_utf16(), 0o771, -1, -1)
                    .map_err(CallbackFailure::new)?;
            }
            return Ok(file);
        }
        let directory = self.databases_directory()?;
        if name.contains(&47) {
            let spelling = String::from_utf16(name).map_err(|_| context_failure::boundary(
                "makeFilename exception UTF-16 producer not paired for unpaired filename units"))?;
            return Err(context_failure::argument(&format!("File {spelling} contains a path separator")));
        }
        let file = directory.child(Some(name)).map_err(context_failure::file)?;
        let path = file.as_utf16();
        context_app_data_effects::policy_result(path_operation(Some(path)))?;
        Ok(file)
    }
}
