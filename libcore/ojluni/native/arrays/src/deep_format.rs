// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java/util/Arrays.java: deepToString(Object[]) and its private recursive helper.
//! Original array owners supply class facts and live slots; Arrays owns formatting.
use crate::native_arrays::array_format::failure;
use native_handler_runtime::CallbackFailure;
use crate::native_string_builder::StringBuilder;
use std::sync::Arc;

/// One current Object[] slot, classified by its actual owner before formatting.
/// Each contained handle keeps the original element alive through its turn;
/// Arrays neither snapshots the remaining slots nor stores the handle afterward.
pub enum DeepElement<A, V> {
    /// The actual slot is null.
    Null,
    /// The element is an actual reference array, retained by this handle.
    ObjectArray(A),
    /// A primitive array or non-array object, with its real owner formatter.
    Value(V),
}

/// `array` / call-owned strong loan / active ancestor and live slot source /
/// closing bracket, error, or invocation return. No callback or array lock is held.
struct Frame<A> {
    array: A,
    length: usize,
    next: usize,
}

/// Original deepToString, including primitive arrays, nullable virtual toString,
/// and `[...]` only for an array on the current ancestor path.
///
/// `A` must retain the actual fixed-length reference array, whose length fits a
/// Java array. `same_allocation` compares that array, including across different
/// views of it; it must not compare a wrapper object, hash, or reused raw address.
/// `read` loans only the current slot and releases any storage lock before return.
/// `format` uses the eight original primitive formatters or the non-array's actual
/// virtual toString. A null toString result appends "null". Unknown class facts
/// must be resolved by the original producer, never guessed here.
///
/// All loans and closures end on return, including an unchanged callback failure.
/// The private Java recursion/HashSet becomes an invocation-local frame stack and
/// same-allocation ancestor comparisons; there is no global table or object hash.
pub fn object_array_deep_to_string<A, V>(
    root: Option<A>,
    length: impl Fn(&A) -> usize,
    same_allocation: impl Fn(&A, &A) -> bool,
    mut read: impl FnMut(&A, usize) -> Result<DeepElement<A, V>, CallbackFailure>,
    mut format: impl FnMut(&V) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>,
) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let Some(root) = root else { return Ok(Arc::new(vec![110, 117, 108, 108])); };
    let root_length = length(&root);
    let mut capacity = (root_length as i32).wrapping_mul(20);
    if root_length != 0 && capacity <= 0 { capacity = i32::MAX; }
    let builder = StringBuilder::with_capacity(capacity).map_err(failure)?;
    if root_length == 0 {
        builder.append_utf16(Some(&[91, 93])).map_err(failure)?;
        return builder.string_value().map_err(failure);
    }
    let mut frames = Vec::new();
    frames.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    frames.push(Frame { array: root, length: root_length, next: 0 });
    builder.append_char(91).map_err(failure)?;
    while let Some(frame) = frames.last_mut() {
        if frame.next == frame.length {
            builder.append_char(93).map_err(failure)?;
            frames.pop();
            continue;
        }
        if frame.next != 0 { builder.append_utf16(Some(&[44, 32])).map_err(failure)?; }
        let index = frame.next;
        frame.next += 1;
        match read(&frame.array, index)? {
            DeepElement::Null => builder.append_utf16(None).map_err(failure)?,
            DeepElement::Value(value) => {
                let text = format(&value)?;
                builder.append_utf16(text.as_deref().map(Vec::as_slice)).map_err(failure)?;
            }
            DeepElement::ObjectArray(array) => {
                if frames.iter().any(|ancestor| same_allocation(&ancestor.array, &array)) {
                    builder.append_utf16(Some(&[91, 46, 46, 46, 93])).map_err(failure)?;
                } else {
                    let length = length(&array);
                    if length == 0 {
                        builder.append_utf16(Some(&[91, 93])).map_err(failure)?;
                    } else {
                        frames.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                        frames.push(Frame { array, length, next: 0 });
                        builder.append_char(91).map_err(failure)?;
                    }
                }
            }
        }
    }
    builder.string_value().map_err(failure)
}
