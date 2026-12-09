// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AccessibilityServiceInfo and its nested ResolveInfo Parcel fields.
use binder::binder_impl::{BorrowedParcel, Deserialize};
use native_binder_death::{failure::status_to_callback_failure, proxy};
use native_handler_runtime::CallbackFailure;
use crate::native_bundle_object::BundleReference;
use crate::native_text_utils::parcel::read_char_sequence;

type Result<T> = std::result::Result<T, CallbackFailure>;

const RESOLVE_INFO: &str = "android.content.pm.ResolveInfo";
const VERSIONED_PACKAGE: &str = "android.content.pm.VersionedPackage";
const COMPONENT_NAME: &str = "android.content.ComponentName";
const VALUE_INT_ARRAY: i32 = 18;

fn bad_info(message: &str) -> CallbackFailure {
    crate::native_throwable_sdk::illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn read<T: Deserialize>(data: &BorrowedParcel<'_>) -> Result<T> {
    data.read().map_err(|status| status_to_callback_failure(status.into()))
}

fn count(data: &BorrowedParcel<'_>) -> Result<usize> {
    let count: i32 = read(data)?;
    let remaining = data.get_data_size().saturating_sub(data.get_data_position());
    if count < -1 || count > remaining / 4 { return Err(bad_info("Invalid ResolveInfo array size")); }
    Ok(count.max(0) as usize)
}

fn read_ints(data: &BorrowedParcel<'_>, size: usize) -> Result<()> {
    for _ in 0..size { read::<i32>(data)?; }
    Ok(())
}

fn read_strings8(data: &BorrowedParcel<'_>, size: usize) -> Result<()> {
    for _ in 0..size { proxy::read_string8_original(data)?; }
    Ok(())
}

fn read_strings16(data: &BorrowedParcel<'_>, size: usize) -> Result<()> {
    for _ in 0..size { proxy::read_string16_original(data)?; }
    Ok(())
}

fn read_package_item(data: &BorrowedParcel<'_>) -> Result<()> {
    read_strings8(data, 2)?;
    read_ints(data, 1)?;
    read_char_sequence(data)?;
    read_ints(data, 2)?;
    BundleReference::read_nullable(data)?;
    read_ints(data, 2)
}

fn read_versioned_package(data: &BorrowedParcel<'_>) -> Result<()> {
    let Some(class) = proxy::read_string16_original(data)? else { return Ok(()); };
    if !class.iter().copied().eq(VERSIONED_PACKAGE.encode_utf16()) {
        return Err(bad_info("Invalid VersionedPackage class"));
    }
    read_strings8(data, 1)?;
    read::<i64>(data)?;
    Ok(())
}

fn read_libraries(data: &BorrowedParcel<'_>) -> Result<()> {
    let mut pending = vec![count(data)?];
    while let Some(items) = pending.last_mut() {
        if *items == 0 {
            pending.pop();
            if !pending.is_empty() { read_ints(data, 1)?; } // parent's isNative
            continue;
        }
        *items -= 1;
        if read::<i32>(data)? == 0 { continue; }
        read_strings8(data, 2)?;
        if read::<i32>(data)? != 0 { read_strings8(data, count(data)?)?; }
        read_strings8(data, 1)?;
        read::<i64>(data)?;
        read_ints(data, 1)?;
        read_versioned_package(data)?;
        for _ in 0..count(data)? {
            match read::<i32>(data)? {
                -1 => (), // Parcel.VAL_NULL
                4 => { // Parcel.VAL_PARCELABLE, length-prefixed
                    let length: i32 = read(data)?;
                    let start = data.get_data_position();
                    read_versioned_package(data)?;
                    if data.get_data_position() - start != length {
                        return Err(bad_info("Invalid dependent VersionedPackage length"));
                    }
                }
                _ => return Err(bad_info("Invalid shared-library dependent package")),
            }
        }
        pending.push(count(data)?);
    }
    Ok(())
}

fn read_application(data: &BorrowedParcel<'_>) -> Result<()> {
    // The Native service writer sends a complete ApplicationInfo for each ResolveInfo.
    if read::<i32>(data)? != 0 { return Err(bad_info("Invalid ApplicationInfo squashing offset")); }
    read_package_item(data)?;
    read_strings8(data, 4)?;
    read_ints(data, 7)?;
    if read::<i32>(data)? != 0 { read::<i64>(data)?; read::<i64>(data)?; }
    read_strings8(data, 4)?;
    for _ in 0..3 { read_strings8(data, count(data)?)?; }
    for _ in 0..count(data)? {
        read_ints(data, 1)?;
        if read::<i32>(data)? != VALUE_INT_ARRAY {
            return Err(bad_info("Invalid ApplicationInfo split dependency array"));
        }
        read_ints(data, count(data)?)?;
    }
    read_strings8(data, 3)?;
    read_ints(data, 1)?;
    read_strings8(data, 2)?;
    for _ in 0..2 { read_strings8(data, count(data)?)?; }
    read_strings8(data, 2)?;
    read_strings8(data, count(data)?)?;
    read_libraries(data)?;
    read_strings8(data, 3)?;
    read_ints(data, 3)?;
    read::<i64>(data)?;
    read_ints(data, 3)?;
    read_strings8(data, 2)?;
    read_ints(data, 8)?;
    read_strings8(data, 1)?;
    read_strings8(data, count(data)?)?;
    read_ints(data, 1)?;
    read_strings8(data, 2)?;
    read_ints(data, 4)?;
    read_strings8(data, 1)?;
    read_ints(data, 4)?;
    read::<i64>(data)?;
    read_strings16(data, count(data)? * 2)?;
    read_ints(data, 1)?;
    read_strings16(data, count(data)?)
}

/// Consume the package-owned ResolveInfo attached to an AccessibilityServiceInfo.
pub fn consume_resolve_info(data: &BorrowedParcel<'_>) -> Result<()> {
    let Some(class) = proxy::read_string16_original(data)? else { return Ok(()); };
    if !class.iter().copied().eq(RESOLVE_INFO.encode_utf16()) || read::<i32>(data)? != 2 {
        return Err(bad_info("AccessibilityServiceInfo requires a service ResolveInfo"));
    }
    read_package_item(data)?;
    read_application(data)?;
    read_strings8(data, 2)?;
    read_strings8(data, count(data)?)?;
    read_ints(data, 4)?;
    read_strings8(data, 1)?;
    read_ints(data, 2)?;
    if read::<i32>(data)? != 0 { return Err(bad_info("Unexpected accessibility service IntentFilter")); }
    read_ints(data, 5)?;
    read_char_sequence(data)?;
    read_ints(data, 1)?;
    read_strings8(data, 1)?;
    read_ints(data, 8)
}

/// Read the typed AccessibilityServiceInfo list and compare its original getId() values.
pub(super) fn contains_service_id(data: &BorrowedParcel<'_>, target: &[u16]) -> Result<bool> {
    let mut matched = false;
    for _ in 0..count(data)? {
        if read::<i32>(data)? != 1 { return Err(bad_info("Invalid AccessibilityServiceInfo entry")); }
        read_ints(data, 1)?;
        proxy::create_string16_array_classified(data)?;
        read_ints(data, 1)?;
        read::<i64>(data)?;
        read_ints(data, 4)?;
        if let Some(class) = proxy::read_string16_original(data)? {
            if !class.iter().copied().eq(COMPONENT_NAME.encode_utf16()) {
                return Err(bad_info("Invalid ComponentName class"));
            }
            let package = proxy::read_string16_original(data)?.ok_or_else(|| bad_info("Missing service package"))?;
            let class = proxy::read_string16_original(data)?.ok_or_else(|| bad_info("Missing service class"))?;
            let component = crate::native_intent::Utf16ComponentName::from_utf16(package, class);
            matched |= component.flatten_to_short_utf16() == target;
        }
        consume_resolve_info(data)?;
        read_strings16(data, 1)?;
        read_ints(data, 2)?;
        read_strings16(data, 1)?;
        read_ints(data, 3)?;
        read_strings16(data, 1)?;
        read_ints(data, 1)?;
        read_strings16(data, 1)?;
        read_ints(data, 2)?;
    }
    Ok(matched)
}
