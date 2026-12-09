// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher.setupViews call sequence. These lookups/assignments use
//! the actual inflated hierarchy before Activity.setContentView; the model is
//! not registered/declared ready by constructing or finding a View.
use super::Launcher;
use crate::logging::startup_latency_logger::Event;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewResult};
use super::lifecycle::{creation_diagnostic_marker,setup_diagnostic_marker};

fn with_inflated_member<T, R>(
    member: ViewMember<T>,
    source: Option<&ViewResult>,
    call: impl FnOnce(&T, &ViewResult) -> Result<R, CallbackFailure>,
) -> Result<R, CallbackFailure> {
    if let Some(source) = source {
        if let Some(view) = member.borrow_in_source(source)? {
            return call(view.fields(), source);
        }
    }
    let view = member.acquire_on_owner()?;
    call(view.fields(), view.result())
}

impl Launcher {
    pub(crate) unsafe fn setup_quickstep_views(&self)->Result<(),CallbackFailure>{
        // These are temporary results of the original View lookups. Keep the
        // complete old sources through their last synchronous use and failure
        // return, then retire them before unrelated controller registration.
        {
        let root=unsafe { self.setup_launcher_views() }?;
        setup_diagnostic_marker("setup_views.split_select.enter");
        let actions_source=self.find_view_by_id_in_root_result(
            crate::r::ID_OVERVIEW_ACTIONS_VIEW as i32,&root)?;
        setup_diagnostic_marker("setup_views.actions_lookup.return");
        self.assign_actions_view(actions_source.as_ref())?;
        setup_diagnostic_marker("setup_views.actions_assign.return");
        drop(root);
        let overview=self.overview_panel()?;
        setup_diagnostic_marker("setup_views.overview_accept.return");
        let result=(||{
        // Preserve Java's left-to-right argument evaluation. Each return
        // identifies an original call, rather than inferring a later failure
        // from another invocation's early allocation stack.
        let split={
            let activity=self.same_instance()?;
            let state=self.state_manager()?;
            let depth = self.depth_controller();
            let stats=self.stats_log_manager()?;
            setup_diagnostic_marker("setup_views.split_stats.return");
            let proxy=crate::quickstep::system_ui_proxy::SystemUiProxy::get_for_launcher(&activity)?;
            setup_diagnostic_marker("setup_views.split_proxy.return");
            let model=crate::quickstep::recents_model::RecentsModel::get(&self.base.constructor_context()?)?;
            setup_diagnostic_marker("setup_views.split_model.return");
            { crate::quickstep::util::split_select_state_controller::SplitSelectStateController::new(
                &activity,&self.handler,state,depth,stats,proxy,model) }?
        };
        setup_diagnostic_marker("setup_views.split_construct.return");
        drop(self.split_select_controller.replace(Some(split.clone())));
        setup_diagnostic_marker("setup_views.split_select.return");
        setup_diagnostic_marker("setup_views.overview_init.enter");
        let actions=self.actions_view()?;
        unsafe { overview.fields().init(overview.view(),Some(actions),Some(split.clone())) }?;
        setup_diagnostic_marker("setup_views.overview_init.return");
        creation_diagnostic_marker("setup_views.keyboard_split.enter");
        let keyboard={ crate::quickstep::util::split_with_keyboard_shortcut_controller::SplitWithKeyboardShortcutController::new(
            &self.same_instance()?,&split) }?;
        drop(self.split_keyboard_controller.replace(Some(keyboard)));
        creation_diagnostic_marker("setup_views.keyboard_split.return");
        creation_diagnostic_marker("setup_views.workspace_and_actions.enter");
        let workspace={ crate::quickstep::util::split_to_workspace_controller::SplitToWorkspaceController::new(
            &self.same_instance()?,&split) }?;
        drop(self.split_workspace_controller.replace(Some(workspace)));
        // Each mActionsView receiver is read before evaluating its arguments.
        // Only the actual same constructor can reuse the held lookup result;
        // a reentrant replacement keeps its own independent acceptance.
        with_inflated_member(self.actions_view()?, actions_source.as_ref(), |actions, result| {
            let profile=self.device_profile()?;
            let task_size=overview.fields().last_computed_task_size()?;
            actions.update_dimension(result.view(), profile, task_size)
        })?;
        with_inflated_member(self.actions_view()?, actions_source.as_ref(), |actions, result| {
            let navigation=self.class_statics.display_controller(self.application_context())?.get_info()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.navigation_mode;
            actions.update_vertical_margin_with_mode(result.view(), navigation)
        })?;
        creation_diagnostic_marker("setup_views.workspace_and_actions.return");
        Ok(())
        })();
        result?;
        }
        creation_diagnostic_marker("setup_views.remote_transitions.enter");
        let transition=unsafe { crate::quickstep_transition_manager::QuickstepTransitionManager::new(&self.same_instance()?) }?;
        drop(self.app_transition_manager.replace(Some(transition.clone())));
        unsafe { transition.register_remote_animations() }?;
        unsafe { transition.register_remote_transitions() }?;
        creation_diagnostic_marker("setup_views.remote_transitions.return");
        creation_diagnostic_marker("setup_views.controllers_and_overlay.enter");
        self.initialize_tis_bind_helper()?;
        let depth=crate::statehandlers::depth_controller::DepthController::new(&self.same_instance()?)?;
        drop(self.depth_controller.replace(Some(depth)));
        let desktop=crate::statehandlers::desktop_visibility_controller::DesktopVisibilityController::new(&self.same_instance()?);
        let old=self.desktop_visibility_controller.replace(Some(desktop));drop(old);
        let prediction=unsafe { crate::hybridhotseat::hotseat_prediction_controller::HotseatPredictionController::new(&self.same_instance()?) }?;
        drop(self.hotseat_prediction_controller.replace(Some(prediction)));
        self.enable_widget_depth.set(native_system_properties_read_sdk::get_boolean("ro.launcher.depth.widget",true)?);
        let result=self.install_taskbar_overlay_callback();
        if result.is_ok(){creation_diagnostic_marker("setup_views.controllers_and_overlay.return");}
        result
    }
    pub(crate) unsafe fn setup_launcher_views(&self)->Result<native_view_client::ViewResult,CallbackFailure>{
        setup_diagnostic_marker("setup_views.root_inflation.enter");
        self.startup_latency_logger()?.log_start(Event::ViewInflation);
        let root=self.inflate_root_view(crate::r::LAYOUT_LAUNCHER)?;
        let result:Result<(),CallbackFailure>=(||{
        setup_diagnostic_marker("setup_views.root_publish_and_ui.return");
        self.startup_latency_logger()?.log_end(Event::ViewInflation);
        setup_diagnostic_marker("setup_views.root_inflation.return");

        setup_diagnostic_marker("setup_views.lookup_and_fields.enter");
        let layer_source=self.find_view_by_id_in_root_result(crate::r::DRAG_LAYER_ID as i32,&root)?;
        self.assign_drag_layer(layer_source.as_ref())?;
        let focus=with_inflated_member(self.drag_layer()?, layer_source.as_ref(),
            |layer,_|Ok(layer.focus_indicator_helper()))?;
        let retired=self.focus_handler.replace(Some(focus));drop(retired);
        let workspace_source=with_inflated_member(self.drag_layer()?, layer_source.as_ref(),
            |_, result|result.view().find_view_by_id(crate::r::WORKSPACE_ID as i32))?;
        self.assign_workspace(workspace_source.as_ref())?;
        with_inflated_member(self.workspace()?, workspace_source.as_ref(), |workspace, result|
            workspace.init_parent_views(result.view(), &self.drag_layer()?, layer_source.as_ref()))?;
        drop(workspace_source);drop(layer_source);

        self.assign_overview(self.find_view_by_id_in_root_result(crate::r::OVERVIEW_PANEL_ID as i32,&root)?.as_ref())?;
        let hotseat_source=self.find_view_by_id_in_root_result(crate::r::HOTSEAT_ID as i32,&root)?;
        self.assign_hotseat(hotseat_source.as_ref())?;
        with_inflated_member(
            self.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            hotseat_source.as_ref(),
            |hotseat, _| hotseat.set_workspace(&self.workspace()?),
        )?;
        drop(hotseat_source);

        setup_diagnostic_marker("setup_views.lookup_and_fields.return");
        setup_diagnostic_marker("setup_views.workspace_and_qsb.enter");
        {
            let layer = self.drag_layer()?.acquire_on_owner()?;
            layer.fields().setup(layer.view(), &self.drag_controller()?, &self.workspace()?)?;
        }
        let workspace_source = self.workspace()?.acquire_on_owner()?;
        workspace_source.fields().setup(workspace_source.view(), &self.drag_controller()?)?;
        with_inflated_member(self.workspace()?, Some(workspace_source.result()),
            |workspace, _| workspace.lock_wallpaper_to_default_page())?;
        unsafe { with_inflated_member(self.workspace()?, Some(workspace_source.result()),
            |workspace, result| workspace.bind_and_init_first_workspace_screen(result.view())) }?;
        self.drag_controller()?.add_workspace_drag_listener(self.workspace()?)?;
        drop(workspace_source);
        setup_diagnostic_marker("setup_views.workspace_and_qsb.return");

        setup_diagnostic_marker("setup_views.apps_scrim_and_indicator.enter");
        setup_diagnostic_marker("setup_views.apps_fields.enter");
        let bar_source = self.drag_layer()?.rooted()?.view()
            .find_view_by_id(crate::r::DROP_TARGET_BAR_ID as i32)?;
        self.assign_drop_target_bar(bar_source.as_ref())?;
        drop(bar_source);
        let apps_source=self.find_view_by_id_in_root_result(crate::r::APPS_VIEW_ID as i32,&root)?;
        self.assign_apps_view(apps_source.as_ref())?;
        with_inflated_member(self.apps_view()?, apps_source.as_ref(),
            |apps, _| apps.set_all_apps_transition_controller(&self.all_apps_controller()?))?;
        drop(apps_source);
        let scrim_source = self.find_view_by_id_in_root_result(crate::r::SCRIM_VIEW_ID as i32, &root)?;
        self.assign_scrim_view(scrim_source.as_ref())?;
        drop(scrim_source);
        setup_diagnostic_marker("setup_views.apps_fields.return");

        setup_diagnostic_marker("setup_views.apps_controllers.enter");
        {
            let bar = self.drop_target_bar()?.acquire_on_owner()?;
            crate::drop_target_bar::DropTargetBar::setup(&bar, &self.drag_controller()?)?;
        }
        {
            let all_apps=self.all_apps_controller()?;
            let scrim=self.views.borrow().scrim.clone();
            let apps=self.apps_view()?;
            all_apps.setup_views(scrim.as_ref(),&apps)?;
        }
        setup_diagnostic_marker("setup_views.apps_controllers.return");
        setup_diagnostic_marker("setup_views.apps_indicator.enter");
        if crate::config::feature_flags::FeatureFlags::show_dot_pagination(self.application_context())?{
            let workspace_source = self.workspace()?.acquire_on_owner()?;
            let indicator = workspace_source.fields().paged.page_indicator()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { indicator.set_should_auto_hide(true) }?;
            drop(indicator);
            // The second receiver is read before evaluating the theme argument.
            // Its original getter result remains live even if evaluation reenters.
            let (indicator,indicator_source)=with_inflated_member(self.workspace()?, Some(workspace_source.result()),|workspace,_|{
                let indicator=workspace.paged.page_indicator();
                let source=indicator.as_ref().map(|indicator|indicator.rooted()).transpose()?;
                Ok((indicator,source))
            })?;
            drop(workspace_source);
            let paint=(||{
                let theme=self.base.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut attributes=theme.obtain_styled_attributes_null_classified(
                    &[crate::r::ISWORKSPACEDARKTEXT],0,0)?;
                let dark=attributes.get_boolean_classified(0,false)?;
                attributes.recycle_classified()?;
                indicator.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_paint_color(
                    if dark{0xff000000_u32 as i32}else{0xffffffff_u32 as i32},
                    indicator_source.as_ref().expect("non-null captured indicator has its original result"))
            })();
            paint?;
        }
        setup_diagnostic_marker("setup_views.apps_indicator.return");
        setup_diagnostic_marker("setup_views.apps_scrim_and_indicator.return");
        Ok(())
        })();
        result?;
        Ok(root)
    }
}
