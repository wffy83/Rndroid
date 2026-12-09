// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original PlatformProperties static-library projections used by this APP.
//! Property storage/read failures remain in SystemProperties. These optional
//! parsers follow system/tools/sysprop/JavaGen.cpp, not getBoolean's wider set.
use native_handler_runtime::CallbackFailure;

fn boolean(key: &str) -> Result<Option<bool>, CallbackFailure> {
    let value = native_system_properties_read_sdk::get(key)?;
    // Locale.US lowercasing can match these ASCII-only words only through their
    // ASCII case variants; no trim and no yes/on/y aliases are admitted.
    Ok(if value == "1" || value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value == "0" || value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    })
}
fn integer(key: &str) -> Result<Option<i32>, CallbackFailure> {
    let value = native_system_properties_read_sdk::get(key)?;
    match native_integer_client::parse_int(Some(&value.encode_utf16().collect::<Vec<_>>())) {
        Ok(value) => Ok(Some(value)),
        Err(original)
            if native_throwable_sdk::has_catch_membership(
                &original,
                native_throwable_sdk::CatchMembership::NumberFormat,
            ) =>
        {
            Ok(None)
        }
        Err(original) => Err(original),
    }
}
pub(crate) fn aggregate_contacts() -> Result<Option<bool>, CallbackFailure> {
    boolean("sync.contacts.aggregate")
}
pub(crate) fn keep_stale_account_data() -> Result<Option<bool>, CallbackFailure> {
    boolean("debug.contacts.ksad")
}
pub(crate) fn debug_scan_all_packages() -> Result<Option<bool>, CallbackFailure> {
    boolean("debug.cp2.scan_all_packages")
}
pub(crate) fn thumbnail_size() -> Result<Option<i32>, CallbackFailure> {
    integer("contacts.thumbnail_size")
}
pub(crate) fn display_photo_size() -> Result<Option<i32>, CallbackFailure> {
    integer("contacts.display_photo_size")
}
