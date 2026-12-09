// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Arrays.toString(Object[]) for its original String/null array consumer.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original Arrays.toString for a String array, preserving UTF-16 and null elements.
/// StringBuilder, its allocation errors and the original shared String owner remain in Core.
pub fn string_array_to_string(values: Option<&[Option<Vec<u16>>]>)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let length = values.map(<[Option<Vec<u16>>]>::len);
    let values = values.unwrap_or(&[]);
    super::array_format::format_array(length, |index, write|
        write(values[index].as_deref().unwrap_or(&[110, 117, 108, 108])))
}
