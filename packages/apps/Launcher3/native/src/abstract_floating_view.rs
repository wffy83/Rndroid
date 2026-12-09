// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AbstractFloatingView.mIsOpen and final close body. Subclasses keep
//! their actual LinearLayout/View allocation; this is not a popup registry.
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_view_client::{ScopedViewResult, ViewInterfaces, ViewResult};
use std::cell::Cell;
pub const TYPE_ALL:i32=(1<<22)-1;
pub const TYPE_WIDGETS_FULL_SHEET: i32 = 1 << 4;
pub const TYPE_ALL_APPS_EDU: i32 = 1 << 9;
pub const TYPE_REBIND_SAFE:i32=(1<<4)|(1<<2)|(1<<5)|(1<<6)|(1<<9)|(1<<13)|(1<<16)|(1<<17)|(1<<18)|(1<<14)|(1<<20);
pub struct AbstractFloatingView{is_open:Cell<bool>}
impl AbstractFloatingView{
    pub fn new()->Self{Self{is_open:Cell::new(false)}}
    pub fn is_open(&self)->bool{self.is_open.get()}
    pub fn set_open(&self,value:bool){self.is_open.set(value)}
    pub fn close(&self,animate:bool,handle:impl FnOnce(bool)->Result<(),CallbackFailure>)
        ->Result<(),CallbackFailure>{
        // Original non-short-circuit &= always reads the shared duration scale.
        let animate=animate&native_value_animator_client::are_animators_enabled();
        handle(animate)?;self.is_open.set(false);Ok(())
    }
}


/// The actual AbstractFloatingView and TouchController operations of a declared subclass.
pub(crate) struct FloatingViewCallbacks {
    pub(crate) is_open: fn(&ScopedViewResult<'_>) -> Result<bool, CallbackFailure>,
    pub(crate) matches_type: fn(&ScopedViewResult<'_>, i32) -> Result<bool, CallbackFailure>,
    pub(crate) close: fn(&ViewResult, bool) -> Result<(), CallbackFailure>,
    pub(crate) can_handle_back: fn(&ViewResult) -> Result<bool, CallbackFailure>,
    pub(crate) can_intercept_system_gesture_region: fn(&ViewResult) -> Result<bool, CallbackFailure>,
    pub(crate) intercept_touch: fn(&ViewResult, BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure>,
    pub(crate) touch: fn(&ViewResult, BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure>,
}

pub(crate) static FLOATING_VIEW: ViewInterfaces<FloatingViewCallbacks> = ViewInterfaces::new();

fn callbacks(result: &ViewResult) -> Result<&FloatingViewCallbacks, CallbackFailure> {
    FLOATING_VIEW.get(result).ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

pub(crate) fn floating_view_matches(view: &ScopedViewResult<'_>, mask: i32)
    -> Result<bool, CallbackFailure> {
    FLOATING_VIEW.get(view).map_or(Ok(false), |table| (table.matches_type)(view, mask))
}

pub(crate) fn floating_view_open(view: &ScopedViewResult<'_>)
    -> Result<Option<bool>, CallbackFailure> {
    FLOATING_VIEW.get(view).map(|table| (table.is_open)(view)).transpose()
}

pub(crate) fn close_floating_view(view: &ViewResult, animate: bool)
    -> Result<(), CallbackFailure> {
    (callbacks(view)?.close)(view, animate)
}

pub(crate) fn floating_can_intercept_system_gesture_region(view: &ViewResult)
    -> Result<bool, CallbackFailure> {
    (callbacks(view)?.can_intercept_system_gesture_region)(view)
}

pub(crate) fn floating_can_handle_back(view: &ViewResult) -> Result<bool, CallbackFailure> {
    (callbacks(view)?.can_handle_back)(view)
}

pub(crate) fn floating_intercept_touch(view: &ViewResult, event: BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    (callbacks(view)?.intercept_touch)(view, event)
}

pub(crate) fn floating_touch(view: &ViewResult, event: BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    (callbacks(view)?.touch)(view, event)
}
