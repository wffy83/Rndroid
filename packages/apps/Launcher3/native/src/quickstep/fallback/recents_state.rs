// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecentsState's original cold static identities/constructor flags. No state
//! transitions or FallbackActivity are constructed by these field initializers.
use std::sync::Arc;
#[derive(Clone,Copy)]
pub enum Kind{Base,Modal,BackgroundApp,Launcher}
pub struct RecentsState{pub ordinal:i32,pub flags:i32,pub kind:Kind}
pub struct RecentsStateClassFields{
    states:once_cell::sync::OnceCell<[Arc<RecentsState>;6]>,
}
impl RecentsStateClassFields{
    pub fn new()->Self{Self{states:once_cell::sync::OnceCell::new()}}
    pub fn states(&self)->&[Arc<RecentsState>;6]{self.states.get_or_init(||{
        let state=|ordinal,flags,kind|Arc::new(RecentsState{ordinal,flags,kind});
        // BaseState reserves bits 0/1; its getFlag(n) is 1<<(n+2).
        let modal=1<<2;let clear_all=1<<3;let full_screen=1<<4;let actions=1<<5;
        let grid=1<<6;let scrim=1<<7;let live_tile=1<<8;let overview=1<<9;let splash=1<<10;
        let disable_restore=1<<1;let non_interactive=1;let close_popups=1<<7;
        [state(0,disable_restore|clear_all|actions|grid|scrim|live_tile|overview,Kind::Base),
            state(1,disable_restore|clear_all|actions|modal|grid|scrim|live_tile|overview,Kind::Modal),
            state(2,disable_restore|non_interactive|full_screen|overview|splash,Kind::BackgroundApp),
            state(3,0,Kind::Base),state(4,0,Kind::Launcher),
            state(5,grid|scrim|overview|close_popups|disable_restore,Kind::Base)]
    })}
}
