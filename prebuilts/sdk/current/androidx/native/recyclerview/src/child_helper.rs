// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ChildHelper filtering on the SAME RecyclerView child array. The
//! Bucket is its linked 64-bit offset set. The hidden list owns View members.
use native_handler_runtime::CallbackFailure;
use native_view_client::{LayoutParams, ViewMember, ViewResult};
use std::cell::RefCell;

pub trait Callback {
    fn child_count(&self) -> Result<i32, CallbackFailure>;
    fn child_at(&self, index: i32) -> Result<Option<ViewResult>, CallbackFailure>;
    fn index_of_child(&self, view: &ViewResult) -> Result<i32, CallbackFailure>;
    fn add_view(&self, view: &ViewResult, index: i32) -> Result<(), CallbackFailure>;
    fn remove_view_at(&self, index: i32) -> Result<(), CallbackFailure>;
    fn remove_all_views(&self) -> Result<(), CallbackFailure>;
    fn attach_view(&self, view: &ViewResult, index: i32, params: &LayoutParams) -> Result<(), CallbackFailure>;
    fn detach_view(&self, index: i32) -> Result<(), CallbackFailure>;
}
#[derive(Default)]
struct Bucket { data: u64, next: Option<Box<Bucket>> }
impl Bucket {
    fn next(&mut self) -> &mut Self { self.next.get_or_insert_with(|| Box::new(Self::default())) }
    fn set(&mut self, index: i32) { if index >= 64 { self.next().set(index - 64); }
        else { self.data |= 1_u64.wrapping_shl(index as u32); } }
    fn clear(&mut self, index: i32) { if index >= 64 { if let Some(next) = &mut self.next { next.clear(index - 64); } }
        else { self.data &= !1_u64.wrapping_shl(index as u32); } }
    fn get(&mut self, index: i32) -> bool { if index >= 64 { self.next().get(index - 64) }
        else { self.data & 1_u64.wrapping_shl(index as u32) != 0 } }
    fn reset(&mut self) { self.data = 0; if let Some(next) = &mut self.next { next.reset(); } }
    fn insert(&mut self, index: i32, value: bool) {
        if index >= 64 { self.next().insert(index - 64, value); return; }
        let last = self.data & (1 << 63) != 0;
        let mask = 1_u64.wrapping_shl(index as u32).wrapping_sub(1);
        self.data = (self.data & mask) | (self.data & !mask).wrapping_shl(1);
        if value { self.set(index); } else { self.clear(index); }
        if last || self.next.is_some() { self.next().insert(0, last); }
    }
    fn remove(&mut self, index: i32) -> bool {
        if index >= 64 { return self.next().remove(index - 64); }
        let bit = 1_u64.wrapping_shl(index as u32);
        let value = self.data & bit != 0;
        self.data &= !bit;
        let mask = bit.wrapping_sub(1);
        self.data = (self.data & mask) | (self.data & !mask).rotate_right(1);
        if let Some(next) = &mut self.next {
            if next.get(0) { self.data |= 1 << 63; }
            next.remove(0);
        }
        value
    }
    fn count_before(&self, index: i32) -> i32 {
        if index < 64 { return (self.data & 1_u64.wrapping_shl(index as u32).wrapping_sub(1)).count_ones() as i32; }
        self.data.count_ones() as i32 + self.next.as_ref().map_or(0, |next| next.count_before(index - 64))
    }
}
pub struct ChildHelper { bucket: RefCell<Bucket>, hidden: Vec<ViewMember> }
impl ChildHelper {
    pub fn new() -> Self {
        Self { bucket: RefCell::new(Bucket::default()), hidden: Vec::new() }
    }
    fn offset(&self, callback: &dyn Callback, index: i32) -> Result<i32, CallbackFailure> {
        if index < 0 { return Ok(-1); }
        let limit = callback.child_count()?;
        let mut offset = index;
        while offset < limit {
            let removed = self.bucket.borrow().count_before(offset);
            let diff = index.wrapping_sub(offset.wrapping_sub(removed));
            if diff == 0 {
                while self.bucket.borrow_mut().get(offset) { offset = offset.wrapping_add(1); }
                return Ok(offset);
            }
            offset = offset.wrapping_add(diff);
        }
        Ok(-1)
    }
    pub fn child_count(&self, callback: &dyn Callback) -> Result<i32, CallbackFailure> {
        Ok(callback.child_count()?.wrapping_sub(self.hidden_count()))
    }
    pub fn child_at(&self, callback: &dyn Callback, index: i32) -> Result<Option<ViewResult>, CallbackFailure> {
        callback.child_at(self.offset(callback, index)?)
    }
    pub fn index_of_child(&self, callback: &dyn Callback, view: &ViewResult) -> Result<i32, CallbackFailure> {
        let index = callback.index_of_child(view)?;
        if index == -1 || self.bucket.borrow_mut().get(index) { return Ok(-1); }
        Ok(index.wrapping_sub(self.bucket.borrow().count_before(index)))
    }
    pub fn add_view(&self, callback: &dyn Callback, view: &ViewResult, index: i32, hidden: bool) -> Result<(), CallbackFailure> {
        let offset = if index < 0 { callback.child_count()? } else { self.offset(callback, index)? };
        self.bucket.borrow_mut().insert(offset, hidden);
        if hidden { return Err(hidden_boundary()); }
        callback.add_view(view, offset)
    }
    pub fn attach_view(&self, callback: &dyn Callback, view: &ViewResult, index: i32,
        params: &LayoutParams, hidden: bool) -> Result<(), CallbackFailure> {
        let offset = if index < 0 { callback.child_count()? } else { self.offset(callback, index)? };
        self.bucket.borrow_mut().insert(offset, hidden);
        if hidden { return Err(hidden_boundary()); }
        callback.attach_view(view, offset, params)
    }
    pub fn detach_view(&self, callback: &dyn Callback, index: i32) -> Result<(), CallbackFailure> {
        let offset = self.offset(callback, index)?;
        self.bucket.borrow_mut().remove(offset);
        callback.detach_view(offset)
    }
    pub fn remove_view_at(&self, callback: &dyn Callback, index: i32) -> Result<(), CallbackFailure> {
        let offset = self.offset(callback, index)?;
        if callback.child_at(offset)?.is_none() { return Ok(()); }
        if self.bucket.borrow_mut().remove(offset) { return Err(hidden_boundary()); }
        callback.remove_view_at(offset)
    }
    pub fn remove_all_views_unfiltered(&self, callback: &dyn Callback) -> Result<(), CallbackFailure> {
        self.bucket.borrow_mut().reset();
        if !self.hidden.is_empty() { return Err(hidden_boundary()); }
        callback.remove_all_views()
    }
    pub fn hidden_count(&self) -> i32 { self.hidden.len() as i32 }
}
fn hidden_boundary() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "positive disappearing/hidden child ownership is not selected by the null AllApps item animator")) }
