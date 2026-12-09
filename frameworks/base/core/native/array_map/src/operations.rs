// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Operation capabilities of an actual typed Map call, not of all objects.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::element::{check, Element, Result};
use native_array_map_data_abi::{Borrowed, EqualsPlan, HashPlan, KeyPlan, TextPlan};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

pub(super) fn key_hash(plan: KeyPlan, key: &Element) -> Result<i32> {
    key.borrow(|key| match plan {
        KeyPlan::Utf16 => Ok(native_core_oj::native_java_lang_string::value_hash_code(
            unsafe { key.utf16() },
        )),
        KeyPlan::Native(operations) => {
            let mut result = 0;
            unsafe {
                check(operations.hash(key, &mut result))?;
            }
            Ok(result)
        }
    })
}

pub(super) fn key_equals(plan: KeyPlan, key: &Element, foreign: Option<&Element>) -> Result<bool> {
    key_equals_with_shortcut(plan, key, foreign, false)
}
pub(super) fn key_equals_with_shortcut(
    plan: KeyPlan,
    key: &Element,
    foreign: Option<&Element>,
    shortcut: bool,
) -> Result<bool> {
    match foreign {
        Some(foreign) => foreign.borrow(|foreign| {
            key.borrow(|key| key_equal_borrowed(plan, key, Some(foreign), shortcut))
        }),
        None => key.borrow(|key| key_equal_borrowed(plan, key, None, shortcut)),
    }
}

pub(super) fn key_equal_borrowed(
    plan: KeyPlan,
    key: &Borrowed<'_>,
    foreign: Option<&Borrowed<'_>>,
    instance_shortcut: bool,
) -> Result<bool> {
    match plan {
        KeyPlan::Utf16 => {
            Ok(foreign.is_some_and(|foreign| unsafe { key.utf16() == foreign.utf16() }))
        }
        KeyPlan::Native(operations) => {
            let mut result = false;
            unsafe {
                check(operations.equals(key, foreign, instance_shortcut, &mut result))?;
            }
            Ok(result)
        }
    }
}

pub(super) fn value_hash(plan: HashPlan, value: &Element) -> Result<i32> {
    value.borrow(|value| match plan {
        HashPlan::Utf16 => Ok(native_core_oj::native_java_lang_string::value_hash_code(
            unsafe { value.utf16() },
        )),
        HashPlan::Native(hash) => {
            let mut result = 0;
            unsafe {
                check(hash(value, &mut result))?;
            }
            Ok(result)
        }
    })
}

pub(super) fn value_equals(
    plan: EqualsPlan,
    value: &Element,
    foreign: Option<&Element>,
) -> Result<bool> {
    match foreign {
        Some(foreign) => foreign.borrow(|foreign| {
            value.borrow(|value| equal_borrowed(plan, value, Some(foreign), false))
        }),
        None => value.borrow(|value| equal_borrowed(plan, value, None, false)),
    }
}

pub(super) fn equal_borrowed(
    plan: EqualsPlan,
    value: &Borrowed<'_>,
    foreign: Option<&Borrowed<'_>>,
    instance_shortcut: bool,
) -> Result<bool> {
    match plan {
        EqualsPlan::Utf16 => {
            Ok(foreign.is_some_and(|foreign| unsafe { value.utf16() == foreign.utf16() }))
        }
        EqualsPlan::Native(compare) => {
            let mut result = false;
            unsafe {
                check(compare(
                    value,
                    foreign.map_or(std::ptr::null(), |v| v),
                    instance_shortcut,
                    &mut result,
                ))?;
            }
            Ok(result)
        }
    }
}

pub(super) fn with_text<R, F>(plan: TextPlan, value: &Element, mut receive: F) -> Result<R>
where
    F: FnMut(Option<&[u16]>) -> Result<R>,
{
    if let TextPlan::ObjectArray(operations) = plan {
        let text = super::deep::format(value, operations)?;
        return receive(text.as_deref().map(Vec::as_slice));
    }
    value.borrow(|value| match plan {
        TextPlan::Utf16 => receive(Some(unsafe { value.utf16() })),
        TextPlan::ObjectArray(_) => unreachable!("array handled before this primitive/entity loan"),
        TextPlan::Native(format) => {
            struct Context<'a, F, R> {
                receive: &'a mut F,
                result: Option<R>,
            }
            // API: M:java.lang.Object#toString()
            unsafe extern "C" fn output<F, R>(
                context: *mut c_void,
                data: *const u16,
                length: usize,
                present: bool,
            ) -> *mut c_void
            where
                F: FnMut(Option<&[u16]>) -> Result<R>,
            {
                let context = &mut *context.cast::<Context<'_, F, R>>();
                let value = if !present {
                    None
                } else if length == 0 {
                    Some(&[][..])
                } else {
                    Some(std::slice::from_raw_parts(data, length))
                };
                match (context.receive)(value) {
                    Ok(result) => {
                        context.result = Some(result);
                        std::ptr::null_mut()
                    }
                    Err(error) => error.into_owned_handle(),
                }
            }
            let mut context = Context {
                receive: &mut receive,
                result: None,
            };
            unsafe {
                check(format(
                    value,
                    (&mut context as *mut Context<'_, F, R>).cast(),
                    output::<F, R>,
                ))?;
            }
            context.result.ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Native Map formatter omitted its nullable result",
                ))
            })
        }
    })
}
