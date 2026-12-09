// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ScrollBarDrawable's own instance fields; there is no shareable ConstantState.
use super::DrawableInstance;
use std::sync::{Arc, Mutex};

pub(crate) struct State {
    // Java visits vertical track/thumb, then horizontal track/thumb.
    pub(crate) children: [Option<Arc<Mutex<DrawableInstance>>>; 4],
    pub(crate) range: i32,
    pub(crate) offset: i32,
    pub(crate) extent: i32,
    pub(crate) vertical: bool,
    pub(crate) bounds_changed: bool,
    pub(crate) range_changed: bool,
    pub(crate) always_track: [bool; 2],
    pub(crate) mutated: bool,
    pub(crate) alpha: i32,
    pub(crate) has_alpha: bool,
    pub(crate) filter: Option<Arc<native_application_abi::SharedReference>>,
    pub(crate) has_filter: bool,
}
impl State {
    pub(crate) fn new() -> Self {
        Self { children: [None, None, None, None], range: 0, offset: 0, extent: 0,
            vertical: false, bounds_changed: false, range_changed: false,
            always_track: [false; 2], mutated: false, alpha: 255, has_alpha: false,
            filter: None, has_filter: false }
    }
}
