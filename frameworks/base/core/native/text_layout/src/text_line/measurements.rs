// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextLine's original per-character bounds and bidi offset arrays. These
//! hidden Layout callers borrow bounded non-aliasing output arrays; this is
//! not a new public array ABI or a replacement text/measurement engine.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::TextLine;
use crate::native_graphics_paint::FontMetricsIntReference;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::TextRange;

impl TextLine {
    pub(in crate::native_text_layout) unsafe fn measure_all_bounds(&mut self, bounds: Option<&mut [f32]>,
        advances: Option<&mut [f32]>) -> Result<(), CallbackFailure> {
        let bounds = bounds.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"bounds can't be null".to_utf16_vec())))?;
        let needed = self.length.wrapping_mul(2);
        if (bounds.len() as i32) < needed { return Err(index(format!(
            "bounds doesn't have enough space to receive the result, needed: {needed} had: {}", bounds.len()))); }
        let mut temporary = if advances.is_none() { Some(array(self.length)?) } else { None };
        let advances = match advances {
            Some(advances) => advances, None => temporary.as_deref_mut().expect("original new float array"),
        };
        if (advances.len() as i32) < self.length { return Err(index(format!(
            "advance doesn't have enough space to receive the result, needed: {} had: {}", self.length, advances.len()))); }
        let directions = self.directions()?;
        let mut horizontal = 0.0;
        for run in 0..directions.run_count() {
            let start = directions.run_start(run);
            if start > self.length { break; }
            let limit = start.wrapping_add(directions.run_length(run)).min(self.length);
            let rtl = directions.is_run_rtl(run);
            let mut segment = start;
            let mut at = if self.has_tabs { start } else { limit };
            while at <= limit {
                if at == limit || self.char_at(at)? == 9 {
                    let same = (self.direction == -1) == rtl;
                    let width = self.measure_run(TextRange { start: segment, end: at }, at, rtl,
                        None, Some(&mut *advances), segment)?;
                    let previous = horizontal;
                    horizontal += if same { width } else { -width };
                    let mut current = if same { previous } else { horizontal };
                    let mut offset = segment;
                    while offset < at && offset < self.length {
                        let advance = get(advances, offset)?;
                        if rtl {
                            put(bounds, offset.wrapping_mul(2).wrapping_add(1), current)?;
                            current -= advance; put(bounds, offset.wrapping_mul(2), current)?;
                        } else {
                            put(bounds, offset.wrapping_mul(2), current)?;
                            current += advance; put(bounds, offset.wrapping_mul(2).wrapping_add(1), current)?;
                        }
                        offset += 1;
                    }
                    if at != limit {
                        let previous = horizontal;
                        horizontal = self.direction as f32 * self.next_tab(horizontal * self.direction as f32);
                        let (left, right) = if rtl { (horizontal, previous) } else { (previous, horizontal) };
                        put(bounds, at.wrapping_mul(2), left)?;
                        put(bounds, at.wrapping_mul(2).wrapping_add(1), right)?;
                        put(advances, at, right - left)?;
                    }
                    segment = at.wrapping_add(1);
                }
                at = at.wrapping_add(1);
            }
        }
        Ok(())
    }
    pub(in crate::native_text_layout) unsafe fn measure_all_offsets(&mut self, trailing: Option<&[bool]>,
        metrics: Option<&FontMetricsIntReference>) -> Result<Vec<f32>, CallbackFailure> {
        let mut result = array(self.length.wrapping_add(1))?;
        let trailing = trailing.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if flag(trailing, 0)? { put(&mut result, 0, 0.0)?; }
        let directions = self.directions()?;
        {
            let mut horizontal = 0.0;
            for run in 0..directions.run_count() {
                let start = directions.run_start(run);
                if start > self.length { break; }
                let limit = start.wrapping_add(directions.run_length(run)).min(self.length);
                let rtl = directions.is_run_rtl(run);
                let mut segment = start;
                let mut at = if self.has_tabs { start } else { limit };
                while at <= limit {
                    if at == limit || self.char_at(at)? == 9 {
                        let previous = horizontal;
                        let same = (self.direction == -1) == rtl;
                        let previous_end = get(&result, segment)?;
                        let width = self.measure_run(TextRange { start: segment, end: at }, at, rtl,
                            metrics, Some(&mut result), segment)?;
                        horizontal += if same { width } else { -width };
                        let mut current = if same { previous } else { horizontal };
                        let segment_limit = at.min(self.length);
                        let mut offset = segment;
                        while offset <= segment_limit {
                            let advance = if offset < segment_limit {
                                let value = get(&result, offset)?; if rtl { -value } else { value }
                            } else { 0.0 };
                            if offset == segment && flag(trailing, offset)? { put(&mut result, offset, previous_end)?; }
                            else if offset != segment_limit || flag(trailing, offset)? { put(&mut result, offset, current)?; }
                            current += advance; offset = offset.wrapping_add(1);
                        }
                        if at != limit {
                            if !flag(trailing, at)? { put(&mut result, at, horizontal)?; }
                            horizontal = self.direction as f32 * self.next_tab(horizontal * self.direction as f32);
                            if flag(trailing, at.wrapping_add(1))? { put(&mut result, at.wrapping_add(1), horizontal)?; }
                        }
                        segment = at.wrapping_add(1);
                    }
                    at = at.wrapping_add(1);
                }
            }
            if !flag(trailing, self.length)? { put(&mut result, self.length, horizontal)?; }
        }
        Ok(result)
    }
}
fn array(length: i32) -> Result<Vec<f32>, CallbackFailure> {
    if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().to_utf16_vec()))); }
    let mut values = Vec::new();
    values.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(length as usize, 0.0); Ok(values)
}
fn get(values: &[f32], at: i32) -> Result<f32, CallbackFailure> {
    values.get(at as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
fn put(values: &mut [f32], at: i32, value: f32) -> Result<(), CallbackFailure> {
    let element = values.get_mut(at as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
    *element = value; Ok(())
}
fn flag(values: &[bool], at: i32) -> Result<bool, CallbackFailure> {
    values.get(at as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
fn index(message: String) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
}
