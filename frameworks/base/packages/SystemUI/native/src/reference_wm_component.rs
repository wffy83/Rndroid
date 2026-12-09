// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMComponent's shared display, task and transition providers for the reference product.

use crate::reference_component_providers::{ReferenceGlobalProviders, Scoped};
use native_application_abi::SourceBinding;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler, HandlerThread};
use native_iconloader_base_sysui::{IconProvider, IconProviderClass};
use native_wm_shell_sysui::{
    bubble_controller::{self, BubbleController, BubblesResident},
    bubble_data::BubbleData,
    bubble_logger::BubbleLogger,
    bubble_positioner::BubblePositioner,
    caption_window_decor_view_model::CaptionWindowDecorViewModel,
    compat_ui_configuration::CompatUIConfiguration,
    compat_ui_controller::CompatUIController,
    compat_ui_shell_command_handler::CompatUIShellCommandHandler,
    desktop_mode_status,
    device_posture_controller::DevicePostureController,
    hide_display_cutout_controller::HideDisplayCutoutController,
    display_controller::DisplayController,
    display_area_helper_controller::DisplayAreaHelperResident,
    display_ime_controller::{self, DisplayImeController},
    display_insets_controller::DisplayInsetsController,
    display_layout::DisplayLayout,
    dock_state_reader::DockStateReader,
    drag_and_drop_listener::DragAndDropListenerRegistry,
    floating_content_coordinator::FloatingContentCoordinator,
    freeform_components::FreeformComponents,
    fullscreen_task_listener::FullscreenTaskListener,
    handler_executor::HandlerExecutor,
    keyguard_transition_handler::{KeyguardTransitionHandler, KeyguardTransitions},
    one_handed_controller::{OneHandedController, OneHandedResident},
    proto_log_controller::ProtoLogController,
    recent_tasks_controller::{DesktopModeTaskRepository, RecentTasksController, RecentTasksImpl},
    root_task_display_area_organizer::RootTaskDisplayAreaOrganizer,
    root_display_area_organizer::RootDisplayAreaOrganizer,
    shell_command_handler::ShellCommandHandler,
    shell_controller::ShellController,
    shell_init::ShellInit,
    shell_protolog::ShellProtoLog,
    shell_task_organizer::{RecentTasks, ShellTaskOrganizer, UnfoldAnimation},
    split_layout,
    split_screen_controller::{DragAndDropRegistration, SplitScreen, SplitScreenController},
    starting_window_controller::{StartingSurfaceResident, StartingWindowController},
    sync_transaction_queue::SyncTransactionQueue,
    tabletop_mode_controller::{self, TabletopModeController},
    task_stack_listener_impl::TaskStackListenerImpl,
    task_view_factory_controller::{TaskViewFactoryResident, TaskViewTransitions},
    transaction_pool::TransactionPool,
    transition_class,
    transitions::{ShellTransitions, Transitions},
    window_manager_shell_wrapper::WindowManagerShellWrapper,
    wm_shell_base_module,
    wm_shell_concurrency_module as concurrency,
    wm_shell_module::{self, WindowDecorBindings},
};
use std::sync::Arc;

/// Interface views of the same original DragAndDropController allocation.
pub struct DragAndDropBindings {
    split_screen: Arc<dyn DragAndDropRegistration>,
    bubbles: Arc<dyn DragAndDropListenerRegistry>,
}
impl DragAndDropBindings {
    /// Stores one reference per original consumer interface without copying controller state.
    pub fn from_same<T: DragAndDropRegistration + DragAndDropListenerRegistry + 'static>(
        controller: Arc<T>) -> Self {
        Self { split_screen: controller.clone(), bubbles: controller }
    }
}

/// Original class fields live with the Application image and are shared
/// through a component rebuild, separately from each WMComponent's instances.
pub struct WmClassFields {
    pub transitions: Arc<transition_class::ClassFields>,
    pub display_ime: Arc<display_ime_controller::ClassFields>,
    pub desktop_mode: Arc<desktop_mode_status::ClassFields>,
    split_layout: Arc<split_layout::ClassFields>,
    bubbles: Arc<bubble_controller::ClassFields>,
    tabletop: tabletop_mode_controller::ClassFields,
    // IconProvider's class initialization is lazy and shared across components.
    icon_provider: Scoped<IconProviderClass>,
}

impl WmClassFields {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            transitions: transition_class::ClassFields::new(),
            display_ime: display_ime_controller::ClassFields::new(),
            desktop_mode: desktop_mode_status::ClassFields::new(),
            split_layout: split_layout::ClassFields::new(),
            bubbles: bubble_controller::ClassFields::new(),
            tabletop: tabletop_mode_controller::ClassFields::new(),
            icon_provider: Scoped::new(),
        })
    }
}

/// Original interfaces bound into the same ReferenceSysUIComponent.
pub(crate) struct WmInterfaces {
    pub shell: Arc<ShellController>,
    pub split_screen: Option<Arc<SplitScreen>>,
    pub one_handed: Option<Arc<OneHandedResident>>,
    pub bubbles: Option<Arc<BubblesResident>>,
    pub task_view_factory: Arc<TaskViewFactoryResident>,
    pub transitions: Arc<ShellTransitions>,
    pub keyguard: Arc<KeyguardTransitions>,
    pub starting_surface: Arc<StartingSurfaceResident>,
    pub display_area_helper: Arc<DisplayAreaHelperResident>,
    pub recent_tasks: Option<Arc<RecentTasksImpl>>,
}

/// The selected WMComponent providers share one application Context, one
/// ShellInit and the same per-component display, task and transition owners.
pub struct ReferenceWmComponent {
    root: Arc<ReferenceGlobalProviders>,
    basic_ui_validation: bool,
    shell_main_thread: Option<Arc<HandlerThread>>,
    classes: Arc<WmClassFields>,
    logging: Arc<ShellProtoLog>,
    sysui_main_executor: Scoped<HandlerExecutor>,
    main_handler: Scoped<Handler>,
    main_executor: Scoped<HandlerExecutor>,
    animation_executor: Scoped<HandlerExecutor>,
    background_executor: Scoped<HandlerExecutor>,
    shell_init: Scoped<ShellInit>,
    commands: Scoped<ShellCommandHandler>,
    shell: Scoped<ShellController>,
    create_trigger: Scoped<()>,
    displays: Scoped<DisplayController>,
    device_posture: Scoped<DevicePostureController>,
    tabletop: Scoped<TabletopModeController>,
    hide_display_cutout: Scoped<Option<Arc<HideDisplayCutoutController>>>,
    display_insets: Scoped<DisplayInsetsController>,
    ime: Scoped<DisplayImeController>,
    transactions: Scoped<TransactionPool>,
    sync_queue: Scoped<SyncTransactionQueue>,
    compat_configuration: Scoped<CompatUIConfiguration>,
    compat_ui: Scoped<CompatUIController>,
    task_stack_listeners: Scoped<TaskStackListenerImpl>,
    desktop_tasks: Scoped<Option<Arc<dyn DesktopModeTaskRepository>>>,
    drag_and_drop: Scoped<Option<DragAndDropBindings>>,
    recent_tasks: Scoped<Option<Arc<RecentTasksController>>>,
    task_organizer: Scoped<ShellTaskOrganizer>,
    window_decor: Scoped<WindowDecorBindings>,
    fullscreen_task_listener: Scoped<FullscreenTaskListener>,
    dynamic_freeform: Scoped<FreeformComponents>,
    freeform: Scoped<Option<Arc<FreeformComponents>>>,
    one_handed_layout: Scoped<DisplayLayout>,
    dynamic_one_handed: Scoped<OneHandedController>,
    one_handed_controller: Scoped<Option<Arc<OneHandedController>>>,
    one_handed: Scoped<Option<Arc<OneHandedResident>>>,
    dynamic_split_screen: Scoped<SplitScreenController>,
    split_screen_controller: Scoped<Option<Arc<SplitScreenController>>>,
    split_screen: Scoped<Option<Arc<SplitScreen>>>,
    window_manager_wrapper: Scoped<WindowManagerShellWrapper>,
    floating_content: Scoped<FloatingContentCoordinator>,
    bubble_positioner: Scoped<BubblePositioner>,
    bubble_logger: Scoped<BubbleLogger>,
    bubble_data: Scoped<BubbleData>,
    bubble_controller: Scoped<BubbleController>,
    bubbles: Scoped<BubblesResident>,
    root_task_displays: Scoped<RootTaskDisplayAreaOrganizer>,
    transitions: Scoped<Transitions>,
    shell_transitions: Scoped<ShellTransitions>,
    keyguard_transitions: Scoped<KeyguardTransitions>,
    task_view_transitions: Scoped<TaskViewTransitions>,
    task_view_factory: Scoped<TaskViewFactoryResident>,
    root_displays: Scoped<RootDisplayAreaOrganizer>,
    display_area_helper: Scoped<DisplayAreaHelperResident>,
    splash_executor: Scoped<HandlerExecutor>,
    icon_provider: Scoped<IconProvider>,
    starting_windows: Scoped<StartingWindowController>,
    starting_surface: Scoped<StartingSurfaceResident>,
    proto_log: Scoped<ProtoLogController>,
}

impl ReferenceWmComponent {
    /// Builder constructor installs the scoped providers and retains the
    /// originally bound Shell main thread. It makes no WindowManager calls.
    pub fn new(
        root: Arc<ReferenceGlobalProviders>,
        shell_main_thread: Option<Arc<HandlerThread>>,
        classes: Arc<WmClassFields>,
        basic_ui_validation: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            root,
            basic_ui_validation,
            shell_main_thread,
            classes,
            logging: ShellProtoLog::new(),
            sysui_main_executor: Scoped::new(),
            main_handler: Scoped::new(),
            main_executor: Scoped::new(),
            animation_executor: Scoped::new(),
            background_executor: Scoped::new(),
            shell_init: Scoped::new(),
            commands: Scoped::new(),
            shell: Scoped::new(),
            create_trigger: Scoped::new(),
            displays: Scoped::new(),
            device_posture: Scoped::new(),
            tabletop: Scoped::new(),
            hide_display_cutout: Scoped::new(),
            display_insets: Scoped::new(),
            ime: Scoped::new(),
            transactions: Scoped::new(),
            sync_queue: Scoped::new(),
            compat_configuration: Scoped::new(),
            compat_ui: Scoped::new(),
            task_stack_listeners: Scoped::new(),
            desktop_tasks: Scoped::new(),
            drag_and_drop: Scoped::new(),
            recent_tasks: Scoped::new(),
            task_organizer: Scoped::new(),
            window_decor: Scoped::new(),
            fullscreen_task_listener: Scoped::new(),
            dynamic_freeform: Scoped::new(),
            freeform: Scoped::new(),
            one_handed_layout: Scoped::new(),
            dynamic_one_handed: Scoped::new(),
            one_handed_controller: Scoped::new(),
            one_handed: Scoped::new(),
            dynamic_split_screen: Scoped::new(),
            split_screen_controller: Scoped::new(),
            split_screen: Scoped::new(),
            window_manager_wrapper: Scoped::new(),
            floating_content: Scoped::new(),
            bubble_positioner: Scoped::new(),
            bubble_logger: Scoped::new(),
            bubble_data: Scoped::new(),
            bubble_controller: Scoped::new(),
            bubbles: Scoped::new(),
            root_task_displays: Scoped::new(),
            transitions: Scoped::new(),
            shell_transitions: Scoped::new(),
            keyguard_transitions: Scoped::new(),
            task_view_transitions: Scoped::new(),
            task_view_factory: Scoped::new(),
            root_displays: Scoped::new(),
            display_area_helper: Scoped::new(),
            splash_executor: Scoped::new(),
            icon_provider: Scoped::new(),
            starting_windows: Scoped::new(),
            starting_surface: Scoped::new(),
            proto_log: Scoped::new(),
        })
    }

    fn source(&self) -> SourceBinding {
        self.root.inward_context().source_binding().clone()
    }

    fn context(&self) -> Result<Context, CallbackFailure> {
        let application = self.root.inward_context().rooted()?;
        Ok(Context::from(&application))
    }

    fn main_handler(&self) -> Result<Arc<Handler>, CallbackFailure> {
        self.main_handler.get(|| {
            let context = self.context()?;
            let sysui = self.root.main_handler()?;
            concurrency::provide_shell_main_handler(
                &context, self.shell_main_thread.as_ref(), &sysui,
            ).map(Arc::new)
        })
    }

    fn main_executor(&self) -> Result<Arc<HandlerExecutor>, CallbackFailure> {
        self.main_executor.get(|| {
            let context = self.context()?;
            let handler = self.main_handler()?;
            let sysui = self.sysui_main_executor.get(|| {
                let handler = self.root.main_handler()?;
                Ok(HandlerExecutor::new(handler, self.source()))
            })?;
            concurrency::provide_shell_main_executor(&context, &handler, &sysui, self.source())
        })
    }

    fn shell_init(&self) -> Result<Arc<ShellInit>, CallbackFailure> {
        self.shell_init.get(|| Ok(ShellInit::new(self.main_executor()?, self.logging.clone())))
    }

    fn commands(&self) -> Result<Arc<ShellCommandHandler>, CallbackFailure> {
        self.commands.get(|| Ok(ShellCommandHandler::new(self.logging.clone())))
    }

    /// Shared controller provider. The subsequent ShellCreateTrigger owns
    /// eager component construction and ShellInterface.onInit owns execution.
    pub fn shell_controller(&self) -> Result<Arc<ShellController>, CallbackFailure> {
        self.shell.get(|| {
            let init = self.shell_init()?;
            let commands = self.commands()?;
            ShellController::new(
                self.root.inward_context(), &init, &commands,
                self.main_executor()?, self.logging.clone(),
            )
        })
    }

    pub fn display_controller(&self) -> Result<Arc<DisplayController>, CallbackFailure> {
        self.displays.get(|| {
            let windows = self.root.window_manager()?;
            let init = self.shell_init()?;
            DisplayController::new(
                self.root.inward_context(), Some(windows), &init,
                self.main_executor()?, self.source(),
            )
        })
    }

    /// Original DevicePostureController provider, shared with the tabletop listener.
    pub fn device_posture_controller(&self) -> Result<Arc<DevicePostureController>, CallbackFailure> {
        self.device_posture.get(|| {
            let init = self.shell_init()?;
            DevicePostureController::new(self.root.inward_context(), &init, self.main_executor()?)
        })
    }

    /// Original supplier of the PiP tabletop dependency.
    pub fn tabletop_mode_controller(&self) -> Result<Arc<TabletopModeController>, CallbackFailure> {
        self.tabletop.get(|| {
            let init = self.shell_init()?;
            let posture = self.device_posture_controller()?;
            let displays = self.display_controller()?;
            TabletopModeController::new(self.root.inward_context(), &init, posture, &displays,
                self.main_executor()?, &self.classes.tabletop, self.logging.clone())
        })
    }

    /// Original optional supplier consumed by ShellCreateTrigger.
    pub fn hide_display_cutout_controller(&self) -> Result<Option<Arc<HideDisplayCutoutController>>, CallbackFailure> {
        self.hide_display_cutout.get(|| {
            let init = self.shell_init()?;
            let commands = self.commands()?;
            let shell = self.shell_controller()?;
            let displays = self.display_controller()?;
            let controller = HideDisplayCutoutController::create(
                self.root.inward_context(), &init, &commands, &shell, &displays, self.main_executor()?,
            )?;
            Ok(Arc::new(controller))
        }).map(|controller| controller.as_ref().clone())
    }

    pub fn display_insets_controller(&self) -> Result<Arc<DisplayInsetsController>, CallbackFailure> {
        self.display_insets.get(|| {
            let windows = self.root.window_manager()?;
            let init = self.shell_init()?;
            DisplayInsetsController::new(
                Some(windows), &init, self.display_controller()?,
                self.main_executor()?, self.source(),
            )
        })
    }

    fn transaction_pool(&self) -> Result<Arc<TransactionPool>, CallbackFailure> {
        self.transactions.get(|| Ok(TransactionPool::new()))
    }

    pub fn display_ime_controller(&self) -> Result<Arc<DisplayImeController>, CallbackFailure> {
        self.ime.get(|| {
            let windows = self.root.window_manager()?;
            let init = self.shell_init()?;
            DisplayImeController::new(
                Some(windows), &init, self.display_controller()?,
                self.display_insets_controller()?, self.transaction_pool()?,
                self.main_executor()?, self.source(), self.classes.display_ime.clone(),
            )
        })
    }

    pub fn sync_transaction_queue(&self) -> Result<Arc<SyncTransactionQueue>, CallbackFailure> {
        self.sync_queue.get(|| Ok(SyncTransactionQueue::new(
            self.transaction_pool()?, self.main_executor()?, self.source(),
        )))
    }

    fn compat_ui(self: &Arc<Self>) -> Result<Arc<CompatUIController>, CallbackFailure> {
        self.compat_ui.get(|| {
            let context = self.root.inward_context();
            let init = self.shell_init()?;
            let shell = self.shell_controller()?;
            let display = self.display_controller()?;
            let insets = self.display_insets_controller()?;
            let ime = self.display_ime_controller()?;
            let sync = self.sync_transaction_queue()?;
            let executor = self.main_executor()?;
            // CompatUI holds the actual Lazy<Transitions>; an inverse strong
            // edge would keep the entire WM graph alive after its retirement.
            let component = Arc::downgrade(self);
            let transitions = Arc::new(move || {
                let owner = component.upgrade().ok_or_else(retired)?;
                owner.transitions()
            });
            let dock = DockStateReader::new(context.clone());
            let configuration = self.compat_configuration.get(|| CompatUIConfiguration::new(
                context.clone(), executor.clone(), self.source(),
            ))?;
            let command = CompatUIShellCommandHandler::new(&self.commands()?, configuration.clone());
            CompatUIController::new(
                context, &init, &shell, &display, &insets, &ime, sync, executor,
                transitions, dock, configuration, command, self.source(),
            )
        })
    }

    pub fn task_stack_listeners(&self) -> Result<Arc<TaskStackListenerImpl>, CallbackFailure> {
        self.task_stack_listeners.get(|| {
            let handler = self.main_handler()?;
            TaskStackListenerImpl::new(&handler, self.source())
        })
    }

    pub fn recent_tasks_controller(&self) -> Result<Option<Arc<RecentTasksController>>, CallbackFailure> {
        self.recent_tasks.get(|| {
            let init = self.shell_init()?;
            let shell = self.shell_controller()?;
            let commands = self.commands()?;
            let listeners = self.task_stack_listeners()?;
            let manager = self.root.activity_task_manager()?;
            let desktop = self.desktop_task_repository()?;
            RecentTasksController::create(
                self.root.inward_context(), &init, &shell, &commands, &listeners,
                manager, desktop.as_ref(), self.classes.desktop_mode.clone(), self.main_executor()?,
                self.logging.clone(), self.source(),
            ).map(Arc::new)
        }).map(|value| value.as_ref().clone())
    }

    pub fn recent_tasks(&self) -> Result<Option<Arc<RecentTasksImpl>>, CallbackFailure> {
        Ok(self.recent_tasks_controller()?.map(|controller| controller.as_recent_tasks()))
    }

    fn desktop_task_repository(&self) -> Result<Option<Arc<dyn DesktopModeTaskRepository>>, CallbackFailure> {
        self.desktop_tasks.get(|| {
            if self.classes.desktop_mode.is_any_enabled()? {
                return Err(missing("DesktopModeTaskRepository"));
            }
            Ok(Arc::new(None))
        })
            .map(|value| value.as_ref().clone())
    }
    fn drag_and_drop(&self) -> Result<Arc<Option<DragAndDropBindings>>, CallbackFailure> {
        self.drag_and_drop.get(|| {
            let context = self.context()?;
            // Constructor arguments to create are evaluated before the original
            // resource predicate. They resolve to the same scoped providers.
            self.shell_init()?;
            self.shell_controller()?;
            self.commands()?;
            self.display_controller()?;
            let _logger = native_ui_event_logger_sdk::UiEventLogger::new();
            self.icon_provider()?;
            self.main_executor()?;
            if wm_shell_base_module::drag_and_drop_enabled(&context)? {
                self.defer_optional_controller("DragAndDropController")?;
            }
            Ok(Arc::new(None))
        })
    }

    fn unfold_animation(&self) -> Result<Option<Arc<dyn UnfoldAnimation>>, CallbackFailure> {
        if self.root.unfold_progress()?.provider.is_some() {
            return Err(missing("UnfoldAnimationController"));
        }
        Ok(None)
    }

    fn window_decor_view_model(self: &Arc<Self>) -> Result<Arc<WindowDecorBindings>, CallbackFailure> {
        self.window_decor.get(|| {
            let context = self.root.inward_context();
            let handler = self.main_handler()?;
            let executor = self.main_executor()?;
            let choreographer = concurrency::provide_shell_main_choreographer(&executor)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let organizer = self.task_organizer()?;
            let displays = self.display_controller()?;
            let queue = self.sync_transaction_queue()?;
            self.transitions()?;
            self.split_screen_controller()?;
            if self.classes.desktop_mode.is_any_enabled()? {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "DesktopModeWindowDecorViewModel provider is incomplete")));
            }
            let caption = CaptionWindowDecorViewModel::new(context, handler.as_ref().clone(),
                choreographer, &organizer, displays, queue, &self.classes.transitions)?;
            Ok(Arc::new(WindowDecorBindings::from_same(caption)))
        })
    }

    /// Original reference phone provider uses the base FullscreenTaskListener.
    /// The optional override is unbound in WMShellModule.
    pub fn fullscreen_task_listener(self: &Arc<Self>) -> Result<Arc<FullscreenTaskListener>, CallbackFailure> {
        self.fullscreen_task_listener.get(|| {
            let init = self.shell_init()?;
            let organizer = self.task_organizer()?;
            let sync = self.sync_transaction_queue()?;
            let recent = self.recent_tasks_controller()?.map(|value| value as Arc<dyn RecentTasks>);
            let decor = self.window_decor_view_model()?.tasks.clone();
            FullscreenTaskListener::new(Some(&init), Some(&organizer), sync, recent, Some(decor),
                self.classes.transitions.clone(), self.logging.clone(), self.source())
        })
    }

    /// Same three phone-owned components are constructed before Base filters the Optional.
    pub fn freeform_components(self: &Arc<Self>) -> Result<Option<Arc<FreeformComponents>>, CallbackFailure> {
        self.freeform.get(|| {
            let components = self.dynamic_freeform.get(|| {
                let source = self.root.inward_context().rooted()?;
                let context = Context::from_borrowed(source.as_abi());
                let init = self.shell_init()?;
                let organizer = self.task_organizer()?;
                let repository = self.desktop_task_repository()?;
                let decor = self.window_decor_view_model()?;
                let listener = wm_shell_module::provide_freeform_task_listener(&context, &init,
                    &organizer, repository, &decor, self.classes.desktop_mode.clone())?;
                let transitions = self.transitions()?;
                let handler = wm_shell_module::provide_freeform_task_transition_handler(&init,
                    &transitions, &decor, &self.classes.transitions)?;
                let observer = wm_shell_module::provide_freeform_task_transition_observer(
                    &context, &init, &transitions, &decor, &self.classes.transitions)?;
                Ok(wm_shell_module::provide_freeform_components(listener, handler, observer))
            })?;
            let source = self.root.inward_context().rooted()?;
            let context = Context::from_borrowed(source.as_abi());
            wm_shell_base_module::provide_freeform_components(Some(components), &context).map(Arc::new)
        }).map(|value| value.as_ref().clone())
    }

    /// The phone override constructs the original controller before reading support.
    pub fn one_handed_controller(&self) -> Result<Option<Arc<OneHandedController>>, CallbackFailure> {
        self.one_handed_controller.get(|| {
            if self.basic_ui_validation {
                self.defer_optional_controller("OneHandedController")?;
                return Ok(Arc::new(None));
            }
            let controller = self.dynamic_one_handed()?;
            wm_shell_base_module::provides_one_handed_controller(Some(controller)).map(Arc::new)
        }).map(|value| value.as_ref().clone())
    }

    fn dynamic_one_handed(&self) -> Result<Arc<OneHandedController>, CallbackFailure> {
        self.dynamic_one_handed.get(|| {
            let context = self.root.inward_context();
            let init = self.shell_init()?;
            let commands = self.commands()?;
            let shell = self.shell_controller()?;
            let outer = context.rooted()?;
            let manager = Context::from_borrowed(outer.as_abi()).window_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let displays = self.display_controller()?;
            let layout = self.one_handed_layout.get(|| DisplayLayout::new_empty().map(Arc::new))?;
            let task_stack = self.task_stack_listeners()?;
            let logger = native_ui_event_logger_sdk::UiEventLogger::new();
            let jank = native_interaction_jank_monitor_sdk::InteractionJankMonitor::get_instance()?;
            let executor = self.main_executor()?;
            let handler = self.main_handler()?;
            wm_shell_module::provide_one_handed_controller(context, &init, &commands, &shell,
                &manager, &displays, &layout, &task_stack, logger, &jank, executor,
                handler.as_ref().clone(), self.source())
        })
    }

    /// Same resident OneHanded interface consumed by the SysUI component.
    pub fn one_handed(&self) -> Result<Option<Arc<OneHandedResident>>, CallbackFailure> {
        self.one_handed.get(|| {
            let controller = self.one_handed_controller()?;
            Ok(Arc::new(wm_shell_base_module::provide_one_handed_resident(controller)))
        }).map(|value| value.as_ref().clone())
    }

    fn dynamic_split_screen(self: &Arc<Self>)
        -> Result<Arc<SplitScreenController>, CallbackFailure> {
        self.dynamic_split_screen.get(|| {
            let context = self.root.inward_context();
            let init = self.shell_init()?;
            let commands = self.commands()?;
            let shell = self.shell_controller()?;
            let organizer = self.task_organizer()?;
            let sync = self.sync_transaction_queue()?;
            let root_tda = self.root_task_display_area()?;
            let displays = self.display_controller()?;
            let ime = self.display_ime_controller()?;
            let insets = self.display_insets_controller()?;
            let drag = self.drag_and_drop()?;
            let transitions = self.transitions()?;
            let pool = self.transaction_pool()?;
            let icons = self.icon_provider()?;
            let recent = self.recent_tasks_controller()?;
            let main = self.main_executor()?;
            SplitScreenController::new(context, &init, &commands, &shell, &organizer,
                &sync, &root_tda, &displays, &ime, &insets,
                drag.as_ref().as_ref().map(|controller| &controller.split_screen),
                &transitions, &pool, icons, recent.as_ref(), main, self.classes.transitions.clone(),
                self.classes.split_layout.clone(), self.source())
        })
    }

    /// Original base support test runs after evaluating the dynamic controller.
    pub fn split_screen_controller(self: &Arc<Self>)
        -> Result<Option<Arc<SplitScreenController>>, CallbackFailure> {
        self.split_screen_controller.get(|| {
            if self.basic_ui_validation {
                self.defer_optional_controller("SplitScreenController")?;
                return Ok(Arc::new(None));
            }
            let controller = self.dynamic_split_screen()?;
            let context = self.context()?;
            let supported = native_activity_task_manager_sdk::supports_split_screen_multi_window(
                context.as_abi())?;
            Ok(Arc::new(supported.then_some(controller)))
        }).map(|value| value.as_ref().clone())
    }

    /// Original provides-SplitScreen projection of the selected phone controller.
    pub fn split_screen(self: &Arc<Self>) -> Result<Option<Arc<SplitScreen>>, CallbackFailure> {
        self.split_screen.get(|| {
            Ok(Arc::new(self.split_screen_controller()?.map(|controller| controller.as_split_screen())))
        }).map(|value| value.as_ref().clone())
    }

    fn shared_background_executor(&self) -> Result<Arc<HandlerExecutor>, CallbackFailure> {
        self.background_executor.get(|| {
            let handler = concurrency::provide_shared_background_handler()?;
            Ok(concurrency::provide_shared_background_executor(&handler, self.source()))
        })
    }

    fn shell_window_manager_wrapper(&self) -> Result<Arc<WindowManagerShellWrapper>, CallbackFailure> {
        self.window_manager_wrapper.get(||
            WindowManagerShellWrapper::new(self.main_executor()?, self.source()))
    }

    fn bubble_logger(&self) -> Result<Arc<BubbleLogger>, CallbackFailure> {
        self.bubble_logger.get(|| Ok(wm_shell_module::provide_bubble_logger(
            native_ui_event_logger_sdk::UiEventLogger::new())))
    }

    fn bubble_positioner(&self) -> Result<Arc<BubblePositioner>, CallbackFailure> {
        self.bubble_positioner.get(|| {
            let manager = self.context()?.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            wm_shell_module::provide_bubble_positioner(self.root.inward_context(), manager)
        })
    }

    fn bubble_data(&self) -> Result<Arc<BubbleData>, CallbackFailure> {
        self.bubble_data.get(|| wm_shell_module::provide_bubble_data(self.root.inward_context(),
            self.bubble_logger()?, self.bubble_positioner()?, self.main_executor()?))
    }

    /// Phone BubbleController uses the raw OneHanded override, the same task-view
    /// transitions, and the same WindowManagerShellWrapper as Shell's other consumers.
    pub fn bubble_controller(self: &Arc<Self>) -> Result<Arc<BubbleController>, CallbackFailure> {
        self.bubble_controller.get(|| {
            let inward = self.root.inward_context();
            let context = self.context()?;
            let init = self.shell_init()?;
            let commands = self.commands()?;
            let shell = self.shell_controller()?;
            let data = self.bubble_data()?;
            let floating = self.floating_content.get(FloatingContentCoordinator::new)?;
            let status_bar = self.root.status_bar()?;
            let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            let wrapper = self.shell_window_manager_wrapper()?;
            let users = self.root.user_manager()?;
            let launcher = context.launcher_apps()?;
            let task_stack = self.task_stack_listeners()?;
            let logger = self.bubble_logger()?;
            let organizer = self.task_organizer()?;
            let positioner = self.bubble_positioner()?;
            let display = self.display_controller()?;
            let one_handed = self.dynamic_one_handed()?;
            let drag = self.drag_and_drop()?;
            let main = self.main_executor()?;
            let handler = self.main_handler()?;
            let background = self.shared_background_executor()?;
            let task_views = self.task_view_transitions()?;
            let sync = self.sync_transaction_queue()?;
            let windows = self.root.window_manager()?;
            wm_shell_module::provide_bubble_controller(inward, &init, &commands, &shell,
                data, floating, Some(status_bar), manager, &wrapper, users, launcher,
                &task_stack, logger, &organizer, positioner, &display, Some(&one_handed),
                drag.as_ref().as_ref().map(|controller| &controller.bubbles),
                main, handler.as_ref().clone(), background, task_views, sync, Some(windows),
                self.classes.bubbles.clone(), self.source())
        })
    }

    /// The original WM binding retains the actual BubbleController implementation.
    pub fn bubbles(self: &Arc<Self>) -> Result<Option<Arc<BubblesResident>>, CallbackFailure> {
        if self.basic_ui_validation { return Ok(None); }
        self.bubbles.get(|| {
            wm_shell_base_module::provide_bubbles_resident(Some(self.bubble_controller()?))
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        }).map(Some)
    }

    pub fn task_organizer(self: &Arc<Self>) -> Result<Arc<ShellTaskOrganizer>, CallbackFailure> {
        self.task_organizer.get(|| {
            let init = self.shell_init()?;
            let commands = self.commands()?;
            let compat = self.compat_ui()?;
            let unfold = self.unfold_animation()?;
            let recent = self.recent_tasks_controller()?.map(|value| value as Arc<dyn RecentTasks>);
            wm_shell_base_module::provide_shell_task_organizer(
                &self.root.inward_context(), &init, commands, compat, unfold, recent,
                self.main_executor()?, self.logging.clone(), self.source(), self.classes.transitions.clone(),
            )
        })
    }

    fn root_task_display_area(&self) -> Result<Arc<RootTaskDisplayAreaOrganizer>, CallbackFailure> {
        self.root_task_displays.get(|| RootTaskDisplayAreaOrganizer::new(
            self.main_executor()?, self.root.inward_context(), self.logging.clone(), self.source(),
        ))
    }

    pub fn transitions(self: &Arc<Self>) -> Result<Arc<Transitions>, CallbackFailure> {
        self.transitions.get(|| {
            let init = self.shell_init()?;
            let shell = self.shell_controller()?;
            let organizer = self.task_organizer()?;
            let pool = self.transaction_pool()?;
            let display = self.display_controller()?;
            let executor = self.main_executor()?;
            let handler = self.main_handler()?;
            let animation = self.animation_executor.get(|| {
                concurrency::provide_shell_animation_executor(self.source())
            })?;
            let commands = self.commands()?;
            let root_tda = self.root_task_display_area()?;
            wm_shell_base_module::provide_transitions(
                self.root.inward_context(), &init, &shell, organizer, pool, display, executor,
                handler.as_ref().clone(), animation, &commands, root_tda, self.classes.transitions.clone(),
                self.logging.clone(), self.source(),
            )
        })
    }

    pub fn shell_transitions(self: &Arc<Self>) -> Result<Arc<ShellTransitions>, CallbackFailure> {
        self.shell_transitions.get(|| Ok(self.transitions()?.as_remote_transitions()))
    }

    pub fn keyguard_transitions(self: &Arc<Self>) -> Result<Arc<KeyguardTransitions>, CallbackFailure> {
        self.keyguard_transitions.get(|| {
            let init = self.shell_init()?;
            let transitions = self.transitions()?;
            let handler = self.main_handler()?;
            KeyguardTransitionHandler::new(
                &init, &transitions, handler.as_ref().clone(), self.main_executor()?,
            )?.as_keyguard_transitions()
        })
    }

    pub fn task_view_factory(self: &Arc<Self>) -> Result<Arc<TaskViewFactoryResident>, CallbackFailure> {
        self.task_view_factory.get(|| {
            let organizer = self.task_organizer()?;
            let executor = self.main_executor()?;
            let queue = self.sync_transaction_queue()?;
            let transitions = self.task_view_transitions()?;
            let controller = wm_shell_base_module::provide_task_view_factory_controller(
                &organizer, executor, &queue, &transitions, self.source(),
            );
            wm_shell_base_module::provide_task_view_factory(&controller)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        })
    }

    fn task_view_transitions(self: &Arc<Self>) -> Result<Arc<TaskViewTransitions>, CallbackFailure> {
        self.task_view_transitions.get(||
            wm_shell_base_module::provide_task_view_transitions(&self.transitions()?))
    }

    fn icon_provider(&self) -> Result<Arc<IconProvider>, CallbackFailure> {
        self.icon_provider.get(|| {
            let class = self.classes.icon_provider.get(IconProviderClass::new)?;
            IconProvider::new(self.root.inward_context(), class)
        })
    }

    pub fn display_area_helper(&self) -> Result<Arc<DisplayAreaHelperResident>, CallbackFailure> {
        self.display_area_helper.get(|| {
            let executor = self.main_executor()?;
            let root = self.root_displays.get(|| wm_shell_base_module::provide_root_display_area_organizer(
                self.main_executor()?, self.source(),
            ))?;
            wm_shell_base_module::provide_display_area_helper(executor, root, self.source())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        })
    }

    pub fn starting_window_controller(self: &Arc<Self>) -> Result<Arc<StartingWindowController>, CallbackFailure> {
        self.starting_windows.get(|| {
            let init = self.shell_init()?;
            let shell = self.shell_controller()?;
            let organizer = self.task_organizer()?;
            let splash = self.splash_executor.get(|| {
                concurrency::provide_splash_screen_executor(self.source())
            })?;
            // WMShellModule has no StartingWindowTypeAlgorithm override in the
            // reference phone graph. TvWMComponent has a separate binding.
            let algorithm = wm_shell_base_module::provide_starting_window_type_algorithm(None);
            let icons = self.icon_provider()?;
            wm_shell_base_module::provide_starting_window_controller(
                self.root.inward_context(), &init, &shell, &organizer, splash, algorithm,
                icons, self.transaction_pool()?, self.source(),
            )
        })
    }

    pub fn starting_surface(self: &Arc<Self>) -> Result<Arc<StartingSurfaceResident>, CallbackFailure> {
        self.starting_surface.get(|| {
            let controller = self.starting_window_controller()?;
            wm_shell_base_module::provide_starting_surface(&controller)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        })
    }

    pub fn proto_log_controller(&self) -> Result<Arc<ProtoLogController>, CallbackFailure> {
        self.proto_log.get(|| {
            let init = self.shell_init()?;
            let commands = self.commands()?;
            ProtoLogController::new(&init, &commands, &self.logging)
        })
    }

    fn check_pip_binding(&self) -> Result<(), CallbackFailure> {
        let manager = self.context()?.package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let supported = manager.has_system_feature(Some("android.software.picture_in_picture"), 0)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        if supported { self.defer_optional_controller("PipController")?; }
        Ok(())
    }

    fn defer_optional_controller(&self, class: &str) -> Result<(), CallbackFailure> {
        if !self.basic_ui_validation {
            return Err(missing(class));
        }
        native_log_output::info_record(native_log_output::MAIN, "WMComponent",
            &format!("Basic SystemUI validation defers {class}"));
        Ok(())
    }

    fn create_shell_components(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.create_trigger.get(|| {
            self.display_controller()?;
            self.display_ime_controller()?;
            self.display_insets_controller()?;
            self.drag_and_drop()?;
            self.task_organizer()?;
            if self.basic_ui_validation {
                self.defer_optional_controller("BubbleController")?;
            } else {
                self.bubble_controller()?;
            }
            self.split_screen_controller()?;
            self.tabletop_mode_controller()?;
            self.check_pip_binding()?;
            self.fullscreen_task_listener()?;
            self.unfold_animation()?;
            self.freeform_components()?;
            self.recent_tasks_controller()?;
            self.one_handed_controller()?;
            self.hide_display_cutout_controller()?;
            self.transitions()?;
            self.starting_window_controller()?;
            self.proto_log_controller()?;
            self.keyguard_transitions()?;
            if self.classes.transitions.enabled()? {
                if let Some(recent_tasks) = self.recent_tasks_controller()? {
                    native_wm_shell_sysui::recents_transition_handler::RecentsTransitionHandler::new(
                        &self.shell_init()?, &self.transitions()?, &recent_tasks,
                        self.main_executor()?, self.source())?;
                }
            }
            // check_pip_binding above admits only a configuration without an active
            // PipTouchHandler. AOSP registers DefaultMixedHandler only with both
            // PipTouchHandler and SplitScreenController present.
            Ok(Arc::new(()))
        }).map(|_| ())
    }

    /// Drives the actual @ShellCreateTrigger before exporting the resident
    /// interfaces. The caller then invokes ShellInterface.onInit on the same
    /// controller, after collecting the WMComponent bindings.
    pub(crate) fn export_interfaces(self: &Arc<Self>) -> Result<WmInterfaces, CallbackFailure> {
        self.create_shell_components()?;
        let shell = self.shell_controller()?;
        let split_screen = self.split_screen()?;
        let one_handed = self.one_handed()?;
        let bubbles = self.bubbles()?;
        let task_view_factory = self.task_view_factory()?;
        let transitions = self.shell_transitions()?;
        let keyguard = self.keyguard_transitions()?;
        let starting_surface = self.starting_surface()?;
        let display_area_helper = self.display_area_helper()?;
        let recent_tasks = self.recent_tasks()?;
        if native_system_properties_read_sdk::get_int("persist.wm.debug.predictive_back", 1)? == 1 {
            self.defer_optional_controller("BackAnimationController")?;
        }
        Ok(WmInterfaces {
            shell, split_screen, one_handed, bubbles, task_view_factory, transitions, keyguard,
            starting_surface, display_area_helper, recent_tasks,
        })
    }
}

fn missing(binding: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, format!("Reference WMComponent requires {binding}")))
}

fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe, "CompatUI's WMComponent was retired",
    ))
}
