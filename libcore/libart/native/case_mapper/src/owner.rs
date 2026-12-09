// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original java.lang.CaseMapper. Tables and the EL_UPPER thread-local stay in
//! this owner; Character and the mature ICU algorithm keep their original owners.
#![allow(missing_docs)]

#[cfg(not(native_core_libart_image))]
extern crate self as native_case_mapper;

mod tables;
#[cfg(native_core_case_mapper)]
pub mod lower;
#[cfg(not(native_framework_libcore))]
use crate::native_case_mapper_abi::View;
use crate::native_character_client::upper_char;
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
use std::ptr;
#[repr(C)]
struct NativeMapped {
    value: *mut c_void,
    units: *const u16,
    length: i32,
    error: i32,
    same: u8,
}
extern "C" {
    fn native_case_mapper_upper_english(input: *const u16, length: i32) -> NativeMapped;
    fn native_case_mapper_destroy(value: *mut c_void);
}
pub(crate) struct Mapped {
    error: i32,
    native_error: i32,
    output: Option<Vec<u16>>,
}
impl Mapped {
    fn success(output: Option<Vec<u16>>) -> Self {
        Self {
            error: 0,
            native_error: 0,
            output,
        }
    }
    fn allocation() -> Self {
        Self {
            error: 1,
            native_error: 0,
            output: None,
        }
    }
}
fn upper_index(ch: u16) -> Option<usize> {
    match ch {
        0xdf => Some(0),
        0x149 => Some(1),
        0x1f0 => Some(2),
        0x390 => Some(3),
        0x3b0 => Some(4),
        0x587 => Some(5),
        0x1e96..=0x1e9a => Some(6 + usize::from(ch - 0x1e96)),
        0x1f50..=0x1ffc => {
            let i = tables::UPPER_VALUES_2[usize::from(ch - 0x1f50)];
            if i == 0 {
                None
            } else {
                Some(usize::from(i))
            }
        }
        0xfb00..=0xfb06 => Some(90 + usize::from(ch - 0xfb00)),
        0xfb13..=0xfb17 => Some(97 + usize::from(ch - 0xfb13)),
        _ => None,
    }
}
fn grow(output: &mut Vec<u16>, size: usize) -> Result<(), ()> {
    output
        .try_reserve_exact(size - output.len())
        .map_err(|_| ())?;
    output.resize(size, 0);
    Ok(())
}
unsafe fn fallback(input: &[u16]) -> Mapped {
    let native = native_case_mapper_upper_english(input.as_ptr(), input.len() as i32);
    if native.error != 0 {
        return Mapped {
            error: 2,
            native_error: native.error,
            output: None,
        };
    }
    if native.same != 0 {
        return Mapped::success(None);
    }
    let mut output = Vec::new();
    if output.try_reserve_exact(native.length as usize).is_err() {
        native_case_mapper_destroy(native.value);
        return Mapped::allocation();
    }
    if native.length > 0 {
        output.extend_from_slice(std::slice::from_raw_parts(
            native.units,
            native.length as usize,
        ));
    }
    native_case_mapper_destroy(native.value);
    Mapped::success(Some(output))
}
unsafe fn upper_with_fallback<E>(input: &[u16], on_high: impl FnOnce(&[u16]) -> Result<Mapped, E>)
    -> Result<Mapped, E> {
    let count = input.len();
    let mut output: Option<Vec<u16>> = None;
    let mut i = 0;
    for (o, &ch) in input.iter().enumerate() {
        if (0xd800..=0xdbff).contains(&ch) {
            return on_high(input);
        }
        if let Some(index) = upper_index(ch) {
            let target = index * 3;
            let val3 = tables::UPPER_VALUES[target + 2];
            if output.is_none() {
                let mut buffer = Vec::new();
                if grow(&mut buffer, count + count / 6 + 2).is_err() {
                    return Ok(Mapped::allocation());
                }
                i = o;
                buffer[..i].copy_from_slice(&input[..i]);
                output = Some(buffer);
            } else if i + if val3 == 0 { 1 } else { 2 } >= output.as_ref().unwrap().len() {
                let buffer = output.as_mut().unwrap();
                let size = buffer.len() + count / 6 + 3;
                if grow(buffer, size).is_err() {
                    return Ok(Mapped::allocation());
                }
            }
            let buffer = output.as_mut().unwrap();
            buffer[i] = tables::UPPER_VALUES[target];
            buffer[i + 1] = tables::UPPER_VALUES[target + 1];
            i += 2;
            if val3 != 0 {
                buffer[i] = val3;
                i += 1;
            }
        } else {
            if let Some(buffer) = output.as_mut() {
                if i >= buffer.len() {
                    let size = buffer.len() + count / 6 + 2;
                    if grow(buffer, size).is_err() {
                        return Ok(Mapped::allocation());
                    }
                }
            }
            let up = upper_char(ch);
            if let Some(buffer) = output.as_mut() {
                buffer[i] = up;
                i += 1;
            } else if ch != up {
                let mut buffer = Vec::new();
                if grow(&mut buffer, count).is_err() {
                    return Ok(Mapped::allocation());
                }
                i = o;
                buffer[..i].copy_from_slice(&input[..i]);
                buffer[i] = up;
                i += 1;
                output = Some(buffer);
            }
        }
    }
    Ok(match output {
        None => Mapped::success(None),
        Some(buffer) => {
            // ART's final String owns its used characters, not the temporary char[] capacity.
            let mut value = Vec::new();
            if value.try_reserve_exact(i).is_err() {
                return Ok(Mapped::allocation());
            }
            value.extend_from_slice(&buffer[..i]);
            Mapped::success(Some(value))
        }
    })
}
pub(crate) fn uppercase_english(input: &[u16]) -> Mapped {
    // The native fallback reads this UTF-16 slice synchronously.
    let result = unsafe {
        upper_with_fallback::<std::convert::Infallible>(input, |input| Ok(fallback(input)))
    };
    match result {
        Ok(value) => value,
        Err(never) => match never {},
    }
}

#[cfg(native_framework_libcore)]
impl Mapped {
    /// The original String is returned unchanged when no replacement was needed.
    pub(crate) fn uppercase_or_original<'a>(&'a self, original: &'a [u16]) -> Option<&'a [u16]> {
        (self.error == 0).then(|| self.output.as_deref().unwrap_or(original))
    }
}

/// Original locale-sensitive uppercase, including the original Greek thread-local
/// transliterator and the native Turkish/Azeri/Lithuanian/surrogate fallback.
#[cfg(native_core_case_mapper)]
pub fn to_upper_case_locale(input: &[u16], locale: &native_locale_client::LocaleValue)
    -> Result<Option<Vec<u16>>, lower::LowerError> {
    let language = locale.language().map_err(|error| match error {
        native_locale_client::FieldsError::Allocation => lower::LowerError::Allocation,
        native_locale_client::FieldsError::OwnerProtocol =>
            lower::LowerError::LocaleTag("Locale.getLanguage owner protocol failed".into()),
    })?;
    if language == [116, 114] || language == [97, 122] || language == [108, 116] {
        return lower::fallback_case(input, locale, true);
    }
    if language == [101, 108] { return lower::greek_upper(input); }
    let mapped = unsafe { upper_with_fallback(input, |input|
        lower::fallback_case(input, locale, true).map(Mapped::success)) }?;
    match mapped.error {
        0 => Ok(mapped.output),
        1 => Err(lower::LowerError::Allocation),
        _ => Err(lower::LowerError::Icu(mapped.native_error)),
    }
}
/// # Safety
/// Input is non-null UTF-16; current META-INF names have at most 65535 units. No unwinding.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_case_mapper_english(
    input: *const u16,
    length: usize,
) -> *mut c_void {
    Box::into_raw(Box::new(uppercase_english(std::slice::from_raw_parts(input, length)))).cast()
}
/// # Safety
/// result is live and view writable; changed units borrow result. same retains no input pointer.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_case_mapper_result_view(result: *const c_void, view: *mut View) {
    let r = &*result.cast::<Mapped>();
    *view = View {
        error: r.error,
        native_error: r.native_error,
        same: (r.error == 0 && r.output.is_none()) as u8,
        units: r.output.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
        length: r.output.as_ref().map_or(0, Vec::len),
    };
}
/// # Safety
/// Consumes a unique result after borrowed characters are no longer used.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_case_mapper_result_destroy(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Mapped>()));
}
