// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pattern.fastSplit's original non-regex path, with the same limit-zero tail
//! trimming. It shares CoreOj's Pattern owner; callers do not copy the parser.
use native_handler_runtime::CallbackFailure;

/// Returns the original literal fast split when the pattern qualifies, or
/// None so the same Pattern caller runs its full regex path. Limit and trailing
/// empty-element behavior are preserved; allocation errors remain original CF.
pub fn fast_split(regex: &[u16], input: &[u16], limit: i32)
    -> Result<Option<Vec<Vec<u16>>>, CallbackFailure> {
    const META: &[u16] = &[46, 36, 124, 40, 41, 91, 123, 94, 63, 42, 43, 92];
    let ch = match regex {
        [ch] if !(0xd800..=0xdfff).contains(ch) && !META.contains(ch) => *ch,
        [92, ch] if META.contains(ch) => *ch,
        _ => return Ok(None),
    };
    let copy = |value: &[u16]| -> Result<Vec<u16>, CallbackFailure> {
        let mut result = Vec::new();
        result.try_reserve_exact(value.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend_from_slice(value);
        Ok(result)
    };
    if input.is_empty() { return Ok(Some(vec![copy(&[])?])); }
    let mut separator_count = 0usize;
    let mut begin = 0usize;
    while separator_count as i64 + 1 != i64::from(limit) {
        let Some(offset) = input[begin..].iter().position(|unit| *unit == ch) else { break; };
        separator_count += 1;
        begin += offset + 1;
    }
    let mut last_end = input.len();
    if limit == 0 && begin == last_end {
        if separator_count == last_end { return Ok(Some(Vec::new())); }
        loop {
            begin -= 1;
            if input[begin - 1] != ch { break; }
        }
        separator_count -= input.len() - begin;
        last_end = begin;
    }
    let mut result = Vec::new();
    result.try_reserve_exact(separator_count + 1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    begin = 0;
    for _ in 0..separator_count {
        let end = begin + input[begin..].iter().position(|unit| *unit == ch)
            .expect("same immutable String and previously counted separator");
        result.push(copy(&input[begin..end])?);
        begin = end + 1;
    }
    result.push(copy(&input[begin..last_end])?);
    Ok(Some(result))
}
