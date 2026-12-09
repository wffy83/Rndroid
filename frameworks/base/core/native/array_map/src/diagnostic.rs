// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original append warning, using the same log/Native capture owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::element::Result;
pub(super) fn append_warning(hash: i32, previous: i32, index: i32) -> Result<()> {
    let message = [104u16, 101, 114, 101];
    let exception = unsafe {
        native_throwable_sdk::from_constructor(
            native_core_oj::native_throwable_sdk_owner::native_runtime_exception_sdk_new_message(
                message.as_ptr(),
                message.len(),
            ),
        )
    }?;
    let text = format!("New hash {hash} is before end of array hash {previous} at index {index}")
        .encode_utf16()
        .collect::<Vec<_>>();
    unsafe {
        crate::native_log_output::log_with_exception(
            5,
            Some(&[65, 114, 114, 97, 121, 77, 97, 112]),
            Some(&text),
            Some(exception.readout()),
        )?;
    }
    Ok(())
}
