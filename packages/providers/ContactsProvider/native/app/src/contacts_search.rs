// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SearchIndexManager's real constructor and version-gated startup update.
//! A recovered version2 skips rebuilding only after the actual property query.
use super::contacts_database::ContactsDatabaseHelper;
use super::contacts_provider::{lock, required, ContactsProvider2};
use native_content_values_client::ContentValues;
use native_handler_runtime::CallbackFailure;
use native_regex_client::Pattern;
use native_sqlite_runtime_client::DatabaseError;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Weak};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
static TOKEN_SEPARATOR: OnceCell<Result<Pattern, CallbackFailure>> = OnceCell::new();
static VERBOSE: OnceCell<bool> = OnceCell::new();

struct IndexBuilder {
    _content: Vec<u16>,
    _name: Vec<u16>,
    _tokens: Vec<u16>,
    _element: Vec<u16>,
    _unique: Vec<Vec<u16>>,
    _cursor: Option<native_database_cursor_client::Cursor>,
}
pub(crate) struct SearchIndexManager {
    provider: Weak<ContactsProvider2>,
    helper: Arc<ContactsDatabaseHelper>,
    _builder: Mutex<Vec<u16>>,
    _index_builder: Mutex<IndexBuilder>,
    _values: ContentValues,
    _selection_args: Mutex<[Option<Vec<u16>>; 1]>,
}
impl SearchIndexManager {
    pub(crate) fn new(provider: &Arc<ContactsProvider2>) -> Result<Arc<Self>, CallbackFailure> {
        VERBOSE.get_or_init(|| native_log_output::is_loggable("ContactsFTS", 2));
        TOKEN_SEPARATOR
            .get_or_init(|| {
                Pattern::compile(Some(&units("[^\u{0080}-\u{ffff}\\p{Alnum}_]")))
                    .map_err(native_regex_client::MatchError::into_callback_failure)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let builder = Mutex::new(Vec::new());
        let index_builder = Mutex::new(IndexBuilder {
            _content: Vec::new(),
            _name: Vec::new(),
            _tokens: Vec::new(),
            _element: Vec::new(),
            _unique: Vec::new(),
            _cursor: None,
        });
        let values = ContentValues::new()?;
        let selection_args = Mutex::new([None]);
        let helper = provider.helper()?;
        Ok(Arc::new(Self {
            provider: Arc::downgrade(provider),
            helper,
            _builder: builder,
            _index_builder: index_builder,
            _values: values,
            _selection_args: selection_args,
        }))
    }
    fn version(&self) -> Result<i32, CallbackFailure> {
        let version = self
            .helper
            .property(Some(&units("search_index")), Some(&units("0")))?;
        native_integer_client::parse_int(version.as_deref())
    }
    fn update(&self, force: bool) -> Result<(), CallbackFailure> {
        if force {
            self.helper
                .set_property(Some(&units("search_index")), Some(&units("0")))?;
        } else if self.version()? == 2 {
            return Ok(());
        }
        let database = self
            .helper
            .writable()
            .map_err(DatabaseError::into_callback_failure)?;
        database
            .begin_transaction()
            .map_err(DatabaseError::into_callback_failure)?;
        let result: Result<(), CallbackFailure> = (|| {
            // Keep the second original version read inside the transaction.
            if self.version()? != 2 {
                let _provider = required(self.provider.upgrade())?;
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "Contacts search-index rebuild is not paired for this recovered startup",
                )));
            }
            Ok(())
        })();
        database
            .end_transaction()
            .map_err(DatabaseError::into_callback_failure)?;
        result
    }
}
pub(crate) fn update(
    provider: &Arc<ContactsProvider2>,
    force: bool,
) -> Result<(), CallbackFailure> {
    let search = required(lock(&provider.fields).search.clone())?;
    search.update(force)
}
