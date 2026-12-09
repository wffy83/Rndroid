// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GridLayoutManager.calculateItemBorders on its same int[] value.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
pub fn calculate_item_borders(borders: &mut Option<Vec<i32>>, count: i32, space: i32) -> Result<(), CallbackFailure> {
    let length = count.wrapping_add(1);
    let replace = borders.as_ref().map_or(true, |values| values.len() as i32 != length || values.last().copied() != Some(space));
    if replace {
        if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec()))); }
        let mut values = Vec::new(); values.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(length as usize, 0); *borders = Some(values);
    }
    let values = borders.as_mut().expect("original cached borders initialized");
    let first = values.get_mut(0).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(0))?; *first = 0;
    if count == 0 { return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec()))); }
    let per_span = space.wrapping_div(count); let remainder = space.wrapping_rem(count);
    let mut consumed = 0i32; let mut additional = 0i32;
    for index in 1..=count {
        let mut item_size = per_span; additional = additional.wrapping_add(remainder);
        if additional > 0 && count.wrapping_sub(additional) < remainder {
            item_size = item_size.wrapping_add(1); additional = additional.wrapping_sub(count);
        }
        consumed = consumed.wrapping_add(item_size); values[index as usize] = consumed;
    }
    Ok(())
}
pub fn space_for_span_range(borders: &[i32], count: i32, start: i32, size: i32, vertical_rtl: bool) -> Result<i32, CallbackFailure> {
    let (end, begin) = if vertical_rtl { (count.wrapping_sub(start), count.wrapping_sub(start).wrapping_sub(size)) }
        else { (start.wrapping_add(size), start) };
    let at = |index: i32| borders.get(index as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={}; index={index}", borders.len()).to_utf16_vec())));
    Ok(at(end)?.wrapping_sub(at(begin)?))
}
