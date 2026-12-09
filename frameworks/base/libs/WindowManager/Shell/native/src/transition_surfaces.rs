// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Transitions start-state and animation hierarchy setup.

use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::Transaction;
use native_transition_player_sdk::{Change, TransitionInfo};

pub(crate) const OPEN: i32 = 1;
pub(crate) const CLOSE: i32 = 2;
pub(crate) const TO_FRONT: i32 = 3;
pub(crate) const TO_BACK: i32 = 4;
pub(crate) const CHANGE: i32 = 6;
const KEYGUARD_EXIT: i32 = 7;
pub(crate) const KEYGUARD_OCCLUDE: i32 = 8;
pub(crate) const WAKE: i32 = 11;
pub(crate) const SLEEP: i32 = 12;

pub(crate) const KEYGUARD_GOING_AWAY: i32 = 1 << 8;
pub(crate) const INVISIBLE: i32 = 1 << 10;
pub(crate) const KEYGUARD_VISIBILITY: i32 = KEYGUARD_GOING_AWAY | (1 << 11) | (1 << 12) | (1 << 13);

const IS_WALLPAPER: i32 = 1 << 1;
const IS_INPUT_METHOD: i32 = 1 << 8;
const IS_SYSTEM_WINDOW: i32 = 1 << 16;
const NON_APP_WINDOW: i32 = IS_WALLPAPER | IS_INPUT_METHOD | IS_SYSTEM_WINDOW;
pub(crate) const TRANSFER_STARTING: i32 = 1 << 3;
pub(crate) const OCCLUDED: i32 = 1 << 15;
const NO_ANIMATION: i32 = 1 << 18;
const MOVED_TO_TOP: i32 = 1 << 20;
pub(crate) const SYNC: i32 = 1 << 21;

pub(crate) fn change(info: &TransitionInfo, index: usize) -> Result<Change, CallbackFailure> {
    info.change(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

pub(crate) fn opening(mode: i32) -> bool {
    matches!(mode, OPEN | TO_FRONT)
}

pub(crate) fn closing(mode: i32) -> bool {
    matches!(mode, CLOSE | TO_BACK)
}

fn dimensions(bounds: [i32; 4]) -> (i32, i32) {
    (bounds[2].wrapping_sub(bounds[0]), bounds[3].wrapping_sub(bounds[1]))
}

pub(crate) fn setup_start(info: &TransitionInfo, start: &Transaction, finish: &Transaction)
    -> Result<(), CallbackFailure> {
    let fields = info.fields()?;
    let is_opening = opening(fields.transition_type) || fields.transition_type == KEYGUARD_EXIT;
    for index in (0..fields.change_count).rev() {
        let change = change(info, index)?;
        if change.flags & NON_APP_WINDOW != 0 {
            continue;
        }
        let leash = Some(&change.leash);
        let end_size = dimensions(change.end);
        if change.mode == TO_FRONT && dimensions(change.start) != end_size {
            start.set_window_crop_size(leash, end_size.0, end_size.1)?;
        }

        if !info.is_independent(index)? {
            if opening(change.mode) || change.mode == CHANGE {
                start.show(leash)?;
                start.set_matrix(leash, 1.0, 0.0, 0.0, 1.0)?;
                start.set_alpha(leash, 1.0)?;
                start.set_position(leash, change.end_offset[0] as f32, change.end_offset[1] as f32)?;
            }
            continue;
        }
        if opening(change.mode) {
            start.show(leash)?;
            start.set_matrix(leash, 1.0, 0.0, 0.0, 1.0)?;
            if is_opening && change.flags & TRANSFER_STARTING == 0 {
                start.set_alpha(leash, 0.0)?;
            }
            finish.show(leash)?;
        } else if closing(change.mode) {
            finish.hide(leash)?;
        } else if is_opening && change.mode == CHANGE {
            start.show(leash)?;
        }
    }
    Ok(())
}

pub(crate) fn setup_hierarchy(info: &TransitionInfo, start: &Transaction) -> Result<(), CallbackFailure> {
    let fields = info.fields()?;
    let count = fields.change_count as i32;
    let split_line = count.wrapping_add(1);
    let mut roots = Vec::new();
    for index in 0..fields.root_count {
        let root = info.root(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        start.show(Some(&root.leash))?;
        roots.push(root);
    }
    let is_opening = opening(fields.transition_type) || fields.transition_type == KEYGUARD_EXIT;
    let is_closing = closing(fields.transition_type);
    for index in (0..fields.change_count).rev() {
        let change = change(info, index)?;
        if !info.is_independent(index)? {
            continue;
        }
        if change.parent.is_none() {
            let root = roots.iter().find(|root| root.display_id == change.end_display)
                .or_else(|| roots.iter().find(|root| root.display_id == change.start_display))
                .or_else(|| roots.first())
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            start.reparent(&change.leash, Some(&root.leash))?;
            start.set_position(
                Some(&change.leash), change.start[0].wrapping_sub(root.offset[0]) as f32,
                change.start[1].wrapping_sub(root.offset[1]) as f32,
            )?;
        }
        let below = split_line.wrapping_sub(index as i32);
        let above = below.wrapping_add(count);
        let layer = if change.flags & IS_WALLPAPER != 0 {
            if opening(change.mode) {
                split_line.wrapping_neg().wrapping_add(count).wrapping_sub(index as i32)
            } else {
                split_line.wrapping_neg().wrapping_sub(index as i32)
            }
        } else if opening(change.mode) {
            if is_opening || change.flags & MOVED_TO_TOP != 0 { above } else { below }
        } else if closing(change.mode) {
            if is_opening { below } else { above }
        } else if is_closing || order_only(&change)? {
            below
        } else {
            above
        };
        start.set_layer(Some(&change.leash), layer)?;
    }
    Ok(())
}

pub(crate) fn order_only(change: &Change) -> Result<bool, CallbackFailure> {
    if change.mode != CHANGE || change.flags & MOVED_TO_TOP == 0 || change.start != change.end {
        return Ok(false);
    }
    if let Some(last_parent) = &change.last_parent {
        return last_parent.equals(change.parent.as_ref());
    }
    Ok(true)
}

fn all_no_animation(info: &TransitionInfo, transition_type: i32, count: usize)
    -> Result<bool, CallbackFailure> {
    if closing(transition_type) { return Ok(false); }
    let mut has_no_animation = false;
    for index in (0..count).rev() {
        let change = change(info, index)?;
        if closing(change.mode) { continue; }
        if change.flags & NO_ANIMATION == 0 { return Ok(false); }
        has_no_animation = true;
    }
    Ok(has_no_animation)
}

fn all_order_only(info: &TransitionInfo, count: usize) -> Result<bool, CallbackFailure> {
    for index in (0..count).rev() {
        if !order_only(&change(info, index)?)? { return Ok(false); }
    }
    Ok(true)
}

pub(crate) fn default_finish_immediately(info: &TransitionInfo,
    fields: &native_transition_player_sdk::value_abi::TransitionFields) -> Result<bool, CallbackFailure> {
    Ok(all_no_animation(info, fields.transition_type, fields.change_count)?
        || all_order_only(info, fields.change_count)?
        || fields.flags & INVISIBLE != 0)
}
