// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UpdatableFontDir empty restored-data initialization. Nonempty
//! update input is refused BEFORE the original destructive recovery catch;
//! missing implementation is never treated as a corrupt font to delete.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_file_path_client::FilePath;
use f::native_atomic_file::AtomicFile;
const FILES: &str = "/data/fonts/files";
const CONFIG: &str = "/data/fonts/config/config.xml";
fn path(value: &str) -> Result<FilePath> {
    FilePath::from_native_path(std::path::Path::new(value)).map_err(io_failure)
}
fn io_failure(error: std::io::Error) -> CallbackFailure {
    match f::native_atomic_file::into_uncaught(error) {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn config_file() -> Result<AtomicFile> {
    AtomicFile::with_logger(path(CONFIG)?, None).map_err(|error| io_failure(error.into()))
}
fn log(priority: i32, message: &str) {
    f::native_log_println::println_buffer(3, priority,
        &"FontManagerService".to_utf16_vec(),
        &message.to_utf16_vec());
}
pub(super) fn delete_all_files() -> Result<()> {
    log(4, "Entering safe mode. Deleting all font updates.");
    let config = path(CONFIG)?;
    let files = path(FILES)?;
    if AtomicFile::with_logger(config, None).map_err(|error|io_failure(error.into()))
        .and_then(|config|config.delete().map_err(io_failure)).is_err() {
        log(5, "Failed to delete /data/fonts/config/config.xml");
    }
    if f::native_file_utils::delete_contents(&files).is_err() {
        log(5, "Failed to delete /data/fonts/files");
    }
    Ok(())
}
enum RestoreFailure { Original(CallbackFailure), Unimplemented(&'static str) }
impl RestoreFailure {
    fn into_failure(self) -> CallbackFailure {
        match self { Self::Original(error) => error, Self::Unimplemented(message) => pending(message) }
    }
}
pub(super) struct UpdatableFontDir {
    files: FilePath,
    config: AtomicFile,
    _certs: Vec<Option<String>>,
    last_modified: i64,
    version: i32,
}
impl UpdatableFontDir {
    pub(super) fn new(context: &NativeApplicationContext) -> Result<Self> {
        let resources = context.context_resources().map_err(|e|e.into_callback_failure())?
            .ok_or_else(f::native_throwable_sdk::null_pointer_failure)?;
        let id = resources.named_identifier("config_fontManagerServiceCerts", "array", "android")
            .map_err(|e|e.into_callback_failure())?;
        let certs = resources.string_array_classified(id).map_err(|e|e.into_callback_failure())?;
        Ok(Self { files: path(FILES)?, config: config_file()?, _certs: certs, last_modified: 0, version: 1 })
    }
    fn read_persistent_config(&self) -> std::result::Result<(), RestoreFailure> {
        match self.config.open_read() {
            Err(error) if f::native_atomic_file::is_io_error(&error) => Ok(()),
            Err(error) => Err(RestoreFailure::Original(io_failure(error))),
            Ok(file) => {
                drop(file);
                Err(RestoreFailure::Unimplemented("FontManager nonempty persistent font configuration restoration is not implemented"))
            }
        }
    }
    pub(super) fn load_font_file_map(&mut self) -> Result<()> {
        self.last_modified = 0; self.version = 1;
        let loaded = (|| {
            self.read_persistent_config()?;
            match self.files.list_files().map_err(|error|RestoreFailure::Original(io_failure(error.into())))? {
                Some(files) if files.is_empty() => Ok(true),
                Some(_) => Err(RestoreFailure::Unimplemented("FontManager nonempty updated-font directory restoration is not implemented")),
                None => { log(6, "Could not read: /data/fonts/files"); Ok(false) }
            }
        })();
        let (success, caught) = match loaded {
            Ok(success) => (success, Ok(())),
            Err(RestoreFailure::Original(error)) =>
                (false, log_exception(&error, "Failed to load font mappings.", 6)),
            Err(gap @ RestoreFailure::Unimplemented(_)) => return Err(gap.into_failure()),
        };
        if !success {
            self.last_modified = 0;
            // Original finally also runs when printing the caught Throwable
            // fails. Its failure supersedes that earlier failure, as in Java.
            let _ = f::native_file_utils::delete_contents(&self.files)?;
        }
        caught
    }
    pub(super) fn system_font_config(&self) -> Result<f::FontConfig> {
        let mut config = f::native_system_fonts::preinstalled_configuration()?;
        self.read_persistent_config().map_err(RestoreFailure::into_failure)?;
        config.last_modified_date = self.last_modified;
        config.config_version = self.version;
        Ok(config)
    }
}
