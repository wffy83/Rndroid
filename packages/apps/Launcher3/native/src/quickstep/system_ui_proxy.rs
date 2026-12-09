// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemUiProxy construction and the SystemUI/RecentTasks Binder pair.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod recent_tasks;
#[path = "system_ui_proxy/overview_connection.rs"]
mod overview_connection;
#[path = "system_ui_proxy/split_screen.rs"]
mod split_screen;
#[path="system_ui_proxy/cold_transitions.rs"] mod cold_transitions;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use native_message_client::{handler_with_callback, HandlerCallback, Message};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
struct ProxyFields{
    system_ui:Option<binder::SpIBinder>,
    system_ui_death:Option<binder::DeathRecipient>,
    system_ui_generation:u64,
    pip:Option<binder::SpIBinder>,_bubbles:Option<binder::SpIBinder>,
    _sysui_unlock_animation:Option<binder::SpIBinder>,split_screen:Option<binder::SpIBinder>,
    _one_handed:Option<binder::SpIBinder>,shell_transitions:Option<binder::SpIBinder>,
    remote_transitions:Vec<(native_remote_transition_client::RemoteTransition,
        native_remote_transition_client::TransitionFilter)>,
    starting_window:Option<binder::SpIBinder>,_recent_tasks:Option<binder::SpIBinder>,
    _back_animation:Option<binder::SpIBinder>,_desktop_mode:Option<binder::SpIBinder>,_unfold_animation:Option<binder::SpIBinder>,
    _pip_animation_listener:Option<Arc<crate::quickstep::views::pinned_stack_animation_listener::PinnedStackAnimationListener>>,_bubbles_listener:Option<native_application_abi::LocalFieldValue>,
    split_screen_listener:Option<Arc<super::top_task_tracker::TopTaskTracker>>,
    _starting_window_listener:Option<Arc<crate::quickstep_transition_manager::StartingWindowListener>>,
    _launcher_unlock_animation_controller:Option<native_application_abi::LocalFieldValue>,
    recent_tasks_listener:Option<Arc<super::recent_tasks_list::RecentListener>>,
    _unfold_animation_listener:Option<native_application_abi::LocalFieldValue>,_original_transaction_token:Option<binder::SpIBinder>,
    _back_to_launcher_callback:Option<Arc<crate::quickstep::launcher_back_animation_controller::BackCallback>>,
    _back_to_launcher_runner:Option<Arc<crate::quickstep::launcher_back_animation_controller::BackRunner>>,_drag_and_drop:Option<binder::SpIBinder>,
    last_shelf_height:i32,last_shelf_visible:bool,last_keep_clear_height:i32,last_keep_clear_visible:bool,
    last_system_ui_flags:i32,
}
struct AsyncCallback{proxy:Weak<SystemUiProxy>}
pub(crate) struct SystemUiProxy{
    fields:Mutex<ProxyFields>,
    same:Weak<SystemUiProxy>,
    context:InwardApplicationContext,
    async_handler:OnceCell<Handler>,
    recents_pending_intent:OnceCell<Option<native_pending_intent_sdk::PendingIntent>>,
}
impl SystemUiProxy{
    /// Original INSTANCE.get(launcher): only a cold get evaluates the incoming
    /// Activity's getApplicationContext virtual call. A cached hit repeats none.
    pub fn get_for_launcher(launcher:&std::rc::Rc<crate::launcher::Launcher>)
        ->Result<Arc<Self>,CallbackFailure>{
        let fields=crate::image::class_fields()?;
        if let Some(value)=fields.system_ui_proxy_no_create(){return Ok(value);}
        let application=launcher.base.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context=application.into_inward(&fields.application_source_binding()?)?;
        fields.system_ui_proxy(&context)
    }
    /// Original MainThreadInitializedObject provider; only its existing get()
    /// performs the original off-MAIN submit/get. This body starts no thread.
    pub fn new(context:InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{unsafe{
        let this=Arc::new_cyclic(|same|{
            Self{fields:Mutex::new(ProxyFields::default()),same:same.clone(),
                context:context.clone(),async_handler:OnceCell::new(),
                recents_pending_intent:OnceCell::new()}
        });
        let executors=crate::image::class_fields()?.executors(&context)?;
        let callback=Arc::new(AsyncCallback{proxy:Arc::downgrade(&this)});
        let handler = handler_with_callback(Some(&executors.ui_helper.queue()), callback, context.source_binding())?;
        this.async_handler.set(handler).unwrap_or_else(|_|unreachable!("same original final Handler"));
        let intent=native_intent_sdk::Intent::new()?;
        let application=context.rooted()?;
        let package=application.as_abi().package_name();
        intent.set_package(Some(&package.to_utf16_vec()))?;
        let pending=native_pending_intent_sdk::PendingIntent::get_activity(application.as_abi(),0,Some(&intent),
            (1<<25)|(1<<24)|(1<<3))?;
        this.recents_pending_intent.set(pending).unwrap_or_else(|_|unreachable!("same original final pending Intent"));
        Ok(this)
    }}
    pub fn is_active(&self)->bool{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).system_ui.is_some()
    }
    pub fn last_system_ui_state_flags(&self)->i32{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_system_ui_flags
    }
    pub fn notify_prioritized_rotation(&self, rotation: i32) -> Result<(), CallbackFailure> {
        self.send_system_ui(native_systemui_overview_wire::SystemUiEvent::PrioritizedRotation(rotation))
    }
    /// Original Message.obtain(asyncHandler, what, visible, height). The
    /// absent cold endpoint suppresses work only INSIDE the actual callback.
    pub fn set_shelf_height(&self,visible:bool,height:i32)->Result<(),CallbackFailure>{
        self.post_height(1,visible,height)
    }
    pub fn set_launcher_keep_clear_area_height(&self,visible:bool,height:i32)->Result<(),CallbackFailure>{
        self.post_height(2,visible,height)
    }
    fn post_height(&self,what:i32,visible:bool,height:i32)->Result<(),CallbackFailure>{
        let handler=self.async_handler.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let message=native_message_client::Message::obtain();
        message.set_target(Some(handler));message.set_what(what);
        message.set_arg1(i32::from(visible));message.set_arg2(height);
        let application=self.context.rooted()?;
        let _=message.send_to_handler_with_source(handler,&application.application_reference())?;
        Ok(())
    }
    pub fn set_home_rotation_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.send_system_ui(native_systemui_overview_wire::SystemUiEvent::HomeRotationEnabled(enabled))
    }
    pub fn set_pip_animation_listener(&self,listener:Option<Arc<crate::quickstep::views::pinned_stack_animation_listener::PinnedStackAnimationListener>>)
        ->Result<(),CallbackFailure>{
        let endpoint=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pip.clone();
        if endpoint.is_some(){return Err(crate::boundary("SystemUiProxy real nonnull IPip.setPipAnimationListener transaction is not paired"));}
        // The original nullable endpoint suppresses only its IPC, never the
        // final listener assignment. The listener owns its own captures.
        let old=std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._pip_animation_listener,listener);
        drop(old);Ok(())
    }
    fn handle_message_async(&self,what:i32,arg1:i32,arg2:i32)->Result<bool,CallbackFailure>{
        match what{
            1|2=>{
                let (pip,needed)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let visible=arg1!=0;
                    (fields.pip.clone(),if what==1{visible!=fields.last_shelf_visible||arg2!=fields.last_shelf_height}
                        else{visible!=fields.last_keep_clear_visible||arg2!=fields.last_keep_clear_height})};
                // Original absent IPip suppresses its call and dedup state
                // assignments; do not mark a nonexistent endpoint connected.
                if pip.is_some()&&needed{return Err(crate::boundary(
                    "SystemUiProxy selected nonnull IPip height transaction is not paired"));}
                Ok(true)
            },
            _=>Ok(false),
        }
    }
}
impl HandlerCallback for AsyncCallback {
    fn handle_message(&self, message: &Message) -> Result<bool, CallbackFailure> {
        let proxy = self.proxy.upgrade().ok_or_else(|| crate::boundary(
            "SystemUiProxy callback escaped its original Application source"))?;
        let args = message.scalars();
        proxy.handle_message_async(args.what, args.arg1, args.arg2)
    }
}
