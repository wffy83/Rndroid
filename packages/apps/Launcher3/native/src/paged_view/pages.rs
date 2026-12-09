// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PagedView's SAME original mCurrentPage field, shared with its actual UI
//! owner. MODEL reads this field; there is no binding/readiness mirror.
use std::sync::atomic::{AtomicI32,Ordering};
pub struct PageState{current_page:AtomicI32}
impl PageState{
    pub fn new()->Self{Self{current_page:AtomicI32::new(0)}}
    pub fn current_page(&self)->i32{self.current_page.load(Ordering::SeqCst)}
    pub fn set_current_page(&self,value:i32){self.current_page.store(value,Ordering::SeqCst);}
}
