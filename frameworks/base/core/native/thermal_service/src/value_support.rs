// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Private support for the two original thermal value classes; no Parcel state.
pub(in crate::native_thermal_service_interface) fn invalid(message: Option<&str>) -> binder::Status {
    let units = message.map(|message| message.encode_utf16().collect::<Vec<_>>());
    native_binder_failure_sdk::callback_failure_with_status(
        native_throwable_sdk::illegal_argument_message(units.as_deref()),
        binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT, message),
    )
}
pub(in crate::native_thermal_service_interface) fn new_array<T>(size: i32) -> binder::Result<Vec<Option<T>>> {
    if size < 0 {
        return Err(native_binder_failure_sdk::callback_failure_to_status(
            native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
            )),
        ));
    }
    let mut values = Vec::new();
    values.try_reserve_exact(size as usize).map_err(|_| {
        native_binder_failure_sdk::callback_failure_to_status(
            native_throwable_sdk::out_of_memory_failure(),
        )
    })?;
    values.resize_with(size as usize, || None);
    Ok(values)
}
pub(in crate::native_thermal_service_interface) fn named_string(prefix: &str, name: &[u16], suffix: &str) -> binder::Result<Vec<u16>> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(
            prefix
                .len()
                .saturating_add(name.len())
                .saturating_add(suffix.len()),
        )
        .map_err(|_| {
            native_binder_failure_sdk::callback_failure_to_status(
                native_throwable_sdk::out_of_memory_failure(),
            )
        })?;
    result.extend(prefix.encode_utf16());
    result.extend_from_slice(name);
    result.extend(suffix.encode_utf16());
    Ok(result)
}
pub(in crate::native_thermal_service_interface) fn string_hash(name: &[u16]) -> i32 {
    name.iter().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
