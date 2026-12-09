// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected SystemUI AndroidX FileProvider constructor and public attach override.
//! The strategy/cache remains in the one AndroidX owner. This concrete APP does not implement
//! ContextInitializer: its factory performs no SysUI injector call for this original class.
use native_androidx_core_file_provider_client::{
    FileProvider, FileProviderContext, PathsDocument, SourceFailure,
};
use native_content_provider_client::ContentProvider;
use native_content_provider_image_abi as image;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::path::PathBuf;

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}
fn file_failure(error: native_androidx_core_file_provider_client::ClientError) -> CallbackFailure {
    match error {
        native_androidx_core_file_provider_client::ClientError::Attach(error) =>
            error.failure().clone(),
        native_androidx_core_file_provider_client::ClientError::MissingLease =>
            boundary("NativeBoundary: FileProvider owner omitted its constructor/result lease"),
    }
}

/// Actual `androidx.core.content.FileProvider` selected from this product's SystemUI manifest.
/// Provider construction is not an Application.onCreate or an initializer cache publication.
pub struct SystemUIFileProvider {
    superclass: ContentProvider,
    file: FileProvider,
}
impl SystemUIFileProvider {
    /// Original default constructor: allocate the shared Framework superclass before subclass
    /// fields. There is no PM/resource/cache/Storage query until the real attach override.
    pub fn new() -> Result<Self, CallbackFailure> {
        let superclass = ContentProvider::new()?;
        let file = FileProvider::new().map_err(file_failure)?;
        Ok(Self { superclass, file })
    }

    /// Constructor-issued same Framework superclass, borrowed for the host adapter call.
    pub fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.superclass.as_reference()
    }

    /// Runs `super.attachInfo` first; only its once-only block selects onCreate. Security,
    /// cache retirement, second PM/XML lookup and path parsing then run on every override call.
    /// # Safety
    /// This exact same-cohort ActivityThread receipt, its Provider Context and LoadedApk/image
    /// code source remain live through the call. Only the host's exclusive Provider lifecycle
    /// borrow may mutate this instance. The superclass invocation never escapes this call.
    pub unsafe fn attach_info(&mut self, attachment: &image::Attachment)
        -> Result<(), CallbackFailure> {
        attachment.validate()?;
        let context = unsafe { attachment.context.as_ref() }
            .ok_or_else(|| boundary("NativeBoundary: FileProvider has no attached Context"))?;
        unsafe { attachment.code_source.as_ref() }
            .ok_or_else(|| boundary("NativeBoundary: FileProvider has no code source"))?;
        let on_create = unsafe { image::attach_superclass(attachment, self.superclass.as_reference(),
            &"FileProvider".encode_utf16().collect::<Vec<_>>()) }?;
        if on_create {
            // FileProvider.java's actual body is return true; the base ignores that result.
            let _created = self.file.on_create_during_super_attach();
        }
        let authority = unsafe { image::string(attachment.authority) }
            .map_err(|_| boundary("NativeBoundary: FileProvider authority is unpaired"))?;
        self.file.after_super_attach(attachment.exported, attachment.grant_uri_permissions,
            &authority, &mut FileContext(Context::from_borrowed(context))).map_err(file_failure)
    }
}

struct FileContext(Context);
fn source(operation: u32, error: native_context_sdk::Error) -> SourceFailure {
    SourceFailure::Original { operation, failure: error.into_callback_failure() }
}
impl FileProviderContext for FileContext {
    fn get_files_dir(&mut self) -> Result<Option<PathBuf>, SourceFailure> {
        self.0.files_directory().map_err(|error| source(2, error))?.map(|file|
            String::from_utf16(file.as_utf16()).map(PathBuf::from).map_err(|_|
                SourceFailure::Bridge("FileProvider files pathname cannot be represented by its existing Native owner"))).transpose()
    }
    fn resolve_paths_xml(&mut self, authority: &str, key: &str)
        -> Result<PathsDocument, SourceFailure> {
        let manager = self.0.package_manager().map_err(|error| source(2, error))?
            .ok_or_else(|| SourceFailure::Original { operation: 2,
                failure: native_throwable_sdk::null_pointer_failure() })?;
        let Some(info) = manager.resolve_content_provider(Some(authority), 128)
            .map_err(|error| source(3, error))? else { return Ok(PathsDocument::MissingProvider); };
        // Java evaluates the second getPackageManager before loadXmlMetaData even for null
        // metadata. Reuse that same attached Context's actual cached manager.
        let manager = self.0.package_manager().map_err(|error| source(4, error))?
            .ok_or_else(|| SourceFailure::Original { operation: 4,
                failure: native_throwable_sdk::null_pointer_failure() })?;
        Ok(match info.load_xml_metadata(&manager, key).map_err(|error| source(5, error))? {
            Some(parser) => PathsDocument::Parser(parser),
            None => PathsDocument::MissingXml,
        })
    }

    fn get_cache_dir(&mut self) -> Result<PathBuf, SourceFailure> {
        let file = self.0.cache_dir().map_err(|error| source(2, error))?;
        String::from_utf16(file.as_utf16()).map(PathBuf::from).map_err(|_|
            SourceFailure::Bridge("FileProvider cache pathname cannot be represented by its existing Native owner"))
    }
}
