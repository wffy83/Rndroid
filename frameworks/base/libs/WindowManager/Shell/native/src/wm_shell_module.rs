// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected original WMShellModule Freeform providers. Conditional init and
//! outer Optional filtering are separate original evaluation points.
use crate::{
    desktop_mode_status,
    freeform_components::FreeformComponents,
    freeform_task_listener::FreeformTaskListener,
    freeform_task_transition_handler::{FreeformTaskTransitionHandler, FreeformWindowDecor},
    freeform_task_transition_observer::FreeformTaskTransitionObserver,
    fullscreen_task_listener::WindowDecor,
    recent_tasks_controller::DesktopModeTaskRepository,
    shell_init::ShellInit,
    shell_task_organizer::ShellTaskOrganizer,
    transition_class::ClassFields,
    transitions::Transitions,
};
use native_application_abi::SourceBinding;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original phone BubbleLogger constructor, supplied the same UiEventLogger.
pub fn provide_bubble_logger(logger: native_ui_event_logger_sdk::UiEventLogger)
    -> Arc<crate::bubble_logger::BubbleLogger> {
    crate::bubble_logger::BubbleLogger::new(logger)
}
/// Original same-Context BubbleData constructor, not a pre-cleared test object.
pub fn provide_bubble_data(context: native_application_client::InwardApplicationContext,
    logger: Arc<crate::bubble_logger::BubbleLogger>,
    positioner: Arc<crate::bubble_positioner::BubblePositioner>,
    executor: Arc<crate::handler_executor::HandlerExecutor>)
    -> Result<Arc<crate::bubble_data::BubbleData>, CallbackFailure> {
    crate::bubble_data::BubbleData::new(context, logger, positioner, executor)
}
/// Original phone provider's repository argument is constructed before the
/// controller's instance field initializers. Only synchronizer is originally null.
#[allow(clippy::too_many_arguments)] // Mechanical original provider plus loaded class/source.
pub fn provide_bubble_controller(context: native_application_client::InwardApplicationContext,
    init: &ShellInit, command: &Arc<crate::shell_command_handler::ShellCommandHandler>,
    shell: &Arc<crate::shell_controller::ShellController>,
    data: Arc<crate::bubble_data::BubbleData>,
    floating: Arc<crate::floating_content_coordinator::FloatingContentCoordinator>,
    bar: Option<binder::SpIBinder>,
    window_manager: native_context_sdk::WindowManager,
    wrapper: &Arc<crate::window_manager_shell_wrapper::WindowManagerShellWrapper>,
    users: native_context_sdk::UserManager, launcher: native_context_sdk::LauncherApps,
    task_stack: &Arc<crate::task_stack_listener_impl::TaskStackListenerImpl>,
    logger: Arc<crate::bubble_logger::BubbleLogger>, organizer: &Arc<ShellTaskOrganizer>,
    positioner: Arc<crate::bubble_positioner::BubblePositioner>,
    display: &Arc<crate::display_controller::DisplayController>,
    one_handed: Option<&Arc<crate::one_handed_controller::OneHandedController>>,
    drag_drop: Option<&Arc<dyn crate::drag_and_drop_listener::DragAndDropListenerRegistry>>,
    main: Arc<crate::handler_executor::HandlerExecutor>, handler: native_handler_runtime::Handler,
    background: Arc<crate::handler_executor::HandlerExecutor>,
    task_views: Arc<crate::task_view_factory_controller::TaskViewTransitions>,
    sync: Arc<crate::sync_transaction_queue::SyncTransactionQueue>,
    wm_service: Option<native_window_manager_service_sdk::WindowManagerService>,
    classes: Arc<crate::bubble_controller::ClassFields>,
    source: SourceBinding) -> Result<Arc<crate::bubble_controller::BubbleController>, CallbackFailure> {
    let _ = classes.initialize()?;
    let repository = crate::bubble_data_repository::BubbleDataRepository::new(&context,
        launcher.clone(), main.clone(), source.clone())?;
    crate::bubble_controller::BubbleController::new(context, init, command, shell, data,
        None, floating, repository, bar, window_manager, wrapper, users, launcher, logger,
        task_stack, organizer, positioner, display, one_handed, drag_drop, main, handler,
        background, task_views, sync, wm_service, classes, source)
}

/// Two original interface projections of ONE provided WindowDecorViewModel.
/// No business field, decoration map or TaskOperations is copied.
pub struct WindowDecorBindings {
    /// Original task lifecycle interface on the same allocation.
    pub tasks: Arc<dyn WindowDecor>,
    /// Original setter interface on that same allocation.
    pub freeform: Arc<dyn FreeformWindowDecor>,
}
impl WindowDecorBindings {
    /// Same generated provider object projected to its two original interfaces.
    /// The concrete provider retains its selected Caption/Desktop class.
    pub fn from_same<T: WindowDecor + FreeformWindowDecor + 'static>(value: Arc<T>) -> Self {
        Self {
            tasks: value.clone(),
            freeform: value,
        }
    }
}

/// Original phone provider reads feature/settings before selecting nullable
/// ShellInit. The listener still exists when init is null.
pub fn provide_freeform_task_listener(
    context: &Context,
    init: &ShellInit,
    organizer: &Arc<ShellTaskOrganizer>,
    desktop_repository: Option<Arc<dyn DesktopModeTaskRepository>>,
    decor: &WindowDecorBindings,
    classes: Arc<desktop_mode_status::ClassFields>,
) -> Result<Arc<FreeformTaskListener>, CallbackFailure> {
    let selected_init = if FreeformComponents::is_freeform_enabled(context)? {
        Some(init)
    } else {
        None
    };
    FreeformTaskListener::new(
        selected_init,
        organizer,
        desktop_repository,
        decor.tasks.clone(),
        classes,
    )
}

/// Original unconditional handler construction; its own real Transitions flag
/// controls whether its setter callback is registered.
pub fn provide_freeform_task_transition_handler(
    init: &ShellInit,
    transitions: &Arc<Transitions>,
    decor: &WindowDecorBindings,
    classes: &ClassFields,
) -> Result<Arc<FreeformTaskTransitionHandler>, CallbackFailure> {
    FreeformTaskTransitionHandler::new(init, transitions, &decor.freeform, classes)
}

/// Original unconditional observer construction, including the shared HashMap
/// before its short-circuited Transitions-and-feature/settings condition.
pub fn provide_freeform_task_transition_observer(
    context: &Context,
    init: &ShellInit,
    transitions: &Arc<Transitions>,
    decor: &WindowDecorBindings,
    classes: &ClassFields,
) -> Result<Arc<FreeformTaskTransitionObserver>, CallbackFailure> {
    FreeformTaskTransitionObserver::new(
        context,
        init,
        transitions,
        decor.tasks.clone(),
        classes,
    )
}

/// Original DynamicOverride phone object has all THREE evaluated instances.
/// Neither the external Optional filter nor a disabled feature deletes them.
pub fn provide_freeform_components(
    listener: Arc<FreeformTaskListener>,
    handler: Arc<FreeformTaskTransitionHandler>,
    observer: Arc<FreeformTaskTransitionObserver>,
) -> Arc<FreeformComponents> {
    FreeformComponents::new(listener, Some(handler), Some(observer))
}

/// Original phone singleton provider constructs the Bubble geometry owner with
/// the already-evaluated Context and SAME canonical WindowManagerImpl lease.
/// It does not query/construct another manager or eagerly create a Bubble view.
pub fn provide_bubble_positioner(
    context: native_application_client::InwardApplicationContext,
    window_manager: native_context_sdk::WindowManager,
) -> Result<Arc<crate::bubble_positioner::BubblePositioner>, CallbackFailure> {
    crate::bubble_positioner::BubblePositioner::new(context, window_manager)
}

/// Original phone DynamicOverride constructor. The support-property Optional
/// filter is applied later by Base, never used to delete these constructors.
#[allow(clippy::too_many_arguments)] // Original twelve business args plus source.
pub fn provide_one_handed_controller(
    context: native_application_client::InwardApplicationContext,
    init: &ShellInit,
    command: &Arc<crate::shell_command_handler::ShellCommandHandler>,
    shell: &Arc<crate::shell_controller::ShellController>,
    window_manager: &native_context_sdk::WindowManager,
    display: &Arc<crate::display_controller::DisplayController>,
    layout: &crate::display_layout::DisplayLayout,
    task_stack: &Arc<crate::task_stack_listener_impl::TaskStackListenerImpl>,
    ui_logger: native_ui_event_logger_sdk::UiEventLogger,
    jank: &native_interaction_jank_monitor_sdk::InteractionJankMonitor,
    executor: Arc<crate::handler_executor::HandlerExecutor>,
    handler: native_handler_runtime::Handler,
    source: SourceBinding,
) -> Result<Arc<crate::one_handed_controller::OneHandedController>, CallbackFailure> {
    crate::one_handed_controller::OneHandedController::create(
        context,
        init,
        command,
        shell,
        window_manager.clone(),
        display,
        layout,
        task_stack,
        jank.clone(),
        ui_logger,
        executor,
        handler,
        source,
    )
}
