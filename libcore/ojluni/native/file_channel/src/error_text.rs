// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original FileChannel/AbstractInterruptibleChannel errors, not ICU-local labels.
use super::*;
use native_throwable_text_abi as text;
/// # Safety
/// code/failure are one unchanged size/map outcome, borrowed through this call.
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_error_text(code: i32, failure: *const Failure) -> text::TextResult {
    let class = match code {
        1 | 11 => "java.io.IOException",
        2 => "java.nio.channels.ClosedChannelException",
        3 => "java.nio.channels.ClosedByInterruptException",
        4 => "java.nio.channels.AsynchronousCloseException",
        _ => return text::TextResult::failed(1),
    };
    if matches!(code, 1 | 11) {
        let failure = &*failure;
        text::native_throwable_text_described(class.as_ptr(), class.len(), failure.payload.cast_const(),
            failure.describe.expect("original IOException message"))
    } else {
        text::native_throwable_text_utf16(class.as_ptr(), class.len(), std::ptr::null(), 0, false)
    }
}
