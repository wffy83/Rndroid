// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CallComposerLocationProvider startup. Its SQLite helper stays lazy:
//! neither constructing the Provider nor onCreate opens the locations database.
use native_application_abi::Reference;
use native_content_provider_client::ContentProvider;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{
    Database, DatabaseError, OpenHelper, OpenHelperCallbacks, WalMode,
};
use native_uri_client::UriMatcher;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex};

pub(crate) const CLASS: &str = "com.android.providers.contacts.CallComposerLocationProvider";
pub(crate) const SIMPLE_NAME: &str = "CallComposerLocationProvider";
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
static MATCHER: OnceCell<Result<UriMatcher, CallbackFailure>> = OnceCell::new();

fn matcher() -> Result<&'static UriMatcher, CallbackFailure> {
    MATCHER
        .get_or_init(|| {
            let mut matcher = UriMatcher::new(-1);
            let authority = units("call_composer_locations");
            matcher.add_uri(Some(&authority), Some(&[]), 1)?;
            matcher.add_uri(Some(&authority), Some(&units("/#")), 2)?;
            Ok(matcher)
        })
        .as_ref()
        .map_err(Clone::clone)
}

struct HelperCallbacks {
    context: Context,
}
impl OpenHelperCallbacks for HelperCallbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context
            .database_path(name)
            .map(|path| path.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        database.exec_sql(
            &units(concat!(
                "CREATE TABLE locations (",
                "_id INTEGER PRIMARY KEY AUTOINCREMENT, ",
                "latitude REAL, longitude REAL);"
            )),
            &[],
        )
    }
    fn on_upgrade(&self, _database: &Database, _old: i32, _new: i32) -> Result<(), DatabaseError> {
        // The original helper has always been v1; its onUpgrade body is empty.
        Ok(())
    }
}

pub(crate) struct CallComposerLocationProvider {
    base: ContentProvider,
    helper: Mutex<Option<Arc<OpenHelper>>>,
}
impl CallComposerLocationProvider {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        matcher()?;
        Ok(Self {
            base: ContentProvider::new()?,
            helper: Mutex::new(None),
        })
    }
    pub(crate) fn superclass(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn on_create(&self, source: &Reference) -> Result<bool, CallbackFailure> {
        let context = self
            .base
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = Context::from_borrowed(&context);
        let helper = OpenHelper::new_with_source(
            &units("call_composer_locations.db"),
            1,
            WalMode::Default,
            i64::MAX,
            HelperCallbacks { context },
            Some(source),
        )
        .map_err(DatabaseError::into_callback_failure)?;
        *self
            .helper
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(helper));
        Ok(true)
    }
}
