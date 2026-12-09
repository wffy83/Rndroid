// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StateManager’s original StateHandler array and its retained handler objects.
use super::{StateHandler, StateManager};
use crate::{
    all_apps::all_apps_transition_controller::AllAppsTransitionController,
    anim::pending_animation::PendingAnimation,
    launcher::{creation_diagnostic_marker, Launcher},
    launcher_state::LauncherState,
    quickstep::recents_view_state_controller::RecentsViewStateController,
    statehandlers::depth_controller::DepthController,
    states::state_animation_config::StateAnimationConfig,
    workspace::Workspace,
};
use native_activity_client::source_abi::FieldStoreRoot;
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewMember;
use std::{cell::RefCell, rc::Rc};

pub(super) enum Handler {
    AllApps(Rc<AllAppsTransitionController>),
    Workspace(ViewMember<Workspace>),
    Depth(Rc<DepthController>),
    Recents(Rc<RecentsViewStateController>),
}

impl Handler {
    pub(super) unsafe fn apply(&self, state: LauncherState) -> Result<(), CallbackFailure> {
        match self {
            Self::AllApps(handler) => unsafe { handler.set_state(state) },
            Self::Workspace(handler) => unsafe { handler.acquire_on_owner()?.fields().set_state(state) },
            Self::Depth(handler) => unsafe { handler.set_state(state) },
            Self::Recents(handler) => unsafe { handler.set_state(state) },
        }
    }

    pub(super) unsafe fn animate(&self, state: LauncherState, config: &StateAnimationConfig,
        pending: &mut PendingAnimation) -> Result<(), CallbackFailure> {
        match self {
            Self::AllApps(handler) => unsafe { handler.animate_state(state, config, pending) },
            Self::Workspace(handler) => unsafe { handler.acquire_on_owner()?.fields().animate_state(state, config, pending) },
            Self::Depth(handler) => unsafe { handler.animate_state(state, config, pending) },
            Self::Recents(handler) => unsafe { handler.animate_state(state, config, pending) },
        }
    }
}

pub(super) struct Handlers {
    array: RefCell<Option<Rc<[Handler]>>>,
}

impl Handlers {
    pub fn new() -> Self { Self { array: RefCell::new(None) } }

    pub fn get(&self, activity: &Rc<Launcher>, _source: &FieldStoreRoot)
        -> Result<Rc<[Handler]>, CallbackFailure> {
        if let Some(array) = self.array.borrow().clone() { return Ok(array); }

        // The workspace View retains its original Context through publication
        // and retirement of the partial array on any error.
        let workspace_view;
        let mut handlers = Vec::new();
        handlers.try_reserve_exact(4).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        handlers.push(Handler::AllApps(activity.all_apps_controller()?));
        workspace_view = activity.workspace()?.acquire_on_owner()?;
        handlers.push(Handler::Workspace(workspace_view.member()));
        handlers.push(Handler::Depth(activity.depth_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?));
        handlers.push(Handler::Recents(RecentsViewStateController::new(activity)?));

        let array: Rc<[Handler]> = handlers.into();
        let old = self.array.replace(Some(array.clone()));
        drop(old);
        Ok(array)
    }
}

impl StateManager{
    pub unsafe fn reapply_state(&self,cancel_current_animation:bool)->Result<(),CallbackFailure>{
        unsafe { self.reapply_state_internal(cancel_current_animation,None) }
    }
    /// Same original reapply, using its real onCreate caller's completed root.
    /// # Safety
    /// Original MAIN. completed_activity is the independently rooted lifecycle
    /// capability for this manager's SAME weak Activity, including dynamic
    /// fields and APP code, not a base, snapshot or borrowed field loan.
    pub(crate) unsafe fn reapply_state_from_completed_activity(&self,cancel_current_animation:bool,
        completed_activity:&native_application_abi::ActivityCallbackArgument)->Result<(),CallbackFailure>{
        unsafe { self.reapply_state_internal(cancel_current_animation,Some(completed_activity)) }
    }
    unsafe fn reapply_state_internal(&self,cancel_current_animation:bool,
        completed_activity:Option<&native_application_abi::ActivityCallbackArgument>)->Result<(),CallbackFailure>{
        let was_in_animation=self.is_in_transition();
        if cancel_current_animation{
            self.cancel_state_elements()?;
            self.cancel_animation()?;
        }
        if !self.is_in_transition(){
            let activity=self._activity.upgrade().ok_or_else(||crate::boundary("StateManager same Activity retired"))?;
            creation_diagnostic_marker("reapply.source.enter");
            let source=match completed_activity{
                Some(completed)=>FieldStoreRoot::from_completed_activity(completed),
                None=>unsafe { activity.activity_source()?.field_store_root() }?,
            };
            creation_diagnostic_marker("reapply.source.return");
            creation_diagnostic_marker("reapply.handlers_get.enter");
            let array=self.handlers.get(&activity, &source)?;
            creation_diagnostic_marker("reapply.handlers_get.return");
            for (diagnostic_index,handler) in array.iter().enumerate(){
                // Only the original four fixed slots emit labels. Extra slots
                // still run the identical business apply, without more events.
                let diagnostic_markers=match diagnostic_index{
                    0=>Some(("reapply.handler0_all_apps.enter","reapply.handler0_all_apps.return")),
                    1=>Some(("reapply.handler1_workspace.enter","reapply.handler1_workspace.return")),
                    2=>Some(("reapply.handler2_depth.enter","reapply.handler2_depth.return")),
                    3=>Some(("reapply.handler3_recents.enter","reapply.handler3_recents.return")),
                    _=>None,
                };
                if let Some((enter,_))=diagnostic_markers{creation_diagnostic_marker(enter);}
                unsafe { handler.apply(self.state.get()) }?;
                if let Some((_,returned))=diagnostic_markers{creation_diagnostic_marker(returned);}
            }
            if was_in_animation {
                unsafe { self.transition_end(&activity, self.state.get()) }?;
            }
        }Ok(())
    }
    pub fn is_in_stable_state(&self,state:LauncherState)->bool{
        self.state.get()==state&&self.current_stable_state.get()==state
            &&self.config._target_state.get().map_or(true,|target|target==state)
    }
    pub unsafe fn go_to_state(&self,state:LauncherState)->Result<(),CallbackFailure>{
        unsafe { self.go_to_state_with_completion(state, None) }
    }
    pub unsafe fn move_to_rest_state(&self)->Result<(),CallbackFailure>{
        let activity=self._activity.upgrade().ok_or_else(||crate::boundary("StateManager same Activity retired"))?;
        let _animated=activity.force_invisible.get()==0&&activity.is_started();
        if self.is_in_transition() && self.config._user_controlled.get(){return Ok(());}
        if self.state.get().should_disable_restore()?{
            unsafe { self.go_to_state(self.rest_state()) }?;
            self.last_stable_state.set(self._base_state);
        }Ok(())
    }
    pub(super) fn cancel_state_elements(&self)->Result<(),CallbackFailure>{
        for index in 0..2{
            let animator=self._atomic_animation_factory._state_element_animators.borrow()[index].clone();
            if let Some(animator)=animator{animator.as_value_animator().cancel()?;}
        }Ok(())
    }
}
