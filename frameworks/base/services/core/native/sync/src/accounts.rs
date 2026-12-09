// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! accounts.xml's incremental parser. External account/provider lookups are lazy and
//! cached only for this one read, just like AccountAuthorityValidator.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use crate::sync_storage::{calculate_default_flex_time, EndPoint, PeriodicSync, owner::SyncStorageOwner};
use crate::native_account_state::{Account, AccountError};
use native_framework::native_bundle::{Bundle, SyncValue};
use native_framework::native_xml::{Element, Event, PullReader};
use android_binary_xml::AttributeValue;
use std::collections::BTreeMap;
use std::io;

/// Calls must use Context's real AccountManager and PackageManager. Bundle mutation is
/// an edge to the shared Bundle owner, including Account-owned Parcelable operations.
pub trait AccountRestoreSources: Send + Sync {
    /// AccountAuthorityValidator's constructor, reached after the first event below accounts.
    /// Captures AccountManager then PackageManager before any authority-specific query.
    fn validator(&self) -> Result<Box<dyn AccountAuthoritySources>, RestoreError>;
    /// Random(System.currentTimeMillis()).nextInt(86400), only for a stored zero offset.
    fn random_offset(&self) -> Result<i32, RestoreError>;
    /// Original SNET EventLog entry, with tag 0x534e4554 and UID -1.
    fn security_event(&self, issue: &str, detail: &str) -> Result<(), RestoreError>;
    /// Applies one Bundle.put operation without erasing earlier entries or Account values.
    fn put_bundle_extra(&self, bundle: &mut Bundle, name: Option<String>, value: SyncValue<Account>)
        -> Result<(), RestoreError>;
}

/// The two exact Context manager references captured by one AccountAuthorityValidator.
pub trait AccountAuthoritySources: Send + Sync {
    /// AccountManager.getAccountsAsUser at the original validator's first access per user.
    fn accounts_as_user(&self, user_id: i32) -> Result<Vec<Account>, RestoreError>;
    /// PackageManager.resolveContentProviderAsUser with both direct-boot match bits.
    fn authority_exists(&self, authority: &str, user_id: i32) -> Result<bool, RestoreError>;
}

#[derive(Debug)]
/// Retained restoration failure; only the XML/I/O variant enters the accounts-file catch.
pub enum RestoreError {
    /// Only XML syntax/I/O is caught by readAccountInfoLocked. An owner failure is not XML.
    Xml(io::Error),
    /// Account constructor validation remains an unchecked owner error.
    Account(AccountError),
    /// Original Account, Package, EventLog or shared scalar/Bundle failure.
    Owner(Box<dyn std::error::Error + Send + Sync>),
}
impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Xml(e) => e.fmt(f), Self::Account(e) => e.fmt(f), Self::Owner(e) => e.fmt(f) }
    }
}
impl std::error::Error for RestoreError {}
impl From<io::Error> for RestoreError { fn from(e: io::Error) -> Self { Self::Xml(e) } }
impl From<AccountError> for RestoreError { fn from(e: AccountError) -> Self { Self::Account(e) } }

struct Validator {
    sources: Box<dyn AccountAuthoritySources>,
    accounts: BTreeMap<i32, Vec<Account>>,
    providers: BTreeMap<(i32, Option<String>), bool>,
}
impl Validator {
    fn valid(&mut self, target: &EndPoint) -> Result<bool, RestoreError> {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.accounts.entry(target.user_id) {
            let accounts = self.sources.accounts_as_user(target.user_id)?;
            entry.insert(accounts);
        }
        if !self.accounts[&target.user_id].contains(&target.account) { return Ok(false); }
        let key = (target.user_id, target.provider.clone());
        if let Some(exists) = self.providers.get(&key) { return Ok(*exists); }
        let exists = self.sources.authority_exists(crate::sync_storage::paired_string_argument(
            target.provider.as_deref(), "AccountAuthorityValidator.resolveContentProviderAsUser")
            .map_err(|error| RestoreError::Owner(Box::new(error)))?, target.user_id)?;
        self.providers.insert(key, exists);
        Ok(exists)
    }
}

impl SyncStorageOwner {
    /// Parse the original stream incrementally. The caller owns the enclosing
    /// open/parser catch and highest-ID/close finally, then any rename migration.
    pub(in crate::sync_storage) fn read_account_info_locked(&self, reader: &mut impl PullReader<Element = Element>,
        sources: &dyn AccountRestoreSources, highest: &mut i32) -> Result<bool, RestoreError> {
        let root = loop {
            match reader.next_event()? {
                Event::Start(element) => break element,
                Event::EndDocument => {
                    native_framework::native_log_output::info_record(
                        native_framework::native_log_output::SYSTEM, "SyncManager", "No initial accounts");
                    return Ok(false);
                }
                _ => {}
            }
        };
        if root.name != "accounts" { return Ok(true); }
        let listen = root.boolean("listen-for-tickles", true);
        let version = root.integer("version", 0);
        {
            let mut state = self.state();
            if version < 3 { state.grant_sync_adapters_account_access = true; }
            state.next_authority_id = state.next_authority_id.max(root.integer("nextAuthorityId", 0));
            state.sync_random_offset = root.integer("offsetInSeconds", 0);
        }
        let needs_offset = self.state().sync_random_offset == 0;
        if needs_offset {
            let offset = sources.random_offset()?;
            self.state().sync_random_offset = offset;
        }
        self.state().master_sync_automatically.insert(0, listen);
        let mut event = reader.next_event()?;
        let mut validator = Validator { sources: sources.validator()?, accounts: BTreeMap::new(), providers: BTreeMap::new() };
        let mut authority = None;
        let mut periodic = None;
        loop {
            match event {
                Event::EndDocument => return Ok(true),
                Event::Start(element) => match element.depth {
                    2 if element.name == "authority" => {
                        authority = self.parse_authority(&element, version, &mut validator, sources)?;
                        periodic = None;
                        if let Some(id) = authority { *highest = (*highest).max(id); }
                        else { sources.security_event("26513719", "Malformed authority")?; }
                    }
                    2 if element.name == "listenForTickles" => {
                        if integer(&element, "user").is_err() {
                            log::error!(target: "SyncManager", "error parsing the user for listen-for-tickles");
                        }
                        // Android 14 reads the attribute but does not assign it to userId.
                        self.state().master_sync_automatically.insert(0, element.boolean("enabled", true));
                    }
                    3 if element.name == "periodicSync" && authority.is_some() => {
                        periodic = self.parse_periodic(&element, authority.unwrap());
                    }
                    4 if element.name == "extra" && periodic.is_some() => {
                        let (id, index) = periodic.unwrap();
                        if let Some(value) = parse_extra(&element)? {
                            let mut extras = self.state().authorities[&id].periodic_syncs[index].extras.clone();
                            sources.put_bundle_extra(&mut extras, element.string("name"), value)?;
                            let old = std::mem::replace(&mut self.state().authorities.get_mut(&id).unwrap()
                                .periodic_syncs[index].extras, extras);
                            drop(old);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
            event = reader.next_event()?;
        }
    }

    fn parse_authority(&self, element: &Element, version: i32,
        validator: &mut Validator, sources: &dyn AccountRestoreSources) -> Result<Option<i32>, RestoreError> {
        let id = match integer(element, "id") {
            Ok(id) if id >= 0 => id,
            Ok(_) => return Ok(None),
            Err(_) => {
                log::error!(target: "SyncManager", "error parsing the id of the authority");
                return Ok(None);
            }
        };
        let provider = element.string("authority");
        let enabled = element.boolean("enabled", true);
        let mut syncable = element.string("syncable");
        let account_name = element.string("account");
        let mut account_type = element.string("type");
        let user_id = element.integer("user", 0);
        if account_type.is_none() && element.string("package").is_none() {
            account_type = Some("com.google".into());
            syncable = Some("-1".into());
        }
        let mut selected = self.state().authorities.contains_key(&id).then_some(id);
        if selected.is_none() {
            if let (Some(name), Some(provider)) = (account_name, provider) {
                // A null type reaches Account's IllegalArgumentException, not the XML catch.
                let account = Account::new(name, account_type.unwrap_or_default())
                    .map_err(AccountError::from)?;
                let target = EndPoint { account, provider: Some(provider), user_id };
                if validator.valid(&target)? {
                    let (selected_id, removed) = {
                        let mut state = self.state();
                        let selected_id = state.get_or_create_authority(target, id);
                        let removed = if version > 0 {
                            std::mem::take(&mut state.authorities.get_mut(&selected_id).unwrap().periodic_syncs)
                        } else { Vec::new() };
                        (selected_id, removed)
                    };
                    drop(removed);
                    selected = Some(selected_id);
                } else {
                    sources.security_event("35028827", &format!(
                        "account:Account {{name={}, type={}}} provider:{} user:{}",
                        target.account.name, target.account.account_type,
                        target.provider.as_deref().unwrap_or("null"), user_id))?;
                }
            }
        }
        if let Some(id) = selected {
            let mut state = self.state();
            let authority = state.authorities.get_mut(&id).unwrap();
            authority.enabled = enabled;
            authority.syncable = syncable.as_deref().map_or(-1, |value| AttributeValue::String(value.to_owned()).as_i32()
                .unwrap_or_else(|| if value == "unknown" { -1 } else { i32::from(value.eq_ignore_ascii_case("true")) }));
        } else {
            log::warn!(target: "SyncManager", "Failure adding authority: enabled={enabled} syncable={syncable:?}");
        }
        Ok(selected)
    }

    fn parse_periodic(&self, element: &Element, id: i32) -> Option<(i32, usize)> {
        let period = match long(element, "period") {
            Ok(period) => period,
            Err(_) => {
                log::error!(target: "SyncManager", "error parsing the period of a periodic sync");
                return None;
            }
        };
        let flex = long(element, "flex").unwrap_or_else(|_| {
            let flex = calculate_default_flex_time(period);
            log::error!(target: "SyncManager", "Error formatting value parsed for periodic sync flex, using default: {flex}");
            flex
        });
        let extras = Bundle::empty();
        let mut state = self.state();
        let syncs = &mut state.authorities.get_mut(&id).unwrap().periodic_syncs;
        syncs.push(PeriodicSync { extras, period, flex });
        Some((id, syncs.len() - 1))
    }

    pub(super) fn migrate_renamed_authorities(&self) -> Result<(), RestoreError> {
        // SparseArray iteration is ascending ID; additions happen during the first loop
        // and removals only after it. Existing destination settings always win.
        let originals: Vec<_> = self.state().authorities.values().cloned().collect();
        let mut remove = Vec::new();
        for authority in originals {
            let replacement = match authority.target.provider.as_deref() {
                Some("contacts") => "com.android.contacts",
                Some("calendar") => "com.android.calendar",
                _ => continue,
            };
            remove.push(authority.ident);
            if !authority.enabled { continue; }
            let target = EndPoint { provider: Some(replacement.into()), ..authority.target };
            let absent = self.state().authority_for_target(&target).is_none();
            if absent {
                let id = self.get_or_create_locked(&target, false).map_err(RestoreError::Owner)?;
                // createAuthorityLocked forces doWrite when it allocates an ID, even
                // though migration passed false. This write sees enabled=false and
                // both old and new authorities; do not postpone it until after cleanup.
                self.state().authorities.get_mut(&id).unwrap().enabled = true;
            }
        }
        for id in remove {
            if let Some(target) = self.state().authorities.get(&id).map(|authority| authority.target.clone()) {
                self.state().unindex_authority(&target);
            }
            let removed = self.state().authorities.remove(&id);
            drop(removed);
        }
        Ok(())
    }
}

fn invalid(name: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("invalid/missing attribute {name}"))
}
fn integer(element: &Element, name: &str) -> io::Result<i32> {
    element.attributes.iter().find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32()).ok_or_else(|| invalid(name))
}
fn long(element: &Element, name: &str) -> io::Result<i64> {
    element.attributes.iter().find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i64()).ok_or_else(|| invalid(name))
}
fn parse_extra(element: &Element) -> Result<Option<SyncValue<Account>>, RestoreError> {
    let kind = element.string("type");
    if kind.as_deref() == Some("double") {
        return match element.double("value1") {
            Ok(value) => Ok(Some(SyncValue::Double(value))),
            Err(error) => {
                log::error!(target: "SyncManager", "error parsing bundle value: {error}");
                Ok(None)
            }
        };
    }
    if kind.as_deref() == Some("float") {
        let value = element.attributes.iter().find(|a| a.name == "value1").map(|a| &a.value);
        let parsed = match (kind.as_deref(), value) {
            (Some("float"), Some(AttributeValue::Float(value))) => Ok(SyncValue::Float(*value)),
            (Some("float"), Some(AttributeValue::String(value))) => native_float_client::parse(value)
                .map(SyncValue::Float).map_err(|error| RestoreError::Xml(io::Error::new(io::ErrorKind::InvalidData, error))),
            _ => Err(RestoreError::Xml(invalid("value1"))),
        };
        return match parsed {
            Ok(value) => Ok(Some(value)),
            Err(RestoreError::Xml(error)) => {
                log::error!(target: "SyncManager", "error parsing bundle value: {error}");
                Ok(None)
            }
            Err(error) => Err(error),
        };
    }
    let result: io::Result<Option<SyncValue<Account>>> = (|| Ok(match element.string("type").as_deref() {
        Some("long") => Some(SyncValue::Long(long(element, "value1")?)),
        Some("integer") => Some(SyncValue::Integer(integer(element, "value1")?)),
        Some("boolean") => Some(SyncValue::Boolean(element.optional_boolean("value1").ok_or_else(|| invalid("value1"))?)),
        Some("string") => Some(element.string("value1").map_or(SyncValue::Null, SyncValue::String)),
        _ => None,
    }))();
    if element.string("type").as_deref() == Some("account") {
        return Ok(Some(SyncValue::Account(Account::new(
            element.string("value1").unwrap_or_default(), element.string("value2").unwrap_or_default())
            .map_err(AccountError::from)?)));
    }
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            log::error!(target: "SyncManager", "error parsing bundle value: {error}");
            Ok(None)
        }
    }
}
