// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SplitSelectStateController cold construction and real predicates.
//! Context/controller backedges are weak inward fields of the SAME Launcher graph.
use super::{split_select_data_holder::SplitSelectDataHolder,split_animation_controller::SplitAnimationController,
    app_pairs_controller::AppPairsController};
use crate::{launcher::Launcher,statemanager::state_manager::StateManager,logging::stats_log_manager::StatsLogManager,
    statehandlers::depth_controller::DepthController,
    quickstep::{recents_model::RecentsModel,system_ui_proxy::SystemUiProxy}};
use native_activity_client::ActivitySource;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure,Handler};
use std::{cell::RefCell,rc::{Rc,Weak},sync::Arc};
pub struct SplitSelectStateController{
    context:Weak<Launcher>,context_source:ActivitySource,
    _handler:Handler,_model:Arc<RecentsModel>,_stats:Arc<StatsLogManager>,_proxy:Arc<SystemUiProxy>,
    _state_manager:Rc<StateManager>,_depth_controller:Option<Rc<DepthController>>,
    animation:RefCell<Option<SplitAnimationController>>,pairs:RefCell<Option<AppPairsController>>,
    data:RefCell<Option<SplitSelectDataHolder>>,legacy:RefCell<Legacy>,
}
struct Legacy{
    initial_stage_position:i32,initial_task_id:i32,second_task_id:i32,
    item_info:Option<Reference>,initial_intent:Option<native_intent_sdk::Intent>,initial_user:Option<Reference>,
    second_intent:Option<native_intent_sdk::Intent>,second_pending_intent:Option<Reference>,second_user:Option<Reference>,
    recents_animation_running:bool,animate_current_task_dismissal:bool,dismissing_from_split_pair:bool,
    launching_task_view:Option<native_view_client::ViewWeak>,split_event:Option<Reference>,
    first_floating_task_view:Option<native_view_client::ViewWeak>,
}
impl SplitSelectStateController{
    pub(crate) fn new(activity:&Rc<Launcher>,handler:&Handler,state:Rc<StateManager>,depth:Option<Rc<DepthController>>,
        stats:Arc<StatsLogManager>,proxy:Arc<SystemUiProxy>,model:Arc<RecentsModel>)->Result<Rc<Self>,CallbackFailure>{
        let source=activity.activity_source()?;
        let this=Rc::new(Self{context:Rc::downgrade(activity),context_source:source,
            _handler:handler.clone(),_model:model,_stats:stats,_proxy:proxy,_state_manager:state,_depth_controller:depth,
            animation:RefCell::new(None),pairs:RefCell::new(None),data:RefCell::new(None),legacy:RefCell::new(Legacy{
                // Original mInitialStagePosition has the Java zero default;
                // DataHolder has its separate explicit UNDEFINED=-1 default.
                initial_stage_position:0,initial_task_id:-1,second_task_id:-1,item_info:None,initial_intent:None,initial_user:None,
                second_intent:None,second_pending_intent:None,second_user:None,recents_animation_running:false,
                animate_current_task_dismissal:false,dismissing_from_split_pair:false,launching_task_view:None,
                split_event:None,first_floating_task_view:None})});
        *this.animation.borrow_mut()=Some(SplitAnimationController::new(Rc::downgrade(&this)));
        *this.pairs.borrow_mut()=Some(AppPairsController::new(this.context.clone(),this.context_source.clone(),Rc::downgrade(&this)));
        *this.data.borrow_mut()=Some(SplitSelectDataHolder::new(this.context.clone(),this.context_source.clone()));
        Ok(this)
    }
    fn refactored(&self)->Result<bool,CallbackFailure>{
        let launcher=self.context.upgrade().ok_or_else(||crate::boundary("SplitSelect controller escaped its original Activity field root"))?;
        crate::config::feature_flags::FeatureFlags::enable_split_launch_data_refactor(launcher.application_context())
    }
    pub fn is_split_select_active(&self)->Result<bool,CallbackFailure>{if self.refactored()?{
        Ok(self.data.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_split_select_active())
    }else{let state=self.legacy.borrow();Ok(state.initial_set()&&!state.second_set())}}
    pub fn is_both_split_apps_confirmed(&self)->Result<bool,CallbackFailure>{if self.refactored()?{
        Ok(self.data.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_both_split_apps_confirmed())
    }else{let state=self.legacy.borrow();Ok(state.initial_set()&&state.second_set())}}
    pub fn initial_task_id(&self)->Result<i32,CallbackFailure>{if self.refactored()?{
        Ok(self.data.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.initial_task_id())
    }else{Ok(self.legacy.borrow().initial_task_id)}}
    pub fn second_task_id(&self)->Result<i32,CallbackFailure>{if self.refactored()?{
        Ok(self.data.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.second_task_id())
    }else{Ok(self.legacy.borrow().second_task_id)}}
    pub fn reset_state(&self)->Result<(),CallbackFailure>{if self.refactored()?{
        self.data.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reset_state();}
        let mut state=self.legacy.borrow_mut();state.initial_task_id = -1;state.initial_intent=None;state.second_task_id = -1;
        state.second_intent=None;state.initial_user=None;state.second_user=None;state.initial_stage_position = -1;
        state.recents_animation_running=false;state.launching_task_view=None;state.item_info=None;state.split_event=None;
        state.animate_current_task_dismissal=false;state.dismissing_from_split_pair=false;state.second_pending_intent=None;Ok(())
    }
}
impl Legacy{
    fn initial_set(&self)->bool{self.initial_task_id != -1||self.initial_intent.is_some()}
    fn second_set(&self)->bool{self.second_task_id != -1||self.second_intent.is_some()||self.second_pending_intent.is_some()}
}
