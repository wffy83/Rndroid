// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UUID.fromString and the two original Android-selected validation branches, in core-oj.

#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_long_client::ParseLongError;
use std::fmt::Write;

const ENABLE_STRICT_VALIDATION: i64 = 263_076_149;

fn number(error: ParseLongError) -> CallbackFailure {
    match error {
        ParseLongError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        ParseLongError::NumberFormat(message) =>
            native_throwable_sdk::number_format_message(Some(&message)),
    }
}

fn invalid(input: &[u16]) -> CallbackFailure {
    let mut message = Vec::new();
    if message.try_reserve_exact(21 + input.len()).is_err() {
        return native_throwable_sdk::out_of_memory_failure();
    }
    message.extend("Invalid UUID string: ".encode_utf16());
    message.extend_from_slice(input);
    native_throwable_sdk::illegal_argument_message(Some(&message))
}

/// The selected nonnull UUID.fromString().toString() value. Its SDK/Compatibility reads and
/// errors stay in the original libcore owners; no random UUID state or new ABI is introduced.
pub fn from_string(input: &[u16]) -> Result<String, CallbackFailure> {
    let strict = native_core_libart::native_vm_runtime_sdk_version::sdk_version() >= 34
        && native_compatibility_client::is_change_enabled(ENABLE_STRICT_VALIDATION);
    let (most, least) = if strict { java11(input)? } else { java8(input)? };
    let mut result = String::new();
    result.try_reserve_exact(36).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    write!(&mut result, "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", (most >> 32) as u32,
        (most >> 16) as u16, most as u16, (least >> 48) as u16,
        least & 0x0000_ffff_ffff_ffff).expect("reserved UUID String formatting");
    Ok(result)
}

fn java11(input: &[u16]) -> Result<(u64, u64), CallbackFailure> {
    if input.len() > 36 {
        return Err(native_throwable_sdk::illegal_argument_message(
            Some(&"UUID string too large".to_utf16_vec())));
    }
    let mut separators = [0; 4];
    let mut offset = 0;
    for separator in &mut separators {
        let Some(next) = input[offset..].iter().position(|unit| *unit == 45) else {
            return Err(invalid(input));
        };
        *separator = offset + next;
        offset = *separator + 1;
    }
    if input[offset..].contains(&45) { return Err(invalid(input)); }
    let parse = |begin, end| native_long_client::parse_uuid_range(input, begin, end, 16)
        .map(|value| value as u64).map_err(number);
    let mut most = parse(0, separators[0])? & 0xffff_ffff;
    most = (most << 16) | (parse(separators[0] + 1, separators[1])? & 0xffff);
    most = (most << 16) | (parse(separators[1] + 1, separators[2])? & 0xffff);
    let mut least = parse(separators[2] + 1, separators[3])? & 0xffff;
    least = (least << 48) | (parse(separators[3] + 1, input.len())? & 0x0000_ffff_ffff_ffff);
    Ok((most, least))
}

fn java8(input: &[u16]) -> Result<(u64, u64), CallbackFailure> {
    // String.split("-") is its one-character fast path: keep a leading positive-width empty
    // component, but remove every trailing empty component when the implicit limit is zero.
    let mut components: Vec<_> = input.split(|unit| *unit == 45).collect();
    while components.last().map_or(false, |part| part.is_empty()) { components.pop(); }
    if components.len() != 5 { return Err(invalid(input)); }
    let mut prefixed = Vec::new();
    prefixed.try_reserve_exact(5).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for part in components {
        let mut value = Vec::new();
        value.try_reserve_exact(2 + part.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        value.extend_from_slice(&[48, 120]);
        value.extend_from_slice(part);
        prefixed.push(value);
    }
    let parse = |index: usize| native_long_client::decode(&prefixed[index])
        .map(|value| value as u64).map_err(number);
    let mut most = parse(0)?;
    most = (most << 16) | parse(1)?;
    most = (most << 16) | parse(2)?;
    let least = (parse(3)? << 48) | parse(4)?;
    Ok((most, least))
}
