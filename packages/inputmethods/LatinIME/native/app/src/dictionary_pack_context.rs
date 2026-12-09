// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DictionaryPack's actual constructor-selected Context. This is also used by
//! DictionaryService helpers; it never substitutes LatinIME's Service Context
//! for ContentProvider.getContext or moves a Framework Context into the APP.
use native_application_abi::{Reference, SharedReference};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;

#[derive(Clone)]
pub(crate) struct DictionaryPackContext {
    pub(crate) context: Context,
    // The receipt's actual Application code root. Shared callback owners retain
    // a separate resident copy until APP invocation/release returns.
    pub(crate) application: SharedReference,
}
impl DictionaryPackContext {
    pub(crate) fn from_receipt(context: &native_application_abi::Context,
        application: &Reference) -> Self {
        Self {
            context: Context::from_borrowed(context),
            application: unsafe { SharedReference::from_owned(application.clone()) },
        }
    }
    pub(crate) fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
        // Context.getDatabasePath returns the original File. OpenHelper then
        // reads exactly File.getPath; no normalization or APP-side path join.
        self.context.database_path(name)
            .map(|file| file.as_utf16().to_vec())
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    pub(crate) fn file_stream_path(&self, name: Option<&[u16]>)
        -> Result<native_file_path_client::FilePath, CallbackFailure> {
        self.context.file_stream_path(name).map_err(native_context_sdk::Error::into_callback_failure)
    }
    // Original UpdateHandler download/provisioning and dictionary settings UI
    // consumers use MODE_PRIVATE; those positive branches remain unpaired.
    #[allow(dead_code)]
    pub(crate) fn common_preferences(&self)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        // CommonPreferences.getCommonPreferences uses MODE_PRIVATE (0), unlike
        // BinaryDictionaryGetter's MODE_MULTI_PROCESS reader of the same name.
        self.context.shared_preferences(&"LatinImeDictPrefs".encode_utf16().collect::<Vec<_>>(), 0)
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    pub(crate) fn resource_string(&self, id: u32) -> Result<Vec<u16>, CallbackFailure> {
        self.context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .string(id).map(|value| value.encode_utf16().collect())
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
}
