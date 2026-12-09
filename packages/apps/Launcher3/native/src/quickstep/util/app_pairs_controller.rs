// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppPairsController cold constructor; no pair save/launch operation.
use super::split_select_state_controller::SplitSelectStateController;
use crate::launcher::Launcher;
use native_activity_client::ActivitySource;
use std::rc::Weak;
pub struct AppPairsController{_context:Weak<Launcher>,_source:ActivitySource,_controller:Weak<SplitSelectStateController>}
impl AppPairsController{pub(super) fn new(context:Weak<Launcher>,source:ActivitySource,
    controller:Weak<SplitSelectStateController>)->Self{Self{_context:context,_source:source,_controller:controller}}}
