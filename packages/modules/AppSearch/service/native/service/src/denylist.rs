// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/AppSearch/service/java/com/android/server/appsearch/Denylist.java
// Copyright (C) 2023 The Android Open Source Project

//! Original AppSearch Denylist tables; Uri owns all query decoding. Neither
//! SettingsProvider policy nor another service's authority moves here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::{native_array_map::ArrayMap, native_uri::Uri};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::Arc;

/// Actual immutable package/database/prefix API membership, after original parsing.
pub struct Denylist {
    packages: ArrayMap<Vec<u16>, Vec<i32>>,
    databases: ArrayMap<Vec<u16>, Vec<i32>>,
    prefixes: ArrayMap<Vec<u16>, Vec<i32>>,
}
impl Denylist {
    /// Original EMPTY_INSTANCE class value, not a per-caller absent-service result.
    pub fn empty() -> Arc<Self> {
        static EMPTY: OnceCell<Arc<Denylist>> = OnceCell::new();
        EMPTY.get_or_init(|| Arc::new(Self::new_fields())).clone()
    }
    fn new_fields() -> Self {
        Self {
            packages: ArrayMap::new(),
            databases: ArrayMap::new(),
            prefixes: ArrayMap::new(),
        }
    }
    /// Original semicolon entries and Uri query parser; unknown/malformed
    /// entries log and continue, without invalidating independent entries.
    pub fn new(text: &str) -> Result<Arc<Self>, CallbackFailure> {
        let mut value = Self::new_fields();
        for entry in split(&text.to_utf16_vec(), 0x3b) {
            let mut spelling = vec![0x3f];
            spelling.extend_from_slice(entry);
            let uri = Uri::parse(&spelling);
            let keys = uri.query_parameter_names()?;
            if keys.iter().any(|key| {
                !["pkg", "db", "apis"]
                    .iter()
                    .any(|known| known.encode_utf16().eq(key.iter().copied()))
            }) {
                log_entry("An unknown key(s) was found in this entry: ", entry)?;
                continue;
            }
            let package = uri.query_parameter(Some(&[0x70, 0x6b, 0x67]))?;
            let database = uri.query_parameter(Some(&[0x64, 0x62]))?;
            if package.is_none() && database.is_none() {
                log_entry(
                    "The parameters 'pkg' and 'db' were both missing for this entry: ",
                    entry,
                )?;
                continue;
            }
            if !keys.iter().any(|key| key == &[0x61, 0x70, 0x69, 0x73]) {
                log_entry("The parameter 'apis' was missing for this entry: ", entry)?;
                continue;
            }
            let apis = uri
                .query_parameter(Some(&[0x61, 0x70, 0x69, 0x73]))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut types = Vec::new();
            for name in split(&apis, 0x2c) {
                let kind = call_type(name);
                if kind != 0 {
                    add_type(&mut types, kind);
                }
            }
            if types.is_empty() {
                log_entry("There were no valid api types for this entry: ", entry)?;
                continue;
            }
            let (target, key) = match (package, database) {
                (Some(package), Some(database)) => {
                    (&mut value.prefixes, prefix(&package, &database))
                }
                (Some(package), None) => (&mut value.packages, package),
                (None, Some(database)) => (&mut value.databases, database),
                (None, None) => unreachable!("original missing pair handled before API parsing"),
            };
            if target.get(&key).is_none() {
                target.insert(key.clone(), Vec::new());
            }
            let resident = target
                .get_mut(&key)
                .expect("same original computeIfAbsent entry");
            for kind in types {
                add_type(resident, kind);
            }
        }
        Ok(Arc::new(value))
    }
    /// Original package-only denial check (initialize has no database).
    pub fn denied_package(&self, package: &[u16], kind: i32) -> bool {
        self.packages
            .get(package)
            .map_or(false, |set| set.contains(&kind))
    }
    /// Same original union of package, database and package/database prefix rules.
    pub fn denied_database(&self, package: &[u16], database: &[u16], kind: i32) -> bool {
        if self.denied_package(package, kind)
            || self
                .databases
                .get(database)
                .map_or(false, |set| set.contains(&kind))
        {
            return true;
        }
        if self.prefixes.is_empty() {
            return false;
        }
        self.prefixes
            .get(&prefix(package, database))
            .map_or(false, |set| set.contains(&kind))
    }
}
fn prefix(package: &[u16], database: &[u16]) -> Vec<u16> {
    let mut value = package.to_vec();
    value.push(0x24);
    value.extend_from_slice(database);
    value.push(0x2f);
    value
}
fn add_type(set: &mut Vec<i32>, kind: i32) {
    if let Err(index) = set.binary_search(&kind) {
        set.insert(index, kind);
    }
}
fn log_entry(message: &str, entry: &[u16]) -> Result<(), CallbackFailure> {
    let mut message: Vec<_> = message.to_utf16_vec();
    message.extend_from_slice(entry);
    native_log_output::error_nullable(
        0,
        Some(&"AppSearchDenylist".to_utf16_vec()),
        Some(&message),
    )
    .map(|_| ())
}
/// String.split's selected literal separators: remove trailing empties only,
/// retaining a special empty input and interior/leading empty entries.
pub(crate) fn split(value: &[u16], separator: u16) -> Vec<&[u16]> {
    let mut values: Vec<_> = value.split(|unit| *unit == separator).collect();
    if !value.is_empty() {
        while values.last().map_or(false, |entry| entry.is_empty()) {
            values.pop();
        }
    }
    values
}
/// Original CallStats name-to-code switch. This does not add any service API
/// implementation merely because its name can occur in a configuration string.
pub(crate) fn call_type(value: &[u16]) -> i32 {
    const NAMES: &[(&str, i32)] = &[
        ("initialize", 1),
        ("localSetSchema", 2),
        ("localPutDocuments", 3),
        ("localGetDocuments", 4),
        ("localRemoveByDocumentId", 5),
        ("localSearch", 9),
        ("flush", 11),
        ("globalSearch", 12),
        ("localRemoveBySearch", 13),
        ("globalGetDocuments", 15),
        ("globalGetSchema", 17),
        ("localGetSchema", 18),
        ("localGetNamespaces", 19),
        ("localGetNextPage", 20),
        ("invalidateNextPageToken", 21),
        ("localWriteSearchResultsToFile", 22),
        ("localPutDocumentsFromFile", 23),
        ("localSearchSuggestion", 24),
        ("globalReportUsage", 25),
        ("localReportUsage", 26),
        ("localGetStorageInfo", 27),
        ("globalRegisterObserverCallback", 28),
        ("globalUnregisterObserverCallback", 29),
        ("globalGetNextPage", 30),
    ];
    NAMES
        .iter()
        .find(|(name, _)| name.encode_utf16().eq(value.iter().copied()))
        .map_or(0, |(_, kind)| *kind)
}
