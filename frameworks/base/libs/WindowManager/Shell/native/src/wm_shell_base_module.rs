// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected original WMShellBaseModule constructor providers. These are the
//! APP-local generated graph bindings, not API/foreign escaping handles.
//! Root0/Starting/TaskView are required original bindings; no fake None is used.
use crate::{
    display_area_helper_controller::{DisplayAreaHelperController, DisplayAreaHelperResident},
    handler_executor::HandlerExecutor,
    root_display_area_organizer::RootDisplayAreaOrganizer,
    root_task_display_area_organizer::RootTaskDisplayAreaOrganizer,
    display_controller::DisplayController,
    shell_command_handler::ShellCommandHandler,
    shell_controller::ShellController,
    shell_init::ShellInit,
    shell_protolog::ShellProtoLog,
    shell_task_organizer::{CompatUI, RecentTasks, ShellTaskOrganizer, UnfoldAnimation},
    starting_window_controller::{StartingSurfaceResident, StartingWindowController},
    starting_window_type_algorithm::StartingWindowTypeAlgorithm,
    sync_transaction_queue::SyncTransactionQueue,
    task_view_factory_controller::{
        TaskViewFactoryController, TaskViewFactoryResident, TaskViewTransitions,
    },
    transaction_pool::TransactionPool,
    transition_class::ClassFields,
    transitions::Transitions,
};
use native_application_abi::SourceBinding;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_iconloader_base_sysui::IconProvider;
use std::sync::Arc;

mod ids {
    include!(concat!(env!("OUT_DIR"), "/shell_base_resource_ids.rs"));
}

/// The original DragAndDropController.create resource predicate.
pub fn drag_and_drop_enabled(context: &Context) -> Result<bool, CallbackFailure> {
    crate::display_layout::context_resources(context)?.boolean(ids::CONFIG_ENABLESHELLDRAGDROP)
        .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)
}

fn registration_init(
    context: &InwardApplicationContext,
    register_on_init: u32,
    init: &Arc<ShellInit>,
    executor: &Arc<HandlerExecutor>,
    logging: &Arc<ShellProtoLog>,
) -> Result<Arc<ShellInit>, CallbackFailure> {
    let source = context.rooted()?;
    let sdk = Context::from_borrowed(source.as_abi());
    let enabled = crate::display_layout::context_resources(&sdk)?
        .boolean(register_on_init)
        .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
    if enabled {
        Ok(init.clone())
    } else {
        // The original false branch queues registration on a private
        // ShellInit which the shared ShellController never initializes.
        Ok(ShellInit::new(executor.clone(), logging.clone()))
    }
}

/// Original WMShellBaseModule provider, after evaluating its actual dependencies.
#[allow(clippy::too_many_arguments)]
pub fn provide_shell_task_organizer(
    context: &InwardApplicationContext,
    init: &Arc<ShellInit>,
    commands: Arc<ShellCommandHandler>,
    compat: Arc<dyn CompatUI>,
    unfold: Option<Arc<dyn UnfoldAnimation>>,
    recent: Option<Arc<dyn RecentTasks>>,
    executor: Arc<HandlerExecutor>,
    logging: Arc<ShellProtoLog>,
    source: SourceBinding,
    classes: Arc<ClassFields>,
) -> Result<Arc<ShellTaskOrganizer>, CallbackFailure> {
    let init = registration_init(context, ids::CONFIG_REGISTERSHELLTASKORGANIZERONINIT,
        init, &executor, &logging)?;
    ShellTaskOrganizer::new(Some(&init), commands, Some(compat), unfold, recent,
        executor, logging, source, classes)
}

/// Original WMShellBaseModule Transitions provider and selected ShellInit.
#[allow(clippy::too_many_arguments)]
pub fn provide_transitions(
    context: InwardApplicationContext,
    init: &Arc<ShellInit>,
    shell: &Arc<ShellController>,
    organizer: Arc<ShellTaskOrganizer>,
    pool: Arc<TransactionPool>,
    display: Arc<DisplayController>,
    executor: Arc<HandlerExecutor>,
    handler: Handler,
    animation: Arc<HandlerExecutor>,
    commands: &Arc<ShellCommandHandler>,
    root_tda: Arc<RootTaskDisplayAreaOrganizer>,
    classes: Arc<ClassFields>,
    logging: Arc<ShellProtoLog>,
    source: SourceBinding,
) -> Result<Arc<Transitions>, CallbackFailure> {
    let init = registration_init(&context, ids::CONFIG_REGISTERSHELLTRANSITIONSONINIT,
        init, &executor, &logging)?;
    Transitions::new(context, &init, shell, organizer, pool, display, executor,
        handler, animation, Some(commands), root_tda, classes, logging, source)
}

/// Original RootDisplayAreaOrganizer provider performs actual feature0 registration.
pub fn provide_root_display_area_organizer(
    executor: Arc<HandlerExecutor>,
    source: SourceBinding,
) -> Result<Arc<RootDisplayAreaOrganizer>, CallbackFailure> {
    RootDisplayAreaOrganizer::new(executor, source)
}

/// Original always-present helper provider constructs the same real controller.
/// Only its APP-local resident binding is cached by the enclosing component.
pub fn provide_display_area_helper(
    executor: Arc<HandlerExecutor>,
    organizer: Arc<RootDisplayAreaOrganizer>,
    source: SourceBinding,
) -> Option<Arc<DisplayAreaHelperResident>> {
    let controller = DisplayAreaHelperController::new(executor, organizer, source);
    Some(controller.as_resident())
}

/// Original TaskViewTransitions constructor does not register a transition handler.
pub fn provide_task_view_transitions(
    transitions: &Arc<Transitions>,
) -> Result<Arc<TaskViewTransitions>, CallbackFailure> {
    TaskViewTransitions::new(transitions)
}

/// Original selected four-argument controller constructor plus existing source lifetime.
pub fn provide_task_view_factory_controller(
    organizer: &Arc<ShellTaskOrganizer>,
    executor: Arc<HandlerExecutor>,
    sync: &Arc<SyncTransactionQueue>,
    transitions: &Arc<TaskViewTransitions>,
    source: SourceBinding,
) -> Arc<TaskViewFactoryController> {
    TaskViewFactoryController::new(organizer, executor, sync, transitions, source)
}

/// Original Optional.of(asTaskViewFactory) binds this same final implementation.
pub fn provide_task_view_factory(
    controller: &Arc<TaskViewFactoryController>,
) -> Option<Arc<TaskViewFactoryResident>> {
    Some(controller.as_resident())
}

/// Original dynamic override is used as supplied; only genuine absence creates
/// the original phone algorithm's implicit empty constructor object.
pub fn provide_starting_window_type_algorithm(
    override_value: Option<Arc<dyn StartingWindowTypeAlgorithm>>,
) -> Arc<dyn StartingWindowTypeAlgorithm> {
    crate::starting_window_type_algorithm::provide_starting_window_type_algorithm(override_value)
}

/// Original StartingWindowController provider invokes its real drawer and registration.
#[allow(clippy::too_many_arguments)]
pub fn provide_starting_window_controller(
    context: InwardApplicationContext,
    init: &Arc<ShellInit>,
    controller: &Arc<ShellController>,
    organizer: &Arc<ShellTaskOrganizer>,
    splash_executor: Arc<HandlerExecutor>,
    algorithm: Arc<dyn StartingWindowTypeAlgorithm>,
    icons: Arc<IconProvider>,
    pool: Arc<TransactionPool>,
    source: SourceBinding,
) -> Result<Arc<StartingWindowController>, CallbackFailure> {
    StartingWindowController::new(
        context,
        init,
        controller,
        organizer,
        splash_executor,
        algorithm,
        icons,
        pool,
        source,
    )
}

/// Original Optional.of(asStartingSurface) retains the same real implementation.
pub fn provide_starting_surface(
    controller: &Arc<StartingWindowController>,
) -> Option<Arc<StartingSurfaceResident>> {
    Some(controller.as_resident())
}

/// Original base module applies its actual feature/settings filter only AFTER
/// the dynamic override and its phone constructors have already been evaluated.
pub fn provide_freeform_components(
    override_value: Option<Arc<crate::freeform_components::FreeformComponents>>,
    context: &native_context_sdk::Context,
) -> Result<Option<Arc<crate::freeform_components::FreeformComponents>>, CallbackFailure> {
    if crate::freeform_components::FreeformComponents::is_freeform_enabled(context)? {
        Ok(override_value)
    } else {
        Ok(None)
    }
}

/// Original support-property filtering AFTER the DynamicOverride provider has
/// evaluated its actual controller, all constructors and ShellInit registration.
pub fn provides_one_handed_controller(
    controller: Option<Arc<crate::one_handed_controller::OneHandedController>>,
) -> Result<Option<Arc<crate::one_handed_controller::OneHandedController>>, CallbackFailure> {
    if native_system_properties_read_sdk::get_boolean("ro.support_one_handed_mode", false)? {
        Ok(controller)
    } else {
        Ok(None)
    }
}
/// Original mImpl projection for the APP-resident WM/SysUI component cache.
/// It keeps the same controller without a strong Application inverse edge.
pub fn provide_one_handed_resident(
    controller: Option<Arc<crate::one_handed_controller::OneHandedController>>,
) -> Option<Arc<crate::one_handed_controller::OneHandedResident>> {
    controller.map(|controller| controller.as_resident())
}
/// Actual escaped interface getter preserves the same implementation and source
/// lifetime. Do not store this outward view in Application's own component cache.
pub fn provide_one_handed(
    controller: Option<Arc<crate::one_handed_controller::OneHandedController>>,
) -> Result<Option<Arc<crate::one_handed_controller::OneHanded>>, CallbackFailure> {
    controller
        .map(|controller| controller.as_one_handed())
        .transpose()
}

/// Original Optional.map(BubbleController::asBubbles), with no feature/property
/// filter or deleted already-evaluated phone constructor.
pub fn provide_bubbles(
    controller: Option<Arc<crate::bubble_controller::BubbleController>>,
) -> Result<Option<Arc<crate::bubble_controller::Bubbles>>, CallbackFailure> {
    controller.map(|controller| controller.as_bubbles()).transpose()
}

/// Same original mImpl for the Application-resident WM/SysUI cache. The same
/// controller remains strong without an Application -> component -> APP ring.
pub fn provide_bubbles_resident(
    controller: Option<Arc<crate::bubble_controller::BubbleController>>,
) -> Option<Arc<crate::bubble_controller::BubblesResident>> {
    controller.map(|controller| controller.as_resident())
}
