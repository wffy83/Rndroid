// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Private reference-array allocation shared by the two original Parcelable Creators.
//! No Parcelable metadata, reflection, class cache or allocation state is added.
pub(in crate::native_os_primitives) fn new_array<T>(size: i32) -> binder::Result<Vec<Option<T>>> {
    if size < 0 {
        return Err(native_binder_failure_sdk::callback_failure_to_status(
            native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
            )),
        ));
    }
    let mut result = Vec::new();
    result.try_reserve_exact(size as usize).map_err(|_| {
        native_binder_failure_sdk::callback_failure_to_status(
            native_throwable_sdk::out_of_memory_failure(),
        )
    })?;
    result.resize_with(size as usize, || None);
    Ok(result)
}
