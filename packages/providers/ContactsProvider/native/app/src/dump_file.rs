// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DumpFileProvider's original class initialization and no-I/O onCreate.
use native_content_provider_client::ContentProvider;
use native_handler_runtime::CallbackFailure;
use native_uri_client::Uri;
use once_cell::sync::OnceCell;

pub(crate) const CLASS: &str = "com.android.providers.contacts.debug.DumpFileProvider";
pub(crate) const SIMPLE_NAME: &str = "DumpFileProvider";
static AUTHORITY_URI: OnceCell<Result<Uri, CallbackFailure>> = OnceCell::new();

pub(crate) struct DumpFileProvider {
    base: ContentProvider,
}
impl DumpFileProvider {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        // Original static AUTHORITY_URI is initialized before the constructor.
        AUTHORITY_URI
            .get_or_init(|| {
                Uri::parse(Some(
                    &"content://com.android.contacts.dumpfile"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })
            .as_ref()
            .map_err(Clone::clone)?;
        Ok(Self {
            base: ContentProvider::new()?,
        })
    }
    pub(crate) fn superclass(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn on_create(&self) -> bool {
        true
    }
}
