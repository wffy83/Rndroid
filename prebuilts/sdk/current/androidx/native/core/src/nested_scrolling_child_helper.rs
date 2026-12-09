// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NestedScrollingChildHelper cold construction/enable/stop state.
//! Parent slots remain distinct for touch/non-touch. A positive negotiated
//! parent needs its original ViewParentCompat callback, never a fake success.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewWeak,ViewParent};
use std::cell::{Cell,RefCell};
pub struct NestedScrollingChildHelper{
    view:ViewWeak,touch_parent:RefCell<Option<ViewParent>>,non_touch_parent:RefCell<Option<ViewParent>>,
    enabled:Cell<bool>,temp_consumed:RefCell<Option<[i32;2]>>,
}
impl NestedScrollingChildHelper{
    pub fn new(view:ViewWeak)->Self{Self{view,touch_parent:RefCell::new(None),non_touch_parent:RefCell::new(None),
        enabled:Cell::new(false),temp_consumed:RefCell::new(None)}}
    /// The finite actual RecyclerView override of stopNestedScroll delegates
    /// to this SAME helper. No second Framework nested-scroll state is written.
    pub unsafe fn set_nested_scrolling_enabled(&self,value:bool)->Result<(),CallbackFailure>{
        if self.enabled.get(){self.stop_nested_scroll(0)?;}self.enabled.set(value);Ok(())
    }
    pub fn is_nested_scrolling_enabled(&self)->bool{self.enabled.get()}
    pub unsafe fn stop_nested_scroll(&self,kind:i32)->Result<(),CallbackFailure>{
        let slot=match kind{0=>&self.touch_parent,1=>&self.non_touch_parent,_=>return Ok(())};
        let parent=slot.borrow().clone();
        if parent.is_some(){return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "positive negotiated nested parent requires original ViewParentCompat.onStopNestedScroll")));}
        Ok(())
    }
}
