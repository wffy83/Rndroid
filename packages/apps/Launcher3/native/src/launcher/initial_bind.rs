// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher.java's first-bind/preDraw/draw handoff on the original Launcher.
//! No bind is synthesized and no draw is requested as evidence of completion.
use super::{Launcher,first_draw};
use crate::{logging::startup_latency_logger::Event,
    util::{int_set::IntSet,runnable_list::RunnableList,view_on_draw_executor::ViewOnDrawExecutor}};
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;

/// Original `Boolean.FALSE::booleanValue` method-reference instance. Its only
/// captured Android object is CoreOj's canonical FALSE, not this Launcher or a
/// View. The original mOnInitialBindListener field and VTO retain this SAME
/// instance, so remove receives precisely the object originally added.
pub(super) struct InitialBindBlocker {
    receiver: native_boolean_client::Boolean,
}

impl native_view_client::PreDrawAction for InitialBindBlocker {
    fn pre_draw(&self) -> Result<bool, CallbackFailure> {
        self.receiver.boolean_value()
    }
}

impl Launcher {
    /// Original onCreate point AFTER Tracker/restore/reapply: logging precedes
    /// addCallbacksAndLoad, which may synchronously bind through these SAME
    /// callbacks. Its returned boolean, not a local model-ready guess, selects
    /// the original false pre-draw listener assignment.
    pub(crate) fn start_initial_model_load(&self,internal_state_handled:bool)->Result<(),CallbackFailure>{
        self.startup_latency_logger()?.log_workspace_load_start_time();
        let callback=self.model_callbacks.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !self.model()?.add_callbacks_and_load(callback)?&&!internal_state_handled{
            let value=Rc::new(InitialBindBlocker{receiver:native_boolean_client::Boolean::value_of(false)});
            let old=self.on_initial_bind_listener.replace(Some(value));drop(old);
        }
        Ok(())
    }
    /// Original distinct onCreate point AFTER setContentView/Compose setup.
    /// Null is checked at this point, after any synchronous initial bind has
    /// had a chance to remove the field. There is no synthetic pre-draw call.
    pub(crate) fn install_initial_bind_barrier(&self)->Result<(),CallbackFailure>{
        let listener=self.on_initial_bind_listener.borrow().clone();
        if let Some(listener) = listener {
            self.root_view()?.rooted()?.view().view_tree_observer()?.add_pre_draw_action(listener)?;
        }
        Ok(())
    }
    /// Original weak current publication occurs only at this onCreate site,
    /// after the Holder starts and before restoreState/Model load. A following
    /// constructor/lifecycle failure does not erase the accepted prefix.
    pub(crate) fn handle_tracker_create(&self,activity:&native_application_abi::ActivityCallbackArgument)->Result<bool,CallbackFailure>{
        // The lifecycle request carries this SAME ActivityCallbackReference,
        // already rooted by Frame before invoking the actual APP component.
        self.class_statics.activity_tracker()?.handle_create(&self.same_instance()?,activity)
    }
    /// Called only at the matching original onDestroy point, never by a failed
    /// onCreate RAII guard or by the native allocation's final destructor.
    pub(crate) fn handle_tracker_destroy(&self)->Result<(),CallbackFailure>{
        self.class_statics.activity_tracker()?.on_activity_destroyed(self)
    }
    /// Original clearPendingBinds retains the field through cancel; failure
    /// does not execute its later null assignment or silent AppsStore clear.
    pub fn clear_pending_binds(&self)->Result<(),CallbackFailure>{
        let pending=self.pending_executor.borrow().clone();
        if let Some(pending)=pending{
            unsafe{pending.cancel()?;}
            self.replace_pending_executor(None,None)?;
            self.apps_view()?.acquire_on_owner()?.fields().apps_store()?.disable_defer_updates_silently(
                crate::all_apps::all_apps_store::DEFER_UPDATES_NEXT_DRAW);
        }
        Ok(())
    }
    pub fn clear_pending_executor(&self,executor:&Rc<ViewOnDrawExecutor>)->Result<(),CallbackFailure>{
        self.replace_pending_executor(None,Some(executor))
    }
    fn replace_pending_executor(&self,value:Option<Rc<ViewOnDrawExecutor>>,expected:Option<&Rc<ViewOnDrawExecutor>>)
        ->Result<(),CallbackFailure>{
        let retired={let mut current=self.pending_executor.borrow_mut();
            if expected.map_or(false,|expected|!current.as_ref().map_or(false,|old|Rc::ptr_eq(old,expected))){return Ok(());}
            std::mem::replace(&mut *current,value)};
        drop(retired);Ok(())
    }
    pub fn on_initial_bind_complete(&self,bound_pages:IntSet,pending_tasks:Rc<RunnableList>,
        workspace_item_count:i32,is_bind_sync:bool)->Result<(),CallbackFailure>{
        // Quickstep always appends this original lambda BEFORE entering the
        // Launcher superclass, including when its nullable controller is null.
        let capture=(super::lifecycle::ActivityCapture::new(self)?,self.activity_source()?.rooted()?);
        pending_tasks.add(Some(Box::new(move||{
            let (activity,_source)=&capture;
            activity.call(|activity|{
                if activity.unfold_animation_controller.borrow().is_some(){
                    return Err(crate::boundary("Quickstep nonnull unfold registered-view update is not paired"));
                }Ok(())
            })
        })))?;
        *self.binding_fields.synchronously_bound_pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=bound_pages;
        *self.binding_fields.pages_to_bind_synchronously.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=IntSet::new();

        self.clear_pending_binds()?;
        let executor=ViewOnDrawExecutor::new(pending_tasks.clone())?;
        self.replace_pending_executor(Some(executor.clone()),None)?;
        if !self.is_in_state(crate::launcher_state::LauncherState::AllApps)?{
            // Original same AppsStore bit and task; this does not create an
            // empty apps list or flush it before the real first Workspace draw.
            self.apps_view()?.acquire_on_owner()?.fields().apps_store()?.enable_defer_updates(
                crate::all_apps::all_apps_store::DEFER_UPDATES_NEXT_DRAW);
            let capture=(super::lifecycle::ActivityCapture::new(self)?,self.activity_source()?.rooted()?);
            pending_tasks.add(Some(Box::new(move||{
                let (owner,_source)=&capture;
                owner.call(|owner|{
                    owner.apps_view()?.acquire_on_owner()?.fields().apps_store()?.disable_defer_updates(
                        crate::all_apps::all_apps_store::DEFER_UPDATES_NEXT_DRAW)
                })
            })))?;
        }

        let listener=self.on_initial_bind_listener.borrow().clone();
        if let Some(listener)=listener{
            self.root_view()?.rooted()?.view().view_tree_observer()?.remove_pre_draw_action(listener)?;
            let previous=self.on_initial_bind_listener.borrow_mut().take();drop(previous);
        }

        unsafe{executor.on_load_animation_completed()?;executor.attach_to(&self.same_instance()?)?;}
        native_trace_client::async_trace_end(1<<12,Some("DisplayWorkspaceFirstFrame"),0);
        let logger=self.startup_latency_logger()?;
        logger.log_cardinality(workspace_item_count).log_end(if is_bind_sync{
            Event::WorkspaceLoaderSync}else{Event::WorkspaceLoaderAsync});

        let root=self.root_view()?.rooted()?;
        let main=crate::image::class_fields()?.executors(self.application_context())?.main.handler().clone();
        first_draw::add(&root,logger,self.activity_source()?,&main)
    }
}
