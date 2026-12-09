// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Real DefaultItemAnimator/SimpleItemAnimator constructor and inactive
//! endAnimations path selected by AllApps' original setItemAnimator(null).
use native_array_list_client::ArrayList;
use native_handler_runtime::CallbackFailure;
use std::cell::Cell;
pub struct DefaultItemAnimator {
    add_duration: Cell<i64>, remove_duration: Cell<i64>, move_duration: Cell<i64>, change_duration: Cell<i64>,
    finished_listeners: ArrayList, listener_assigned: Cell<bool>, supports_change_animations: Cell<bool>,
    pending_removals: ArrayList, pending_additions: ArrayList, pending_moves: ArrayList, pending_changes: ArrayList,
    additions: ArrayList, moves: ArrayList, changes: ArrayList,
    add_animations: ArrayList, move_animations: ArrayList, remove_animations: ArrayList, change_animations: ArrayList,
}
impl DefaultItemAnimator {
    pub fn new() -> Result<Self, CallbackFailure> {
        let finished_listeners = ArrayList::new()?;
        let pending_removals = ArrayList::new()?; let pending_additions = ArrayList::new()?;
        let pending_moves = ArrayList::new()?; let pending_changes = ArrayList::new()?;
        let additions = ArrayList::new()?; let moves = ArrayList::new()?; let changes = ArrayList::new()?;
        let add_animations = ArrayList::new()?; let move_animations = ArrayList::new()?;
        let remove_animations = ArrayList::new()?; let change_animations = ArrayList::new()?;
        Ok(Self { add_duration: Cell::new(120), remove_duration: Cell::new(120), move_duration: Cell::new(250), change_duration: Cell::new(250),
            finished_listeners, listener_assigned: Cell::new(false), supports_change_animations: Cell::new(true),
            pending_removals, pending_additions, pending_moves, pending_changes, additions, moves, changes,
            add_animations, move_animations, remove_animations, change_animations })
    }
    pub fn set_listener_assigned(&self, value: bool) { self.listener_assigned.set(value); }
    pub fn is_running(&self) -> Result<bool, CallbackFailure> {
        Ok(self.pending_additions.size()? != 0 || self.pending_changes.size()? != 0 || self.pending_moves.size()? != 0
            || self.pending_removals.size()? != 0 || self.move_animations.size()? != 0 || self.remove_animations.size()? != 0
            || self.add_animations.size()? != 0 || self.change_animations.size()? != 0 || self.moves.size()? != 0
            || self.additions.size()? != 0 || self.changes.size()? != 0)
    }
    pub fn end_animations(&self) -> Result<(), CallbackFailure> {
        for list in [&self.pending_moves, &self.pending_removals, &self.pending_additions, &self.pending_changes] {
            if list.size()? != 0 { return Err(unpaired()); }
        }
        self.pending_changes.clear()?;
        if !self.is_running()? { return Ok(()); }
        Err(unpaired())
    }
    pub fn run_pending_animations(&self)->Result<(),CallbackFailure>{
        let removals=self.pending_removals.size()?!=0;let moves=self.pending_moves.size()?!=0;
        let changes=self.pending_changes.size()?!=0;let additions=self.pending_additions.size()?!=0;
        if !removals&&!moves&&!changes&&!additions{return Ok(());}Err(unpaired())
    }
}
fn unpaired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "selected positive DefaultItemAnimator running-animation path is not paired")) }
