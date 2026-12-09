// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual Launcher -> Quickstep onCreate stack. Each original statement
//! completes before the next assignment/registration. Failure preserves that
//! exact prefix; neither this entry nor a Rust Drop synthesizes onDestroy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Launcher;
use crate::{launcher_state::LauncherState,logging::startup_latency_logger::Event,
    model::bg_data_model::PackageUserKey,popup::popup_data_provider::{PopupDataProvider,NotificationDotsChangeListener},
    util::screen_on_tracker::ScreenOnListener};
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use crate::util::system_ui_controller::SystemUiControllerOwner;

// Cold-start detail is opt-in through Android's existing per-tag log setting.
static CREATION_DETAILS: once_cell::sync::Lazy<bool> = once_cell::sync::Lazy::new(||
    native_log_output::is_loggable("LauncherCreateDiag", 3));

pub(crate) fn creation_details_enabled() -> bool { *CREATION_DETAILS }

#[cold]
#[inline(never)]
fn log_creation_marker(message: &str) {
    const TAG: [u16; 18] = native_utf16::ascii_utf16(b"LauncherCreateDiag");
    let mut buffer = [0; 64];
    let message = native_utf16::encode_utf16_in(message, &mut buffer);
    let _ = native_log_output::info_nullable(native_log_output::MAIN, Some(&TAG), Some(&message));
}

/// Original callback stage for detailed startup diagnostics.
pub(crate) fn creation_diagnostic_marker(message: &str) {
    if creation_details_enabled() {
        log_creation_marker(message);
    }
}

static SETUP_DIAGNOSTIC_ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SETUP_DIAGNOSTIC_REMAINING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn begin_setup_diagnostic(){
    use std::sync::atomic::Ordering::Relaxed;
    if creation_details_enabled() && !SETUP_DIAGNOSTIC_ARMED.swap(true,Relaxed){
        SETUP_DIAGNOSTIC_REMAINING.store(22,Relaxed);
    }
}
/// Six complete setup groups plus five subdivisions; no object reads or lazy work.
pub(super) fn setup_diagnostic_marker(phase:&str){
    use std::sync::atomic::Ordering::Relaxed;
    if SETUP_DIAGNOSTIC_REMAINING.fetch_update(Relaxed,Relaxed,
        |remaining|if remaining==0{None}else{Some(remaining-1)}).is_ok(){
        creation_diagnostic_marker(phase);
    }
}

pub(super) struct DeferredCall{
    activity:ActivityCapture,overlay:bool,token:native_handler_runtime::CallbackToken,
}
impl native_handler_runtime::RunnableAction for DeferredCall {
    fn run(&self) -> Result<(), CallbackFailure> {
        self.activity.call(|activity| unsafe {
            if self.overlay { activity.check_overlay_still_deferred() }
            else { activity.handle_deferred_resume() }
        })
    }
}

/// Original method-reference capture. The same resident Activity issuer roots
/// this original allocation before MAIN use; an API envelope is not its id.
pub(super) struct ActivityCapture{source:ActivitySource,address:usize}
impl ActivityCapture{
    pub(super) fn source(&self)->&ActivitySource{&self.source}
    pub(super) fn new(activity:&Launcher)->Result<Self,CallbackFailure>{
        Ok(Self{source:activity.activity_source()?,address:activity as *const Launcher as usize})
    }
    pub(super) fn call<T>(&self,call:impl FnOnce(&Launcher)->Result<T,CallbackFailure>)->Result<T,CallbackFailure>{
        let _source=self.source.rooted()?;
        if !native_handler_runtime::Looper::is_current_main_thread(){
            return Err(crate::boundary("Launcher callback used outside its original MAIN owner"));
        }
        let result=unsafe{call(&*(self.address as *const Launcher))};
        result
    }
}
struct DotsListener(ActivityCapture);
impl NotificationDotsChangeListener for DotsListener{
    fn activity_source(&self)->Option<ActivitySource>{Some(self.0.source.clone())}
    fn on_dots_updated(&self,updated:&dyn Fn(&PackageUserKey)->Result<bool,CallbackFailure>)->Result<(),CallbackFailure>{
        self.0.call(|activity|unsafe{activity.update_notification_dots(updated)})
    }
}
pub(super) struct ScreenListener(ActivityCapture);
impl ScreenOnListener for ScreenListener{
    fn on_screen_on_changed(&self,on:bool)->Result<(),CallbackFailure>{
        self.0.call(|activity|unsafe{activity.on_screen_on_changed(on)})
    }
}
struct UserChanged(ActivityCapture);
impl crate::pm::user_cache::OnUserChangeListener for UserChanged{
    fn run(&self)->Result<(),CallbackFailure>{
        self.0.call(|activity|unsafe{activity.state_manager()?.go_to_state(LauncherState::Normal)})
    }
}
struct SleepCheck{activity:ActivityCapture,layer:native_view_client::ViewWeak,state:LauncherState,
    children:i32,token:native_handler_runtime::CallbackToken}
impl native_handler_runtime::RunnableAction for SleepCheck {
    fn run(&self) -> Result<(), CallbackFailure> {
        self.activity.call(|activity| {
            if !activity.state_manager()?.is_in_stable_state(self.state)
                || self.layer.rooted()?.view().alpha()? < 1.0
                || self.layer.rooted()?.view().child_count()? != self.children {
                activity.on_ui_changed_while_sleeping()?;
            }
            Ok(())
        })
    }
}

impl Launcher{
    pub(crate) fn hotseat_prediction_controller(&self)->Result<std::rc::Rc<crate::hybridhotseat::hotseat_prediction_controller::HotseatPredictionController>,CallbackFailure>{
        self.hotseat_prediction_controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn handle_activity_result(&self,_request:i32,_result:i32,_data:Option<&native_intent_sdk::Intent>)->Result<(),CallbackFailure>{
        Err(crate::boundary("selected Launcher active request result is outside cold Home"))
    }
    pub(crate) fn on_stop(&self)->Result<(),CallbackFailure>{
        // StatefulActivity captures these actual values BEFORE BaseActivity's
        // superclass/flag updates, even when no sleep check is later posted.
        let layer=self.drag_layer()?.rooted()?;
        let active=self.is_user_active();let state=self.state_manager()?.state();
        let children=layer.view().child_count()?;
        unsafe { self.remove_activity_flags(1|16) }?;self.force_invisible.set(0);
        self.base.on_stop()?;
        self.system_ui_controller()?.update(crate::util::system_ui_controller::UI_STATE_FULLSCREEN_TASK,0)?;
        if !self.base.is_changing_configurations()?{unsafe { self.state_manager()?.move_to_rest_state() }?;}
        self.on_trim_memory(20)?;
        if active{
            let task=std::rc::Rc::new(SleepCheck{activity:ActivityCapture::new(self)?,layer:layer.weak_binding()?,
                state,children,token:native_handler_runtime::CallbackToken::new()});
            let _ignored = layer.view().post_local_in_source(task.clone(), task.token, &task.layer, &[])?;
        }
        if self.defer_overlay_callbacks.get(){self.check_overlay_still_deferred()?;}else{
            self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_stopped(self);
        }
        crate::views::activity_context::hide_keyboard(self)?;
        self.log_stop_and_resume(false)?;
        self.app_widget_holder()?.set_activity_started(false)?;
        let popup=self.popup_data_provider()?;
        crate::notification::notification_listener::NotificationListener::remove_notifications_changed_listener(Some(&popup))?;
        self.class_statics.floating_icon_fields.reset_icon_load_result()
    }
    pub(crate) fn on_trim_memory(&self,level:i32)->Result<(),CallbackFailure>{
        self.base.on_trim_memory(level)?;
        if level>=20{let _ignored=native_sqlite_runtime_client::release_memory();}
        crate::quickstep::recents_model::RecentsModel::get(&self.base.constructor_context()?)?.on_trim_memory(level)
    }
    pub(crate) fn on_ui_changed_while_sleeping(&self) -> Result<(), CallbackFailure> {
        let source = self.activity_source()?.task_reference()?;
        let retirement = source.clone();
        self.class_statics.executors_static()?.ui_helper.execute(
            crate::util::looper_executor::Runnable::new(move || {
                native_systemui_shared::activity_manager_wrapper::invalidate_home_task_snapshot(Some(&retirement))
            }), source.shared_source())
    }
    pub(crate) unsafe fn on_screen_on_changed(&self,on:bool)->Result<(),CallbackFailure>{
        if !on&&self.pending_request_args.borrow().is_none(){
            if self.state_manager()?.state()!=LauncherState::Normal{self.on_ui_changed_while_sleeping()?;}
            unsafe { self.state_manager()?.go_to_state(LauncherState::Normal) }?;
        }
        if !on{unsafe { self.with_overview_panel(|overview,view|overview.finish_recents_animation(view,true,None)) }?;}
        Ok(())
    }
    pub(crate) fn on_post_create(&self,state: Option<&native_application_abi::ActivitySavedState>)->Result<(),CallbackFailure>{self.base.on_post_create(state)}
    pub(crate) fn on_post_resume(&self)->Result<(),CallbackFailure>{self.base.on_post_resume()}
    pub(crate) unsafe fn on_new_intent(&self, intent: &native_intent_sdk::Intent) -> Result<(), CallbackFailure> {
        const BROUGHT_TO_FRONT: i32 = 0x0040_0000;
        const FLOATING_VIEW_TYPES: i32 = (1 << 22) - 1;
        let already_home = self.root_view()?.rooted()?.view().has_window_focus()?
            && intent.flags()? & BROUGHT_TO_FRONT == 0;
        let state = self.state_manager()?;
        let move_to_default = already_home && state.state() == LauncherState::Normal
            && self.top_open_floating_view(FLOATING_VIEW_TYPES)?.is_none();
        let action = intent.get_action()?.map(|value| String::from_utf16_lossy(&value));
        let handled = self.class_statics.activity_tracker()?.handle_new_intent(&self.same_instance()?)?;
        match action.as_deref() {
            Some("android.intent.action.MAIN") => {
                let started = self.is_started();
                if !handled {
                    self.close_open_floating_views(started, FLOATING_VIEW_TYPES)?;
                    if state.state() != LauncherState::Normal {
                        unsafe { state.go_to_state(LauncherState::Normal) }?;
                    }
                    if !already_home {
                        let apps = self.apps_view()?.acquire_on_owner()?;
                        unsafe { apps.fields().reset_for_home(apps.view(), started) }?;
                    }
                    if move_to_default {
                        let workspace = self.workspace()?.acquire_on_owner()?;
                        workspace.fields().post_default_page(workspace.view())?;
                    }
                }
                self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .hide_overlay(started && self.force_invisible.get() == 0);
            }
            Some("launcher.intent_action_all_apps_toggle") if state.is_in_stable_state(LauncherState::AllApps) => {
                unsafe { state.go_to_state_with_animation(LauncherState::Normal, already_home, None) }?;
            }
            Some("android.intent.action.ALL_APPS" | "launcher.intent_action_all_apps_toggle") => {
                self.close_open_floating_views(true, FLOATING_VIEW_TYPES)?;
                unsafe { state.go_to_state_with_animation(LauncherState::AllApps, already_home, None) }?;
            }
            Some("android.intent.action.SHOW_WORK_APPS") => {
                return Err(crate::boundary("Launcher Home Intent work profile tab selection"));
            }
            _ => {}
        }
        let commands = self.overview_commands.borrow().clone();
        if let Some(commands) = commands { commands.clear_pending_commands()?; }
        Ok(())
    }
    pub(crate) fn on_pause(&self)->Result<(),CallbackFailure>{
        if self.unfold_animation_controller.borrow().is_some(){
            return Err(crate::boundary("Quickstep nonnull unfold animation onPause is not paired"));
        }
        crate::model::item_install_queue::ItemInstallQueue::get(self.application_context())?.pause_model_push(1);
        unsafe { self.remove_activity_flags(2|4) }?;
        self.base.on_pause()?;
        self.system_ui_controller()?.update(crate::util::system_ui_controller::UI_STATE_FULLSCREEN_TASK,0)?;
        self.drag_controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.cancel_drag()?;
        self.last_touch_up_time.set(-1);
        {
            let bar = self.drop_target_bar()?.acquire_on_owner()?;
            bar.fields().animate_to_visibility(bar.view(), false)?;
        }
        if !self.defer_overlay_callbacks.get(){
            self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_paused(self);
        }
        self.app_widget_holder()?.set_activity_resumed(false)
    }
    pub(crate) fn on_destroy(&self)->Result<(),CallbackFailure>{
        let state = self.state_manager()?;
        if state.is_in_transition() {
            state.cancel_animation()?;
        }
        unsafe { self.app_transition_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_activity_destroyed() }?;
        if self.unfold_transition_provider.borrow().is_some(){
            return Err(crate::boundary("Quickstep nonnull unfold provider destruction is not paired"));
        }
        self.tis_bind_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_destroy()?;
        if self.taskbar_manager.borrow().is_some(){
            return Err(crate::boundary("Quickstep bound Taskbar clearActivity is not paired"));
        }
        if self.unfold_animation_controller.borrow().is_some(){
            return Err(crate::boundary("Quickstep nonnull unfold animation destruction is not paired"));
        }
        unsafe { self.destroy_base_activity() }?;
        self.handle_tracker_destroy()?;
        let screen=self.screen_on_listener.get().cloned().map(|value|value as Arc<dyn ScreenOnListener>);
        self.class_statics.screen_on_tracker(self.application_context())?.remove_listener(&screen)?;
        {
            let workspace = self.workspace()?.acquire_on_owner()?;
            unsafe { workspace.fields().remove_folder_listeners(workspace.view()) }?;
        }
        self.unregister_overlay_plugin()?;
        let callback=self.model_callbacks.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.model()?.remove_callbacks(&callback)?;
        self.rotation_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.destroy()?;
        if let Err(error)=self.app_widget_holder()?.stop_listening(){
            if !native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::NullPointer){return Err(error);}
            let readout=native_throwable_sdk::failure_throwable(&error).ok_or_else(||error.clone())?;
            native_log_output::write_failure_throwable_nullable(native_log_output::MAIN,5,
                Some(&"Launcher".to_utf16_vec()),
                Some(&"problem while stopping AppWidgetHost during Launcher destruction".to_utf16_vec()), &readout)?;
        }
        self.app_widget_holder()?.destroy()?;
        native_text_key_listener_client::release_default()?;
        self.clear_pending_binds()?;
        self.remove_idp_change_listener()?;
        self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_destroyed(self);
        self.user_changed_registration.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.close()?;
        self.hotseat_prediction_controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.destroy()?;
        self.split_keyboard_controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_destroy()?;
        let capture=self.view_capture.borrow().clone();
        if let Some(capture)=capture{unsafe { capture.close() }?;}
        Ok(())
    }
    pub(crate) fn on_deferred_resumed(&self)->Result<(),CallbackFailure>{
        self.log_stop_and_resume(true)?;
        crate::model::item_install_queue::ItemInstallQueue::get(self.application_context())?.resume_model_push(1)?;
        self.model()?.validate_model_data_on_resume()?;
        let popup=self.popup_data_provider()?;
        crate::notification::notification_listener::NotificationListener::add_notifications_changed_listener(Some(&popup))?;
        crate::all_apps::discovery_bounce::DiscoveryBounce::show_for_home_if_needed(&self.same_instance()?)?;
        self.app_widget_holder()?.set_activity_resumed(true)?;
        self.handle_pending_activity_request()
    }
    fn handle_pending_activity_request(&self)->Result<(),CallbackFailure>{
        if self.pending_activity_request_code.get()!=-1
            &&self.state_manager()?.state()==LauncherState::Normal&&self.activity_flags.get()&4!=0{
            return Err(crate::boundary("Quickstep active pending Activity request cancellation/ProxyActivityStarter is not paired"));
        }Ok(())
    }
    pub(crate) fn on_enter_animation_complete(&self)->Result<(),CallbackFailure>{
        self.base.on_enter_animation_complete()?;
        self.rotation_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_current_transition_request(0)?;
        if !crate::utilities::Utilities::get()?.atleast_s{self.close_open_floating_views(false,1<<13)?;}
        crate::quickstep::recents_model::RecentsModel::get(&self.base.constructor_context()?)?
            .thumbnail_cache()?.high_res_loading_state().set_visible(true)
    }
    pub(crate) unsafe fn on_window_focus_changed(&self,focused:bool)->Result<(),CallbackFailure>{
        self.base.on_window_focus_changed(focused)?;
        if focused{unsafe { self.add_activity_flags(8) }}else{unsafe { self.remove_activity_flags(8) }}
    }
    fn log_stop_and_resume(&self,resume:bool)->Result<(),CallbackFailure>{
        if self.pending_executor.borrow().is_some(){return Ok(());}
        let page = {
            let workspace = self.workspace()?.acquire_on_owner()?;
            if workspace.fields().is_overlay_shown() { -1 } else { workspace.fields().paged.current_page() }
        };
        self.stats_log_manager()?.log_launcher_stop_resume(resume,page,self.state_manager()?.state().stats_log_ordinal()?)
    }
    unsafe fn finish_quickstep_creation(&self,state: Option<&native_application_abi::ActivitySavedState>)->Result<(),CallbackFailure>{
        if crate::utilities::Utilities::get()?.atleast_u
            &&crate::config::feature_flags::FeatureFlags::enable_back_swipe_launcher_animation(self.application_context())?{
            return Err(crate::boundary("Quickstep enabled back-swipe ApplicationInfo mutation is not paired"));
        }
        self.check_pending_split_state(state)?;
        let depth=self.depth_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.add_depth_multi_window_listener(&depth)?;
        let config=native_systemui_unfold::ResourceUnfoldTransitionConfig::new();
        if config.is_enabled()?{
            return Err(crate::boundary("Quickstep enabled unfold transition progress provider is not paired"));
        }
        if crate::config::feature_flags::FeatureFlags::continuous_view_tree_capture(self.application_context())?{
            let capture=unsafe { self.class_statics.view_capture(&self.base.constructor_context()?)?
                .start_capture(&self.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?) }?;
            let old=self.view_capture.replace(Some(std::rc::Rc::new(unsafe { capture.into_member() })));
            drop(old);
        }
        self.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.add_private_flags(1<<9)
    }
    pub(crate) fn depth_controller(&self)->Option<std::rc::Rc<crate::statehandlers::depth_controller::DepthController>>{
        self.depth_controller.borrow().clone()
    }
    pub(crate) fn actions_view(&self)->Result<native_view_client::ViewMember<
        crate::quickstep::views::overview_actions_view::OverviewActionsView>,CallbackFailure>{
        self.views.borrow().actions.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn overview_panel(&self) -> Result<native_view_client::OwnedView<
        crate::quickstep::views::recents_view::RecentsView>, CallbackFailure> {
        use crate::quickstep::views::recents_view::CLASS;
        CLASS.own(self.overview_panel_result()?)?.ok_or_else(||
            native_throwable_sdk::class_cast_message(None))
    }
    pub(crate) fn with_overview_panel<R>(&self, call: impl FnOnce(
        &crate::quickstep::views::recents_view::RecentsView, &native_view_client::View,
    ) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let panel = self.overview_panel()?;
        call(panel.fields(), panel.view())
    }
    /// Preserve getOverviewPanel's actual accepted result for a local Java
    /// receiver whose subsequent calls must keep that same original object.
    pub(crate) fn overview_panel_result(&self)->Result<native_view_client::ViewResult,CallbackFailure>{
        let member=self.overview_panel_member().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        member.rooted()
    }
    pub(crate) fn is_started(&self)->bool{self.activity_flags.get()&1!=0}
    pub(crate) fn has_been_resumed(&self)->bool{self.activity_flags.get()&2!=0}
    pub(crate) fn is_user_active(&self)->bool{self.activity_flags.get()&16!=0}
    /// BaseActivity clears USER_ACTIVE before the inherited empty leave callback.
    pub(crate) unsafe fn on_user_leave_hint(&self) -> Result<(), CallbackFailure> {
        const ACTIVITY_STATE_USER_ACTIVE: i32 = 1 << 4;
        unsafe { self.remove_activity_flags(ACTIVITY_STATE_USER_ACTIVE) }
    }
    pub(crate) unsafe fn add_activity_flags(&self,bits:i32)->Result<(),CallbackFailure>{
        self.activity_flags.set(self.activity_flags.get()|bits);unsafe { self.on_activity_flags_changed(bits) }
    }
    pub(crate) unsafe fn remove_activity_flags(&self,bits:i32)->Result<(),CallbackFailure>{
        self.activity_flags.set(self.activity_flags.get()&!bits);unsafe { self.on_activity_flags_changed(bits) }
    }
    unsafe fn on_activity_flags_changed(&self,bits:i32)->Result<(),CallbackFailure>{
        if bits&1!=0{
            self.depth_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_activity_started(self.is_started())?;
        }
        if bits&2!=0&&self.taskbar_ui_controller.borrow().is_some(){
            return Err(crate::boundary("Quickstep bound Taskbar resumed/paused callback is not paired"));
        }
        // BaseActivity.onActivityFlagsChanged is empty in this source tree.
        if bits&(4|1|16|64)!=0{self.on_state_or_resume_changing(self.activity_flags.get()&64==0)?;}
        Ok(())
    }
    fn on_state_or_resume_changing(&self,in_transition:bool)->Result<(),CallbackFailure>{
        let state=self.state_manager()?.state();
        if self.is_started(){
            let profile=self.device_profile()?;
            let active=self.activity_flags.get()&32!=0;
            let visible=matches!(state,LauncherState::Normal|LauncherState::Overview)
                &&(active||self.is_user_active())&&!profile.is_vertical_bar_layout();
            let proxy=crate::quickstep::system_ui_proxy::SystemUiProxy::get_for_launcher(&self.same_instance()?)?;
            if self.class_statics.pip_keep_clear_algorithm()?{
                let height=profile.layout().hotseat_bar_size_px;
                proxy.set_launcher_keep_clear_area_height(visible,height)?;
            }else{let height=profile.layout().hotseat_bar_size_px;proxy.set_shelf_height(visible,height)?;}
        }
        if state==LauncherState::Normal&&!in_transition{
            self.with_overview_panel(|overview,_|{overview.set_swipe_down_should_launch_app(false);Ok(())})?;
        }Ok(())
    }

    pub(crate) fn on_configuration_changed(&self,
        configuration: &native_configuration_client::Configuration) -> Result<(), CallbackFailure> {
        self.base.on_configuration_changed(configuration)?;
        self.update_activity_theme()?;
        self.on_state_or_resume_changing(false)
    }
    pub(crate) unsafe fn on_launcher_state_start(&self, state: LauncherState)
        -> Result<(), CallbackFailure> {
        if self.deferred_resume_pending.get() {
            unsafe { self.handle_deferred_resume() }?;
        }
        if matches!(state, LauncherState::Overview | LauncherState::AllApps) {
            self.close_open_floating_views(!state.is_non_interactive()?, crate::abstract_floating_view::TYPE_ALL)?;
        }
        if self.defer_overlay_callbacks.get() {
            unsafe { self.post_deferred_call(true) }?;
        }
        unsafe { self.add_activity_flags(1 << 6) }?;
        unsafe {
            self.workspace()?.acquire_on_owner()?.fields().paged.page_indicator()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_should_auto_hide(true)
        }?;
        self.on_drag_layer_hierarchy_changed()
    }

    pub(crate) unsafe fn on_launcher_state_end(&self, state: LauncherState)
        -> Result<(), CallbackFailure> {
        self.app_widget_holder()?.set_state_is_normal(state == LauncherState::Normal)?;
        self.workspace()?.rooted()?.view().set_clip_children(true)?;
        self.finish_auto_cancel_action_mode()?;
        unsafe { self.remove_activity_flags(1 << 6) }?;
        if state == LauncherState::Normal {
            crate::model::item_install_queue::ItemInstallQueue::get(self.application_context())?
                .resume_model_push(4)?;
            self.rotation_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_current_state_request(0)?;
        }
        self.handle_pending_activity_request()?;
        match state {
            LauncherState::Hint => {
                unsafe { self.state_manager()?.go_to_state(LauncherState::Normal) }?;
                let workspace = self.workspace()?.acquire_on_owner()?;
                if workspace.fields().paged.next_page() != 0 {
                    workspace.fields().post_default_page(workspace.view())?;
                }
                Ok(())
            }
            LauncherState::QuickSwitchFromHome => unsafe { self.with_overview_panel(|overview, view| {
                let manager = self.state_manager()?;
                let Some(card) = overview.task_at(view, 0)? else {
                    return manager.go_to_state(LauncherState::Normal);
                };
                if overview.launch_task_card(&card, None)? {
                    manager.move_to_rest_state()
                } else {
                    manager.go_to_state(LauncherState::Overview)
                }
            }) },
            _ => Ok(()),
        }
    }
    pub(crate) fn on_start(&self)->Result<(),CallbackFailure>{
        crate::util::trace_helper::begin_section("Launcher.onStart",crate::util::trace_helper::FLAG_UI_EVENT);
        unsafe { self.add_activity_flags(1) }?;
        self.base.on_start()?;
        // BaseDraggingActivity's original nullable run-once callback is read
        // AFTER super; no callback is installed by the cold construction path.
        if self.on_start_callback.borrow().is_some(){
            return Err(crate::boundary("BaseDraggingActivity nonnull run-once start callback is not paired"));
        }
        if !self.defer_overlay_callbacks.get(){
            self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_started(self);
        }
        self.app_widget_holder()?.set_activity_started(true)?;
        crate::util::trace_helper::end_section();Ok(())
    }
    unsafe fn set_resumed(&self)->Result<(),CallbackFailure>{
        if self.class_statics.desktop_task_fields.mode_supported()?{
            let controller=self.desktop_visibility_controller.borrow().clone();
            if let Some(controller)=controller{
                if controller.are_freeform_tasks_visible()&&!controller.is_gesture_in_progress(){return Ok(());}
            }
        }
        unsafe { self.add_activity_flags(2|16) }?;unsafe { self.remove_activity_flags(32) }
    }
    pub(crate) fn on_resume(&self)->Result<(),CallbackFailure>{
        crate::util::trace_helper::begin_section("Launcher.onResume",crate::util::trace_helper::FLAG_UI_EVENT);
        unsafe { self.set_resumed() }?;
        self.base.on_resume()?;
        self.on_resume_callbacks.execute_all_and_clear()?;
        // StatefulActivity schedules the SAME Runnable as an asynchronous
        // Message after its superclass; it does not invoke deferred resume.
        unsafe { self.post_deferred_call(false) }?;
        if self.defer_overlay_callbacks.get(){unsafe { self.post_deferred_call(true) }?;}
        else{self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_resumed(self);}
        self.remove_all_drag_views()?;
        crate::util::trace_helper::end_section();
        if self.unfold_animation_controller.borrow().is_some(){
            return Err(crate::boundary("Quickstep nonnull unfold animation onResume is not paired"));
        }Ok(())
    }
    unsafe fn post_deferred_call(&self,overlay:bool)->Result<(),CallbackFailure>{
        let slot=if overlay{&self.deferred_overlay}else{&self.deferred_resume};
        let callback=slot.get_or_try_init(||Ok::<_,CallbackFailure>(Arc::new(DeferredCall{
            activity:ActivityCapture::new(self)?,overlay,token:native_handler_runtime::CallbackToken::new()})))?;
        self.handler.remove_callbacks(callback.token,None);
        let source = self.activity_source()?.rooted_shared()?;
        let runnable = native_handler_runtime::runnable_abi::SharedRunnable::new(callback.clone(), callback.token, &[]);
        let message = native_message_client::Message::obtain_with_shared_runnable(Some(&self.handler), &runnable, &source)?;
        message.set_asynchronous(true);
        let _ = message.send_to_handler_with_source(&self.handler, source.as_reference())?;
        Ok(())
    }
    unsafe fn handle_deferred_resume(&self)->Result<(),CallbackFailure>{
        if self.has_been_resumed()&&!self.state_manager()?.state().is_non_interactive()?{
            unsafe { self.add_activity_flags(4) }?;
            self.on_deferred_resumed()?;
            self.deferred_resume_pending.set(false);
        }else{self.deferred_resume_pending.set(true);}Ok(())
    }
    fn check_overlay_still_deferred(&self)->Result<(),CallbackFailure>{
        if !self.defer_overlay_callbacks.get(){return Ok(());}
        if self.is_started()&&(!self.has_been_resumed()||self.state_manager()?.state().is_non_interactive()?){return Ok(());}
        self.defer_overlay_callbacks.set(false);
        let overlay=self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.is_started(){overlay.on_started(self);}
        if self.has_been_resumed(){overlay.on_resumed(self);}else{overlay.on_paused(self);}
        if !self.is_started(){overlay.on_stopped(self);}Ok(())
    }
    fn remove_all_drag_views(&self)->Result<(),CallbackFailure>{
        let layer=self.drag_layer()?.rooted()?;
        let mut index=layer.view().child_count()?.wrapping_sub(1);
        while index>=0{
            let child=layer.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if crate::views::declared_view::is_drag_view(&child)?{layer.view().remove_view(Some(child.view()))?;}
            index=index.wrapping_sub(1);
        }Ok(())
    }
    /// Native Activity image's real onCreate virtual. The incoming activity
    /// lease is the same publisher's lifecycle receiver and remains through CF.
    pub(crate) unsafe fn on_create(&self,state: Option<&native_application_abi::ActivitySavedState>,activity:&native_application_abi::ActivityCallbackArgument)->Result<(),CallbackFailure>{
        self.begin_launcher_creation()?;
        unsafe { self.create_base_activity(state) }?;
        unsafe { self.create_launcher_model_fields() }?;
        self.initialize_accessibility_delegate()?;
        self.initialize_drag_controller()?;
        self.initialize_all_apps_transition_controller()?;
        self.initialize_state_manager()?;
        self.initialize_onboarding_prefs()?;
        self.initialize_search_config();
        // This is the original virtual: the Quickstep tail executes before
        // Holder/Popup/Tracker, not after base onCreate has completed.
        begin_setup_diagnostic();
        // The fixed-device first-process diagnostic records this original boundary.
        log_creation_marker("setup_views.enter");
        unsafe { self.setup_quickstep_views() }?;
        creation_diagnostic_marker("setup_views.return");
        creation_diagnostic_marker("app_widget_holder.enter");
        unsafe { self.initialize_app_widget_holder() }?;
        creation_diagnostic_marker("app_widget_holder.return");
        creation_diagnostic_marker("popup_data_provider.enter");
        self.initialize_popup_data_provider()?;
        creation_diagnostic_marker("popup_data_provider.return");
        creation_diagnostic_marker("restore_and_reapply.enter");
        creation_diagnostic_marker("restore.tracker.enter");
        let handled=self.handle_tracker_create(activity)?;
        creation_diagnostic_marker("restore.tracker.return");
        creation_diagnostic_marker("restore.bundle.enter");
        unsafe { self.restore_launcher_state(state,handled) }?;
        creation_diagnostic_marker("restore.bundle.return");
        creation_diagnostic_marker("restore.reapply.enter");
        unsafe { self.state_manager()?.reapply_state_from_completed_activity(false,activity) }?;
        creation_diagnostic_marker("restore.reapply.return");
        creation_diagnostic_marker("restore.pages.enter");
        self.restore_synchronously_bound_pages(state)?;
        creation_diagnostic_marker("restore.pages.return");
        creation_diagnostic_marker("restore_and_reapply.return");
        creation_diagnostic_marker("initial_model_load.enter");
        self.start_initial_model_load(handled)?;
        creation_diagnostic_marker("initial_model_load.return");
        creation_diagnostic_marker("content_view_and_insets.enter");
        creation_diagnostic_marker("content.default_keys.enter");
        self.base.set_default_key_mode(3)?;
        creation_diagnostic_marker("content.default_keys.return");
        creation_diagnostic_marker("content.root.enter");
        let root=self.root_view()?.rooted()?;
        creation_diagnostic_marker("content.root.return");
        creation_diagnostic_marker("content.set_content_view.enter");
        self.base.set_content_view(Some(root.view()))?;
        creation_diagnostic_marker("content.set_content_view.return");
        creation_diagnostic_marker("content.compose.enter");
        unsafe { crate::views::compose_initializer::init_compose(self) }?;
        creation_diagnostic_marker("content.compose.return");
        creation_diagnostic_marker("content.bind_barrier.enter");
        self.install_initial_bind_barrier()?;
        creation_diagnostic_marker("content.bind_barrier.return");
        creation_diagnostic_marker("content.dispatch_insets.enter");
        crate::launcher_root_view::begin_insets_diagnostic();
        crate::launcher_root_view::insets_diagnostic_marker("insets.receiver.enter");
        {
            let root = self.root_view()?.acquire_on_owner()?;
            crate::launcher_root_view::insets_diagnostic_marker("insets.receiver.return");
            root.fields().dispatch_insets(root.view())?;
        }
        creation_diagnostic_marker("content.dispatch_insets.return");
        creation_diagnostic_marker("content_view_and_insets.return");
        creation_diagnostic_marker("launcher_registrations.enter");
        self.register_screen_listener()?;
        let context=self.base.constructor_context()?;
        let dark=crate::util::themes::attr_boolean(&context,crate::r::ISWORKSPACEDARKTEXT)?;
        self.system_ui_controller()?.update_light(crate::util::system_ui_controller::UI_STATE_BASE_WINDOW,dark)?;
        if self.extension_callbacks.borrow().is_some(){
            return Err(crate::boundary("Launcher extension onCreate callback is outside this selected product"));
        }
        self.initialize_default_overlay()?;
        self.rotation_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.initialize()?;
        crate::util::trace_helper::end_section();
        let command:crate::pm::user_cache::UserChangeCommand=Arc::new(UserChanged(ActivityCapture::new(self)?));
        let close=self.class_statics.user_cache(self.application_context())?.add_user_change_listener(Some(command))?;
        let old=self.user_changed_registration.replace(Some(close));drop(old);
        if crate::utilities::Utilities::get()?.atleast_r{
            self.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_soft_input_mode(0x30)?;
        }
        self.base.set_title_resource(crate::r::HOME_SCREEN)?;
        self.startup_latency_logger()?.log_end(Event::ActivityOnCreate);
        creation_diagnostic_marker("launcher_registrations.return");
        creation_diagnostic_marker("quickstep_tail.enter");
        // Quickstep's override begins only after the complete Launcher
        // superclass has returned successfully, including title and trace.
        let result=unsafe { self.finish_quickstep_creation(state) };
        if result.is_ok(){creation_diagnostic_marker("quickstep_tail.return");}
        result
    }
    fn initialize_popup_data_provider(&self)->Result<(),CallbackFailure>{
        let callback=Arc::new(DotsListener(ActivityCapture::new(self)?));
        let provider=Arc::new(PopupDataProvider::new(callback)?);
        let old=self.popup_data_provider.replace(Some(provider));drop(old);Ok(())
    }
    fn register_screen_listener(&self)->Result<(),CallbackFailure>{
        let listener=self.screen_on_listener.get_or_try_init(||ActivityCapture::new(self).map(|capture|Arc::new(ScreenListener(capture))))?.clone();
        self.class_statics.screen_on_tracker(self.application_context())?.add_listener(Some(listener))
    }
}
