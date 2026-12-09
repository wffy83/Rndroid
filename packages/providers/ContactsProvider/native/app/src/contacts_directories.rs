// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactDirectoryManager startup scan. The scan-complete flag never bypasses
//! original resource validation or the actual PackageManager metadata query.
use super::contacts_provider::{lock, required, ContactDirectoryManager, ContactsProvider2};
use native_content_values_client::ContentValues;
use native_database_cursor_client::CursorError;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::DatabaseError;
use std::sync::{atomic::Ordering, Arc};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn info(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::info_nullable(
        native_log_output::MAIN,
        Some(&units("ContactDirectoryManager")),
        Some(&units(message)),
    )?;
    Ok(())
}
fn hash(value: &str) -> u32 {
    let hash = value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    }) as u32;
    hash ^ (hash >> 16)
}
fn packages(manager: &ContactDirectoryManager) -> Result<Vec<String>, CallbackFailure> {
    let providers = required(manager.package_manager.as_ref())?
        .query_content_providers(None, 0, 0, Some("android.content.ContactDirectory"))
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    let mut result = Vec::new();
    let mut capacity = 16;
    for provider in providers {
        let package = provider.package_name();
        if !result.contains(&package) {
            result.push(package);
        }
        if result.len() > capacity * 3 / 4 {
            capacity *= 2;
        }
    }
    result.sort_by_key(|value| hash(value) as usize & (capacity - 1));
    Ok(result)
}
fn resource_name(
    manager: &ContactDirectoryManager,
    package: Option<&[u16]>,
    id: i32,
) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let package = required(package)?;
    let package = String::from_utf16_lossy(package);
    let resources =
        match required(manager.package_manager.as_ref())?.resources_for_application(&package) {
            Err(error) if error.is_name_not_found() => return Ok(None),
            result => result.map_err(native_context_sdk::Error::into_callback_failure)?,
        };
    match resources.resource_name(id as u32) {
        Ok(name) => Ok(Some(units(&name))),
        Err(error) => {
            let original = error.into_callback_failure();
            if native_throwable_sdk::has_catch_membership(
                &original,
                native_throwable_sdk::CatchMembership::ResourcesNotFound,
            ) {
                Ok(None)
            } else {
                Err(original)
            }
        }
    }
}
fn valid_resources(
    provider: &Arc<ContactsProvider2>,
    manager: &ContactDirectoryManager,
) -> Result<bool, CallbackFailure> {
    let cursor = provider
        .helper()?
        .readable()
        .map_err(DatabaseError::into_callback_failure)?
        .raw_query(
            &units("SELECT DISTINCT typeResourceId,packageName,typeResourceName FROM directories"),
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let result = (|| {
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            let id = cursor.int(0).map_err(CursorError::into_callback_failure)?;
            if id == 0 {
                continue;
            }
            let package = cursor
                .string(1)
                .map_err(CursorError::into_callback_failure)?;
            let stored = cursor
                .string(2)
                .map_err(CursorError::into_callback_failure)?;
            if stored != resource_name(manager, package.as_deref(), id)? {
                return Ok(false);
            }
        }
        Ok(true)
    })();
    cursor.close().map_err(CursorError::into_callback_failure)?;
    result
}
fn needed(
    provider: &Arc<ContactsProvider2>,
    manager: &ContactDirectoryManager,
) -> Result<bool, CallbackFailure> {
    if super::contacts_properties::debug_scan_all_packages()?.unwrap_or(false) {
        native_log_output::warning_nullable(
            native_log_output::MAIN,
            Some(&units("ContactDirectoryManager")),
            Some(&units("debug.cp2.scan_all_packages set to 1.")),
        )?;
        return Ok(true);
    }
    if provider
        .helper()?
        .property(Some(&units("directoryScanComplete")), Some(&units("0")))?
        .as_deref()
        != Some(&[49])
    {
        return Ok(true);
    }
    let current = packages(manager)?.join(",");
    let known = provider
        .helper()?
        .property(Some(&units("knownDirectoryPackages")), Some(&[]))?;
    if Some(units(&current)).as_ref() != known.as_ref() {
        info("Directory provider packages have changed.")?;
        return Ok(true);
    }
    Ok(false)
}
pub(crate) fn scan(
    provider: &Arc<ContactsProvider2>,
    mut rescan: bool,
) -> Result<(), CallbackFailure> {
    let manager = required(lock(&provider.fields).directory_manager.clone())?;
    if !valid_resources(provider, &manager)? {
        rescan = true;
        info("!areTypeResourceIdsValid.")?;
    }
    if rescan {
        provider.helper()?.force_directory_rescan()?;
    }
    if !needed(provider, &manager)? {
        return Ok(());
    }
    let start = native_system_clock_client::elapsed_realtime();
    manager.force_updated.store(false, Ordering::SeqCst);
    let count = scan_all(provider, &manager)?;
    provider
        .helper()?
        .set_property(Some(&units("directoryScanComplete")), Some(&units("1")))?;
    let end = native_system_clock_client::elapsed_realtime();
    info(&format!(
        "Discovered {count} contact directories in {}ms",
        end.wrapping_sub(start)
    ))?;
    super::contacts_status::notify_contacts(provider, false)?;
    if manager.force_updated.load(Ordering::SeqCst) {
        manager.force_updated.store(false, Ordering::SeqCst);
        provider.schedule(12, None)?;
    }
    Ok(())
}
fn scan_all(
    provider: &Arc<ContactsProvider2>,
    manager: &ContactDirectoryManager,
) -> Result<i32, CallbackFailure> {
    let database = provider
        .helper()?
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    for (id, resource) in [
        (0, super::resource_ids::app::DEFAULT_DIRECTORY),
        (1, super::resource_ids::app::LOCAL_INVISIBLE_DIRECTORY),
    ] {
        let values = ContentValues::new()?;
        values.put_long(Some(&units("_id")), Some(id))?;
        let package = manager.context.package_name();
        values.put_string(Some(&units("packageName")), Some(&units(&package)))?;
        values.put_string(
            Some(&units("authority")),
            Some(&units("com.android.contacts")),
        )?;
        values.put_long(Some(&units("typeResourceId")), Some(i64::from(resource)))?;
        let resources =
            required(manager.context.context_resources().map_err(
                native_system_resources_client::ResourceReadError::into_callback_failure,
            )?)?;
        let name = resources
            .resource_name(resource)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        values.put_string(Some(&units("typeResourceName")), Some(&units(&name)))?;
        values.put_long(Some(&units("exportSupport")), Some(0))?;
        values.put_long(Some(&units("shortcutSupport")), Some(2))?;
        values.put_long(Some(&units("photoSupport")), Some(3))?;
        database
            .replace(&units("directories"), None, &values)
            .map_err(DatabaseError::into_callback_failure)?;
    }
    let providers = packages(manager)?;
    for package in &providers {
        if manager.context.package_name() == *package {
            native_log_output::warning_nullable(
                native_log_output::MAIN,
                Some(&units("ContactDirectoryManager")),
                Some(&units("  skipping self")),
            )?;
            continue;
        }
        // Real metadata-selected external Directory providers require their
        // own PackageInfo/query protocol, not an empty substitute or authority
        // filter. No such business provider is manufactured for this batch.
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Contacts discovered an external directory-provider scan that is not paired",
        )));
    }
    let deleted = database
        .delete(
            &units("directories"),
            Some(&units("NOT (_id=? OR _id=?)")),
            &[Some(&[48]), Some(&[49])],
        )
        .map_err(DatabaseError::into_callback_failure)?;
    provider.helper()?.set_property(
        Some(&units("knownDirectoryPackages")),
        Some(&units(&providers.join(","))),
    )?;
    info(&format!(
        "deleted {deleted} stale rows which don't have any relevant directory"
    ))?;
    Ok(0)
}
