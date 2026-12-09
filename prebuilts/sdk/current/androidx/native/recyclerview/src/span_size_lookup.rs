// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GridLayoutManager.SpanSizeLookup and its same SparseIntArray caches.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_sparse_int_array_client::SparseIntArray;
use std::{cell::Cell, rc::Rc};
pub trait SpanSize { fn span_size(&self, position: i32) -> Result<i32, CallbackFailure>; }
enum Provider { Default, Custom(Rc<dyn SpanSize>) }
pub struct SpanSizeLookup {
    index: SparseIntArray, group: SparseIntArray, cache_indices: Cell<bool>, cache_groups: Cell<bool>, provider: Provider,
}
impl SpanSizeLookup {
    pub fn default_lookup() -> Result<Rc<Self>, CallbackFailure> { Self::new(Provider::Default) }
    pub fn custom(provider: Rc<dyn SpanSize>) -> Result<Rc<Self>, CallbackFailure> { Self::new(Provider::Custom(provider)) }
    fn new(provider: Provider) -> Result<Rc<Self>, CallbackFailure> {
        let index = SparseIntArray::new()?; let group = SparseIntArray::new()?;
        Ok(Rc::new(Self { index, group, cache_indices: Cell::new(false), cache_groups: Cell::new(false), provider }))
    }
    pub fn span_size(&self, position: i32) -> Result<i32, CallbackFailure> {
        match &self.provider { Provider::Default => Ok(1), Provider::Custom(provider) => provider.span_size(position) }
    }
    pub fn set_index_cache_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        // Original code clears GROUP cache here, not index cache.
        if !enabled { self.group.clear()?; } self.cache_indices.set(enabled); Ok(())
    }
    pub fn invalidate_index_cache(&self) -> Result<(), CallbackFailure> { self.index.clear() }
    pub fn invalidate_group_cache(&self) -> Result<(), CallbackFailure> { self.group.clear() }
    pub fn cached_span_index(&self, position: i32, count: i32) -> Result<i32, CallbackFailure> {
        if !self.cache_indices.get() { return self.span_index(position, count); }
        let existing = self.index.get(position, -1)?; if existing != -1 { return Ok(existing); }
        let value = self.span_index(position, count)?; self.index.put(position, value)?; Ok(value)
    }
    pub fn cached_span_group_index(&self, position: i32, count: i32) -> Result<i32, CallbackFailure> {
        if !self.cache_groups.get() { return self.span_group_index(position, count); }
        let existing = self.group.get(position, -1)?; if existing != -1 { return Ok(existing); }
        let value = self.span_group_index(position, count)?; self.group.put(position, value)?; Ok(value)
    }
    pub fn span_index(&self, position: i32, count: i32) -> Result<i32, CallbackFailure> {
        if let Provider::Default = &self.provider {
            if count == 0 { return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec()))); }
            return Ok(position.wrapping_rem(count));
        }
        let position_size = self.span_size(position)?;
        if position_size == count { return Ok(0); }
        let mut span = 0i32; let mut start = 0i32;
        if self.cache_indices.get() {
            let previous = find_first_key_less_than(&self.index, position)?;
            if previous >= 0 { span = self.index.get(previous, 0)?.wrapping_add(self.span_size(previous)?); start = previous.wrapping_add(1); }
        }
        for current in start..position {
            let size = self.span_size(current)?; span = span.wrapping_add(size);
            if span == count { span = 0; } else if span > count { span = size; }
        }
        Ok(if span.wrapping_add(position_size) <= count { span } else { 0 })
    }
    pub fn span_group_index(&self, position: i32, count: i32) -> Result<i32, CallbackFailure> {
        let mut span = 0i32; let mut group = 0i32; let mut start = 0i32;
        if self.cache_groups.get() {
            let previous = find_first_key_less_than(&self.group, position)?;
            if previous != -1 {
                group = self.group.get(previous, 0)?; start = previous.wrapping_add(1);
                span = self.cached_span_index(previous, count)?.wrapping_add(self.span_size(previous)?);
                if span == count { span = 0; group = group.wrapping_add(1); }
            }
        }
        let position_size = self.span_size(position)?;
        for current in start..position {
            let size = self.span_size(current)?; span = span.wrapping_add(size);
            if span == count { span = 0; group = group.wrapping_add(1); }
            else if span > count { span = size; group = group.wrapping_add(1); }
        }
        if span.wrapping_add(position_size) > count { group = group.wrapping_add(1); }
        Ok(group)
    }
}
fn find_first_key_less_than(cache: &SparseIntArray, position: i32) -> Result<i32, CallbackFailure> {
    let mut low = 0i32; let mut high = cache.size()?.wrapping_sub(1);
    while low <= high {
        let middle = ((low.wrapping_add(high) as u32) >> 1) as i32;
        if cache.key_at(middle)? < position { low = middle.wrapping_add(1); } else { high = middle.wrapping_sub(1); }
    }
    let index = low.wrapping_sub(1);
    if index >= 0 && index < cache.size()? { cache.key_at(index) } else { Ok(-1) }
}
