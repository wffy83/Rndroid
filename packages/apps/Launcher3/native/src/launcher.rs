// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected QuickstepLauncher's ONE native Activity allocation. The Rust
//! representation flattens its original Launcher/BaseActivity fields, not its
//! Android identity: image/factory metadata still names QuickstepLauncher.
mod device_profile_listeners;
mod binding;
mod activity_listener;
mod first_draw;
mod initial_bind;
mod profile;
mod view_fields;
mod setup_views;
mod bind_ui;
mod icon_callbacks;
mod constructors;
mod bind_items;
mod item_listeners;
mod widget_fields;
mod back;
mod base_lifecycle;
mod creation;
mod lifecycle;
mod saved_state;
pub(crate) use lifecycle::{creation_details_enabled, creation_diagnostic_marker};
mod class_statics;
mod hierarchy;
mod touch_controllers;
mod overlay;
pub(crate) use overlay::TaskbarOverlay;
pub(crate) mod multi_window;
pub(crate) mod resident;
pub(crate) use class_statics::LauncherStaticProperties;
pub use binding::{BindingFields, LauncherCallbacks, WorkspaceField};
use crate::{all_apps::launcher_all_apps_container_view::LauncherAllAppsContainerView,
    celllayout::cell_pos_mapper::CellPosMapper,
    device_profile::DeviceProfile, dragndrop::drag_layer::DragLayer,
    launcher_model::LauncherModel,
    launcher_root_view::LauncherRootView, logging::startup_latency_logger::StartupLatencyLogger,
    model::{bg_data_model::Callbacks, model_writer::ModelWriter},
    statemanager::stateful_activity::StatefulActivity,
    util::{runnable_list::RunnableList, system_ui_controller::{SystemUiController, SystemUiControllerOwner},
        view_on_draw_executor::ViewOnDrawExecutor},
    workspace::Workspace};
use native_activity_client::{Activity, ActivitySource};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use native_view_client::{action_mode::ActionModeMember, KeyedTag, ViewMember, ViewTagClass};
use once_cell::unsync::OnceCell;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}, sync::{Arc,Mutex}};
pub type CreatedLauncher=crate::util::activity_tracker::CreatedActivity<Launcher>;

/// Original Launcher view fields. Workspace lives in BindingFields.workspace;
/// that is the SAME field read by MODEL, not an additional UI mirror.
#[derive(Clone, Default)]
struct ViewFields {
    root: Option<ViewMember<LauncherRootView>>,
    drag_layer: Option<ViewMember<DragLayer>>,
    apps: Option<ViewMember<LauncherAllAppsContainerView>>,
    overview: Option<native_view_client::ViewMember>,
    hotseat: Option<ViewMember<crate::hotseat::Hotseat>>,
    drop_target_bar: Option<ViewMember<crate::drop_target_bar::DropTargetBar>>,
    scrim: Option<ViewMember<crate::views::scrim_view::ScrimView>>,
    actions:Option<ViewMember<crate::quickstep::views::overview_actions_view::OverviewActionsView>>,
}
pub struct Launcher {
    // Original whole Quickstep object: all aliases share this one hash slot.
    object_hash:std::sync::atomic::AtomicI32,
    pub(crate) base: Activity,
    pub(crate) self_weak: Weak<Self>,
    // This IS the original Application field, shared with the legal worker
    // inflation facet. No pairing-time value snapshot or second cache exists.
    application: Arc<once_cell::sync::OnceCell<InwardApplicationContext>>,
    resident:Arc<resident::LauncherResident>,
    class_statics: Arc<crate::image::LauncherClassStatics>,
    device_profile_change_listeners:crate::views::activity_context::DeviceProfileListeners,
    multi_window_listeners:multi_window::MultiWindowListeners,
    views: RefCell<Rc<ViewFields>>,
    pub(crate) binding_fields: Arc<BindingFields>,
    pub(crate) model_callbacks: RefCell<Option<Arc<dyn Callbacks>>>,
    pub(crate) activity_listener: RefCell<Option<Arc<activity_listener::ActivityListener>>>,
    // Original mSharedPrefs/mIconCache: not an extra strong AppState member
    // (Launcher.java's `app` is a local, never an Activity field/self-cycle).
    shared_prefs:RefCell<Option<native_shared_preferences_client::NativeSharedPreferences>>,
    icon_cache:RefCell<Option<Arc<crate::icons::icon_cache::IconCache>>>,
    // SAME original mModel, shared with the original MODEL Weak.get consumer;
    // no snapshot/cache of a MAIN RefCell is maintained beside this storage.
    pub(crate) model: Arc<Mutex<Option<Arc<LauncherModel>>>>,
    pub(crate) model_writer: RefCell<Option<Arc<ModelWriter>>>,
    widget_holder:RefCell<Option<Arc<crate::widget::launcher_widget_holder::LauncherWidgetHolder>>>,
    widget_manager:RefCell<Option<crate::widget::widget_manager_helper::WidgetManagerHelper>>,
    pub(crate) focus_handler: RefCell<Option<Rc<crate::keyboard::view_group_focus_helper::ViewGroupFocusHelper>>>,
    pub(crate) drag_controller: RefCell<Option<Rc<crate::dragndrop::launcher_drag_controller::LauncherDragController>>>,
    // Original BaseDraggingActivity.mCurrentActionMode; selection/action-mode
    // creation is a separate producer and must retain its original callbacks.
    current_action_mode: RefCell<Option<ActionModeMember>>,
    pub(crate) all_apps_controller: RefCell<Option<Rc<crate::all_apps::all_apps_transition_controller::AllAppsTransitionController>>>,
    state_manager:RefCell<Option<Rc<crate::statemanager::state_manager::StateManager>>>,
    accessibility_delegate:RefCell<Option<Rc<crate::accessibility::launcher_accessibility_delegate::LauncherAccessibilityDelegate>>>,
    popup_data_provider:RefCell<Option<Arc<crate::popup::popup_data_provider::PopupDataProvider>>>,
    pub(crate) pending_activity_result: RefCell<Option<crate::util::activity_result_info::ActivityResultInfo>>,
    pub(crate) all_apps_predictions: RefCell<Option<crate::model::bg_data_model::FixedContainerItems>>,
    base_search_config:RefCell<Option<Rc<crate::all_apps::base_search_config::BaseSearchConfig>>>,
    // Actual Quickstep nullable fields, populated only by its later successful
    // original TIS binding. Cold reads do not fabricate a Taskbar controller.
    taskbar_manager:RefCell<Option<Reference>>,
    taskbar_ui_controller:RefCell<Option<Reference>>,
    // Original Quickstep.mPendingSplitSelectInfo, independently nullable from
    // its activity-result/split-controller fields. Cold construction sets null.
    pending_split_select_info:RefCell<Option<Reference>>,
    // These actual Rc/Arc fields own the resident controllers. Reverse Activity
    // links are inward; escaping callbacks keep their controller's own source.
    // Do not mirror these fields in a second recursively published support graph.
    split_select_controller:RefCell<Option<Rc<crate::quickstep::util::split_select_state_controller::SplitSelectStateController>>>,
    split_keyboard_controller:RefCell<Option<Rc<crate::quickstep::util::split_with_keyboard_shortcut_controller::SplitWithKeyboardShortcutController>>>,
    split_workspace_controller:RefCell<Option<Rc<crate::quickstep::util::split_to_workspace_controller::SplitToWorkspaceController>>>,
    app_transition_manager:RefCell<Option<Arc<crate::quickstep_transition_manager::QuickstepTransitionManager>>>,
    depth_controller:RefCell<Option<Rc<crate::statehandlers::depth_controller::DepthController>>>,
    hotseat_prediction_controller:RefCell<Option<Rc<crate::hybridhotseat::hotseat_prediction_controller::HotseatPredictionController>>>,
    enable_widget_depth:Cell<bool>,
    view_capture:RefCell<Option<Rc<native_view_capture::CaptureHandle>>>,
    // Original optional LauncherCallbacks extension (not MODEL callbacks).
    extension_callbacks:RefCell<Option<Reference>>,
    screen_on_listener:OnceCell<Arc<lifecycle::ScreenListener>>,
    user_changed_registration:RefCell<Option<Arc<crate::pm::user_cache::UserChangeRegistration>>>,
    on_start_callback:RefCell<Option<Reference>>,
    defer_overlay_callbacks:Cell<bool>,
    deferred_resume_pending:Cell<bool>,
    deferred_resume:OnceCell<Arc<lifecycle::DeferredCall>>,
    deferred_overlay:OnceCell<Arc<lifecycle::DeferredCall>>,
    unfold_transition_provider:RefCell<Option<Reference>>,
    unfold_animation_controller:RefCell<Option<Reference>>,
    pending_request_args:RefCell<Option<Reference>>,
    pending_activity_request_code:Cell<i32>,
    desktop_visibility_controller:RefCell<Option<Rc<crate::statehandlers::desktop_visibility_controller::DesktopVisibilityController>>>,
    onboarding_prefs:RefCell<Option<Rc<crate::util::onboarding_prefs::OnboardingPrefs>>>,
    overlay_manager:RefCell<Option<Rc<overlay::DefaultOverlayManager>>>,
    overlay_plugin_listener:RefCell<std::sync::Weak<overlay::OverlayPluginListener>>,
    rotation_helper:RefCell<Option<Arc<crate::states::rotation_helper::RotationHelper>>>,
    pub(crate) view_cache: crate::util::view_cache::ViewCache,
    pub(crate) cell_pos_mapper: RefCell<Arc<CellPosMapper>>,
    pub(crate) system_ui: RefCell<Option<Rc<SystemUiController>>>,
    pub(crate) startup_logger: RefCell<Option<Rc<StartupLatencyLogger>>>,
    pub(crate) tis_bind_helper: RefCell<Option<Rc<crate::quickstep::util::tis_bind_helper::TISBindHelper>>>,
    pub(crate) overview_commands: RefCell<Option<Arc<crate::quickstep::overview_command_helper::OverviewCommandHelper>>>,
    stats_log_manager:RefCell<Option<Arc<crate::logging::stats_log_manager::StatsLogManager>>>,
    all_apps_session_log_id:RefCell<Option<Arc<crate::logging::instance_id::InstanceId>>>,
    pub(crate) pending_executor: RefCell<Option<Rc<ViewOnDrawExecutor>>>,
    on_initial_bind_listener: RefCell<Option<Rc<initial_bind::InitialBindBlocker>>>,
    pub(crate) on_resume_callbacks: Rc<RunnableList>,
    pub(crate) handler: Handler,
    pub(crate) old_configuration: RefCell<Option<native_configuration_client::Configuration>>,
    pub(crate) old_rotation: Cell<i32>,
    is_safe_mode_enabled:Cell<bool>,
    theme_res:Cell<u32>,
    wallpaper_color_listener:native_wallpaper_manager_client::LocalColorListener,
    pub(crate) activity_flags: Cell<i32>,
    pub(crate) force_invisible: Cell<i32>,
    pub(crate) last_touch_up_time:Cell<i64>,
    touch_in_progress: Cell<bool>,
    // Supplied by the same LoadedApk's createDeclaredView call before any View
    // operations escape. This is NOT a fabricated factory code argument/getter.
    
}
impl Launcher {
    /// This actual Launcher's original LoadedApk class-static fields; no lookup or new owner.
    pub(crate) fn class_statics(&self)->&Arc<crate::image::LauncherClassStatics>{&self.class_statics}
    /// TaskViewTouchController's FIRST captured getOverviewPanel result, not a new getter.
    pub(crate) fn overview_up_down_swipe_direction_of(member:&native_view_client::ViewMember)
        ->Result<crate::touch::single_axis_swipe_detector::Direction,CallbackFailure>{
        use crate::quickstep::util::recents_oriented_state::Handler;
        use crate::touch::single_axis_swipe_detector::Direction;
        let root = member.rooted()?;
        let view = crate::quickstep::views::recents_view::CLASS.own(root)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(match view.fields().get_paged_orientation_handler() {
            Handler::Portrait => Direction::Vertical,
            Handler::Landscape | Handler::Seascape => Direction::Horizontal,
        })
    }
    /// Original Activity() and StatefulActivity field initialization. No View,
    /// model, Application, loader or replacement Context is constructed here.
    pub fn new() -> Result<Rc<Self>, CallbackFailure> {
        let class_statics = crate::image::class_fields()?;
        class_statics.activity_tracker()?;
        class_statics.pip_keep_clear_algorithm()?;
        let base = Activity::new()?;
        let multi_window_listeners=multi_window::MultiWindowListeners::new();
        let device_profile_change_listeners=crate::views::activity_context::DeviceProfileListeners::new();
        let mapper = class_statics.cell_pos_mapper_fields.default_mapper();
        let handler = Handler::new_current()?;
        let application=Arc::new(once_cell::sync::OnceCell::new());
        let binding_fields=BindingFields::new();
        let resident=Arc::new(resident::LauncherResident::new(&base,application.clone(),binding_fields.clone())?);
        let view_cache=crate::util::view_cache::ViewCache::new();
        let on_resume_callbacks=Rc::new(RunnableList::default());
        Ok(Rc::new_cyclic(|same| Self { object_hash:std::sync::atomic::AtomicI32::new(0),base, self_weak: same.clone(), application,
            resident,
            class_statics, device_profile_change_listeners,multi_window_listeners,views: RefCell::new(Rc::new(ViewFields::default())),
            binding_fields, model_callbacks: RefCell::new(None),
            activity_listener: RefCell::new(None),shared_prefs:RefCell::new(None),icon_cache:RefCell::new(None),
            model: Arc::new(Mutex::new(None)),
            model_writer: RefCell::new(None),widget_holder:RefCell::new(None),widget_manager:RefCell::new(None), cell_pos_mapper: RefCell::new(mapper),
            focus_handler: RefCell::new(None), drag_controller: RefCell::new(None),
            current_action_mode:RefCell::new(None),
            all_apps_controller: RefCell::new(None),state_manager:RefCell::new(None),accessibility_delegate:RefCell::new(None),
            popup_data_provider:RefCell::new(None),tis_bind_helper:RefCell::new(None),
            overview_commands: RefCell::new(None),
            pending_activity_result: RefCell::new(None),
            all_apps_predictions: RefCell::new(None),base_search_config:RefCell::new(None),onboarding_prefs:RefCell::new(None),
            taskbar_manager:RefCell::new(None),taskbar_ui_controller:RefCell::new(None),
            pending_split_select_info:RefCell::new(None),
            split_select_controller:RefCell::new(None),split_keyboard_controller:RefCell::new(None),
            split_workspace_controller:RefCell::new(None),app_transition_manager:RefCell::new(None),
            depth_controller:RefCell::new(None),hotseat_prediction_controller:RefCell::new(None),
            enable_widget_depth:Cell::new(false),view_capture:RefCell::new(None),
            extension_callbacks:RefCell::new(None),screen_on_listener:OnceCell::new(),
            user_changed_registration:RefCell::new(None),
            on_start_callback:RefCell::new(None),defer_overlay_callbacks:Cell::new(false),
            deferred_resume_pending:Cell::new(false),deferred_resume:OnceCell::new(),deferred_overlay:OnceCell::new(),
            unfold_transition_provider:RefCell::new(None),unfold_animation_controller:RefCell::new(None),
            pending_request_args:RefCell::new(None),pending_activity_request_code:Cell::new(-1),
            desktop_visibility_controller:RefCell::new(None),
            overlay_manager:RefCell::new(None),overlay_plugin_listener:RefCell::new(std::sync::Weak::new()),
            rotation_helper:RefCell::new(None),
            view_cache,
            system_ui: RefCell::new(None), startup_logger: RefCell::new(None),
            stats_log_manager:RefCell::new(None),all_apps_session_log_id:RefCell::new(None),
            pending_executor: RefCell::new(None), on_initial_bind_listener: RefCell::new(None),
            on_resume_callbacks, handler,
            old_configuration: RefCell::new(None), old_rotation: Cell::new(0),
            is_safe_mode_enabled:Cell::new(false),theme_res:Cell::new(crate::r::STYLE_APPTHEME),
            wallpaper_color_listener:native_wallpaper_manager_client::LocalColorListener::new({
                let same=same.clone();move|_colors,_which,_user,_root|{
                    let activity=same.upgrade().ok_or_else(||CallbackFailure::new(ReleasedLauncher))?;
                    activity.update_activity_theme()
                }
            }),
            activity_flags: Cell::new(0), force_invisible: Cell::new(0),last_touch_up_time:Cell::new(-1), touch_in_progress: Cell::new(false) }))
    }
    pub(crate) fn same_instance(&self) -> Result<Rc<Self>, CallbackFailure> {
        self.self_weak.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedLauncher))
    }
    pub(crate) fn activity_source(&self) -> Result<ActivitySource, CallbackFailure> {
        self.base.inward_source().ok_or_else(|| CallbackFailure::new(LostActivityDeclaration))
    }
    /// Runs after original attach/Application.onCreate, not in Provider startup.
    fn initialize_application_context(&self) -> Result<(), CallbackFailure> {
        if self.application.get().is_some() { return Ok(()); }
        let application = self.base.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inward = application.into_inward(&self.class_statics.application_source_binding()?)?;
        self.application.set(inward).unwrap_or_else(|_| unreachable!("same MAIN initialization"));
        // The same LoadedApk publication already issued this independent image
        // source. Pre-Root declared delegates cannot borrow a later View ctor
        // or retain the full Activity as their permanent code member.
        
        
        Ok(())
    }
    pub(crate) fn application_context(&self) -> &InwardApplicationContext {
        self.application.get().expect("original onCreate initialized Application before consumers")
    }
    
    
    pub(crate) fn root_view(&self) -> Result<ViewMember<LauncherRootView>, CallbackFailure> {
        self.views.borrow().root.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn root_view_nullable(&self)->Option<ViewMember<LauncherRootView>>{
        self.views.borrow().root.clone()
    }
    pub(crate) fn workspace(&self) -> Result<ViewMember<Workspace>, CallbackFailure> {
        self.binding_fields.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|workspace| workspace.view.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn workspace_nullable(&self)->Option<ViewMember<Workspace>>{
        self.binding_fields.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|field|field.view.clone())
    }
    pub(crate) fn apps_view(&self) -> Result<ViewMember<LauncherAllAppsContainerView>, CallbackFailure> {
        self.views.borrow().apps.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original nullable getAppsView, including inflation before assignment.
    pub(crate) fn apps_view_nullable(&self)->Option<ViewMember<LauncherAllAppsContainerView>>{
        self.views.borrow().apps.clone()
    }
    /// Original nullable getter; normal onCreate assigns before setupViews.
    pub(crate) fn onboarding_prefs(&self)->Option<Rc<crate::util::onboarding_prefs::OnboardingPrefs>>{
        self.onboarding_prefs.borrow().clone()
    }
    pub(crate) fn has_pending_split_select_info(&self)->bool{self.pending_split_select_info.borrow().is_some()}
    pub(crate) fn is_workspace_loading(&self)->bool{
        self.binding_fields.workspace_loading.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn search_config(&self)->Result<Rc<crate::all_apps::base_search_config::BaseSearchConfig>,CallbackFailure>{
        self.base_search_config.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn has_taskbar_manager(&self) -> bool {
        self.taskbar_manager.borrow().is_some()
    }

    /// Launcher base body is empty; Quickstep's override then performs the
    /// actual nullable TaskbarManager guard. No remote binding is guessed ready.
    pub(crate) fn on_all_apps_transition(&self,_progress:f32)->Result<(),CallbackFailure>{
        if self.taskbar_manager.borrow().is_none(){return Ok(());}
        Err(crate::boundary("Quickstep bound TaskbarManager progress receiver is not paired"))
    }
    pub(crate) fn drag_layer(&self) -> Result<ViewMember<DragLayer>, CallbackFailure> {
        self.views.borrow().drag_layer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn drag_layer_nullable(&self)->Option<ViewMember<DragLayer>>{self.views.borrow().drag_layer.clone()}
    pub(crate) fn hotseat(&self) -> Option<ViewMember<crate::hotseat::Hotseat>> {
        self.views.borrow().hotseat.clone()
    }
    /// Original Launcher body; only the same Hotseat QSB alpha changes.
    pub(crate) fn on_assistant_visibility_changed(&self,visibility:f32)->Result<(),CallbackFailure>{
        let hotseat = self.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?.acquire_on_owner()?;
        hotseat.fields().set_qsb_alpha(hotseat.view(), 1.0 - visibility)
    }
    pub(crate) fn drop_target_bar(&self) -> Result<ViewMember<crate::drop_target_bar::DropTargetBar>, CallbackFailure> {
        self.views.borrow().drop_target_bar.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn scrim_view(&self) -> Result<ViewMember<crate::views::scrim_view::ScrimView>, CallbackFailure> {
        self.views.borrow().scrim.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn scrim_view_nullable(&self)->Option<ViewMember<crate::views::scrim_view::ScrimView>>{
        self.views.borrow().scrim.clone()
    }
    /// Original nullable getOverviewPanel field read. Cold helper constructors
    /// only retain this SAME field; an actual Recents method call still requires
    /// its real declaring-class projection supplied by the Recents component.
    pub(crate) fn app_transition_manager(
        &self,
    ) -> Result<Arc<crate::quickstep_transition_manager::QuickstepTransitionManager>, CallbackFailure> {
        self.app_transition_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn overview_panel_member(&self)->Option<native_view_client::ViewMember>{
        self.views.borrow().overview.clone()
    }
    pub(crate) fn drag_controller(&self)
        ->Result<Rc<crate::dragndrop::launcher_drag_controller::LauncherDragController>,CallbackFailure>{
        self.drag_controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original getDropTargetHandler allocates a distinct helper on EVERY call.
    pub(crate) fn get_drop_target_handler(&self)
        ->Result<Rc<crate::drop_target_handler::DropTargetHandler>,CallbackFailure>{
        Ok(crate::drop_target_handler::DropTargetHandler::new(&self.same_instance()?))
    }
    pub(crate) fn all_apps_controller(&self)
        ->Result<Rc<crate::all_apps::all_apps_transition_controller::AllAppsTransitionController>,CallbackFailure>{
        self.all_apps_controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn initialize_state_manager(&self)->Result<(),CallbackFailure>{
        let manager=crate::statemanager::state_manager::StateManager::new(&self.same_instance()?,
            crate::launcher_state::LauncherState::Normal)?;
        let old=self.state_manager.replace(Some(manager));drop(old);Ok(())
    }
    pub(crate) fn state_manager(&self)->Result<Rc<crate::statemanager::state_manager::StateManager>,CallbackFailure>{
        self.state_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn is_in_state(&self,state:crate::launcher_state::LauncherState)->Result<bool,CallbackFailure>{
        Ok(self.state_manager()?.state()==state)
    }
    pub(crate) fn is_in_edit_mode(&self)->Result<bool,CallbackFailure>{self.is_in_state(crate::launcher_state::LauncherState::EditMode)}
    /// Original Launcher callback is empty; QuickstepLauncher does not override it.
    pub(crate) fn on_page_end_transition(&self){}
    pub(crate) fn startup_latency_logger(&self) -> Result<Rc<StartupLatencyLogger>, CallbackFailure> {
        self.startup_logger.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// BaseActivity's SAME original lazy mStatsLogManager. Construction uses
    /// this Activity as incoming Context; its Application is only the issuer.
    pub(crate) fn stats_log_manager(&self)
        ->Result<Arc<crate::logging::stats_log_manager::StatsLogManager>,CallbackFailure>{
        let manager=self.base_stats_log_manager()?;
        let instance=self.all_apps_session_log_id.borrow().clone();
        Ok(manager.with_default_instance_id(instance))
    }
    fn base_stats_log_manager(&self)
        ->Result<Arc<crate::logging::stats_log_manager::StatsLogManager>,CallbackFailure>{
        if let Some(manager)=self.stats_log_manager.borrow().clone(){return Ok(manager);}
        let manager=crate::logging::stats_log_manager::StatsLogManager::new_instance(
            &self.base.constructor_context()?,self.application_context())?;
        let previous=self.stats_log_manager.replace(Some(manager.clone()));
        drop(previous);Ok(manager)
    }
    /// Original mAccessibilityDelegate, assigned by onCreate before setupViews.
    /// This is not a lazy getter or a fallback delegate for a missing constructor.
    pub(crate) fn accessibility_delegate(&self)
        ->Result<Rc<crate::accessibility::launcher_accessibility_delegate::LauncherAccessibilityDelegate>,CallbackFailure>{
        self.accessibility_delegate.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn model(&self) -> Result<Arc<LauncherModel>, CallbackFailure> {
        self.model.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original Launcher.ACTIVITY_TRACKER.getCreatedActivity, including on MODEL.
    pub fn created_activity()->Result<Option<CreatedLauncher>,CallbackFailure>{
        crate::image::class_fields()?.activity_tracker()?.created_activity()
    }
    pub(crate) fn popup_data_provider(&self)->Result<Arc<crate::popup::popup_data_provider::PopupDataProvider>,CallbackFailure>{
        self.popup_data_provider.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn get_dot_info_for_item(&self,item:&crate::model::data::item_info_ref::ItemInfoRef)
        ->Result<Option<Arc<crate::dot::dot_info::DotInfo>>,CallbackFailure>{self.popup_data_provider()?.get_dot_info_for_item(item)}
    pub(crate) fn device_profile(&self) -> Result<Arc<DeviceProfile>, CallbackFailure> {
        self.binding_fields.device_profile.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn resources(&self) -> Result<native_system_resources_client::Resources, CallbackFailure> {
        self.base.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl SystemUiControllerOwner for Launcher {
    fn system_ui_controller(&self) -> Result<Rc<SystemUiController>, CallbackFailure> {
        if let Some(value) = self.system_ui.borrow().clone() { return Ok(value); }
        let window = self.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = Rc::new(SystemUiController::new(window)?);
        let old = self.system_ui.replace(Some(value.clone())); drop(old);
        Ok(value)
    }
}
impl crate::util::activity_tracker::TrackedActivity for Launcher{
    type Fields=Mutex<Option<Arc<LauncherModel>>>;
    fn tracker_fields(&self)->&Arc<Self::Fields>{&self.model}
    fn tracker_source(&self)->Result<ActivitySource,CallbackFailure>{self.activity_source()}
    fn is_started(&self)->bool{self.activity_flags.get()&1!=0}
}
impl CreatedLauncher{
    /// Actual same mModel read, retaining the full Activity through the caller's
    /// original use. The returned Model's own queue APIs retain Application source.
    pub fn model(&self)->Result<Arc<LauncherModel>,CallbackFailure>{
        self.fields().lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl StatefulActivity for Launcher {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn application_context(&self) -> &InwardApplicationContext { self.application_context() }
    fn activity(&self) -> &Activity { &self.base }
    fn device_profile(&self) -> Result<Arc<DeviceProfile>, CallbackFailure> { self.device_profile() }
    fn resources(&self) -> Result<native_system_resources_client::Resources, CallbackFailure> { self.resources() }
    fn handle_configuration_changed(&self, configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> { self.handle_configuration_changed(configuration) }
    fn reapply_state(&self, cancel: bool) -> Result<(), CallbackFailure> { self.reapply_ui(cancel) }
}
#[derive(Debug)]
pub(crate) struct ReleasedLauncher;
impl std::fmt::Display for ReleasedLauncher {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("same original Launcher escaped its complete Activity source")
    }
}
impl std::error::Error for ReleasedLauncher {}
#[derive(Debug)]
struct LostActivityDeclaration;
impl std::fmt::Display for LostActivityDeclaration {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("original Activity constructor lost its same-base declaration/source")
    }
}
impl std::error::Error for LostActivityDeclaration {}
#[derive(Debug)]
struct LostDeclaredConstructor;
impl std::fmt::Display for LostDeclaredConstructor {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Launcher View use preceded its same-image declared constructor")
    }
}
impl std::error::Error for LostDeclaredConstructor {}

impl Launcher {
    /// Original Launcher override before Activity dispatch; the same event remains borrowed.
    pub(crate) fn dispatch_touch_event(&self, motion: native_motion_event_client::BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        match motion.action()? {
            0 => self.touch_in_progress.set(true),
            1 => { self.last_touch_up_time.set(native_system_clock_client::uptime_millis()); self.touch_in_progress.set(false); },
            3 => self.touch_in_progress.set(false),
            _ => {},
        }
        if crate::utilities::Utilities::is_running_in_test_harness()?
            && motion.action()? != 2 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "original TestLogging.recordMotionEvent test-harness consumer is not implemented")));
        }
        self.base.dispatch_touch_event(motion)
    }
    pub(crate) fn is_touch_in_progress(&self) -> bool { self.touch_in_progress.get() }
}

impl Launcher {
    pub(crate) fn set_current_action_mode(&self, mode: Option<ActionModeMember>) {
        let previous = self.current_action_mode.replace(mode);
        drop(previous);
    }

    pub(crate) fn finish_auto_cancel_action_mode(&self) -> Result<bool, CallbackFailure> {
        static MARKER: ViewTagClass<()> = ViewTagClass::new();
        thread_local! {
            static AUTO_CANCEL_ACTION_MODE: KeyedTag = MARKER.tag(Rc::new(()));
        }
        let Some(mode) = self.current_action_mode.borrow().clone() else { return Ok(false); };
        let Some(tag) = mode.tag()? else { return Ok(false); };
        if !AUTO_CANCEL_ACTION_MODE.with(|marker| marker.is_same_object(&tag)) {
            return Ok(false);
        }
        mode.finish()?;
        Ok(true)
    }
}
