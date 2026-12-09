// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same original RecyclerView.State allocation, passed through its layout steps.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::cell::Cell;
pub const STEP_START: i32 = 1;
pub const STEP_LAYOUT: i32 = 2;
pub const STEP_ANIMATIONS: i32 = 4;
pub struct State {
    pub target_position: Cell<i32>, pub previous_layout_item_count: Cell<i32>,
    pub deleted_invisible_item_count: Cell<i32>, pub layout_step: Cell<i32>,
    pub item_count: Cell<i32>, pub structure_changed: Cell<bool>, pub in_pre_layout: Cell<bool>,
    pub track_old_change_holders: Cell<bool>, pub is_measuring: Cell<bool>,
    pub run_simple_animations: Cell<bool>, pub run_predictive_animations: Cell<bool>,
    pub focused_item_position: Cell<i32>, pub focused_item_id: Cell<i64>, pub focused_sub_child_id: Cell<i32>,
    pub remaining_scroll_horizontal: Cell<i32>, pub remaining_scroll_vertical: Cell<i32>,
}
impl State {
    pub fn new() -> Self { Self {
        target_position: Cell::new(-1), previous_layout_item_count: Cell::new(0),
        deleted_invisible_item_count: Cell::new(0), layout_step: Cell::new(STEP_START),
        item_count: Cell::new(0), structure_changed: Cell::new(false), in_pre_layout: Cell::new(false),
        track_old_change_holders: Cell::new(false), is_measuring: Cell::new(false),
        run_simple_animations: Cell::new(false), run_predictive_animations: Cell::new(false),
        // These are Java's implicit zero fields; saveFocusInfo resets them to
        // NO_POSITION/NO_ID at its original actual layout step, not constructor.
        focused_item_position: Cell::new(0), focused_item_id: Cell::new(0), focused_sub_child_id: Cell::new(0),
        remaining_scroll_horizontal: Cell::new(0), remaining_scroll_vertical: Cell::new(0),
    } }
    pub fn assert_layout_step(&self, accepted: i32) -> Result<(), CallbackFailure> {
        if accepted & self.layout_step.get() == 0 {
            return Err(native_throwable_sdk::illegal_state_message(Some(&format!(
                "Layout state should be one of {:b} but it is {:b}", accepted, self.layout_step.get())
                .to_utf16_vec())));
        }
        Ok(())
    }
    pub fn get_item_count(&self) -> i32 {
        if self.in_pre_layout.get() { self.previous_layout_item_count.get().wrapping_sub(self.deleted_invisible_item_count.get()) }
        else { self.item_count.get() }
    }
    pub fn prepare_for_nested_prefetch(&self, adapter_count: i32) {
        self.layout_step.set(STEP_START); self.item_count.set(adapter_count); self.in_pre_layout.set(false);
        self.track_old_change_holders.set(false); self.is_measuring.set(false);
    }
}
