// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SplitAnimationController's constructor only stores its outer.
//! The inward backedge folds the original same-owner controller cycle. No
//! animation method or escaping controller API is supplied by this cold group.
use super::split_select_state_controller::SplitSelectStateController;
use std::rc::Weak;
pub struct SplitAnimationController{_controller:Weak<SplitSelectStateController>}
impl SplitAnimationController{pub(super) fn new(controller:Weak<SplitSelectStateController>)->Self{Self{_controller:controller}}}
