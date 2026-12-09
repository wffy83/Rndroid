// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original QuickstepLauncher.createAppWidgetHolder and the same inward
//! Launcher.mAppWidgetHolder. Neither callback owns an outward self-Activity.
use super::Launcher;
use crate::widget::launcher_widget_holder::{AppWidgetRemovedCallback,LauncherWidgetHolder};
use native_activity_client::ActivitySource;
use native_appwidget_host_client::InteractionHandler;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Both original callback instances keep the same actual Launcher field, not
/// a different Application or View substitute. Access occurs only on MAIN
/// after promoting this same constructor-issued Activity source.
struct Removed{source:ActivitySource,address:usize}
impl AppWidgetRemovedCallback for Removed{
    fn removed(&self,id:i32)->Result<(),CallbackFailure>{
        let _source=self.source.rooted()?;
        if !native_handler_runtime::Looper::is_current_main_thread(){
            return Err(crate::boundary("widget-removed callback outside its original MAIN"));
        }
        let launcher = unsafe { &*(self.address as *const Launcher) };
        let workspace = launcher.workspace()?.acquire_on_owner()?;
        unsafe { workspace.fields().remove_widget(workspace.view(), id) }
    }
}
/// Original QuickstepInteractionHandler's mLauncher backedge. Its interaction
/// method is not selected without a real HostView/RemoteViews; keep the actual
/// non-null interface allocation rather than substituting a null handler.
struct QuickstepInteractionHandler{_source:ActivitySource,_address:usize}
impl Launcher{
    /// Original method getter; caller's actual Activity source covers use.
    pub(crate) fn app_widget_holder(&self)->Result<Arc<LauncherWidgetHolder>,CallbackFailure>{
        self.widget_holder.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original override constructs one removed lambda and one actual
    /// QuickstepInteractionHandler, then invokes the selected Holder factory.
    pub(crate) fn create_app_widget_holder(&self)->Result<Arc<LauncherWidgetHolder>,CallbackFailure>{
        let same=self.same_instance()?;
        let source=self.activity_source()?;
        let address=std::rc::Rc::as_ptr(&same)as usize;
        let removed:Arc<dyn AppWidgetRemovedCallback>=Arc::new(Removed{source:source.clone(),address});
        let interaction = InteractionHandler::from_arc(Arc::new(QuickstepInteractionHandler {
            _source: source.clone(), _address: address,
        }));
        LauncherWidgetHolder::new_for_activity(&self.base.constructor_context()?,self.application_context(),
            source,Some(removed),Some(interaction))
    }
    pub(crate) unsafe fn initialize_app_widget_holder(&self)->Result<(),CallbackFailure>{
        // Original preceding field assignment is an unconditional helper
        // construction on this SAME incoming Activity, even with no widgets.
        let mut manager=Some(crate::widget::widget_manager_helper::WidgetManagerHelper::new_for_activity(&self.same_instance()?)?);
        let old=self.widget_manager.replace(manager.take());drop(old);
        let holder=self.create_app_widget_holder()?;
        let retired=self.widget_holder.replace(Some(holder));drop(retired);
        self.app_widget_holder()?.start_listening()
    }
}
