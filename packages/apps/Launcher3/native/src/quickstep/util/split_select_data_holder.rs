// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SplitSelectDataHolder cold fields and state predicates.
//! No launch, PendingIntent conversion or split animation is selected here.
use native_application_abi::Reference;
use native_activity_client::ActivitySource;
use std::{cell::RefCell,rc::Weak};
use crate::launcher::Launcher;
const INVALID_TASK_ID:i32=-1;
const STAGE_POSITION_UNDEFINED:i32=-1;
pub struct SplitSelectDataHolder {
    _context:Weak<Launcher>,_context_source:ActivitySource,
    state:RefCell<State>,
}
struct State {
    initial_stage_position:i32,initial_task_id:i32,second_task_id:i32,
    initial_user:Option<Reference>,second_user:Option<Reference>,
    initial_intent:Option<native_intent_sdk::Intent>,second_intent:Option<native_intent_sdk::Intent>,
    second_pending_intent:Option<Reference>,item_info:Option<Reference>,split_event:Option<Reference>,
    initial_shortcut:Option<Reference>,second_shortcut:Option<Reference>,initial_pending_intent:Option<Reference>,
}
impl SplitSelectDataHolder {
    pub(super) fn new(context:Weak<Launcher>,source:ActivitySource)->Self{Self{_context:context,_context_source:source,
        state:RefCell::new(State{initial_stage_position:STAGE_POSITION_UNDEFINED,initial_task_id:INVALID_TASK_ID,
            second_task_id:INVALID_TASK_ID,initial_user:None,second_user:None,initial_intent:None,second_intent:None,
            second_pending_intent:None,item_info:None,split_event:None,initial_shortcut:None,second_shortcut:None,initial_pending_intent:None})}}
    pub fn is_split_select_active(&self)->bool{let state=self.state.borrow();state.initial_set()&&!state.second_set()}
    pub fn is_both_split_apps_confirmed(&self)->bool{let state=self.state.borrow();state.initial_set()&&state.second_set()}
    pub fn initial_task_id(&self)->i32{self.state.borrow().initial_task_id}
    pub fn second_task_id(&self)->i32{self.state.borrow().second_task_id}
    pub fn reset_state(&self){let mut state=self.state.borrow_mut();
        state.initial_stage_position=STAGE_POSITION_UNDEFINED;state.initial_task_id=INVALID_TASK_ID;state.second_task_id=INVALID_TASK_ID;
        state.initial_user=None;state.second_user=None;state.initial_intent=None;state.second_intent=None;state.second_pending_intent=None;
        state.item_info=None;state.split_event=None;state.initial_shortcut=None;state.second_shortcut=None;
        // Original resetState deliberately does NOT assign initialPendingIntent.
    }
}
impl State {
    fn initial_set(&self)->bool{self.initial_task_id!=INVALID_TASK_ID||self.initial_intent.is_some()}
    fn second_set(&self)->bool{self.second_task_id!=INVALID_TASK_ID||self.second_intent.is_some()||self.second_pending_intent.is_some()}
}
