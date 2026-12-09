// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TouchUtil mouse predicate; action is selected by its actual caller.
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
pub fn is_mouse_right_click_down_or_move(event:BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
    Ok(event.is_from_source(0x2002)?&&event.button_state()?&2!=0)
}
