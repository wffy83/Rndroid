// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! OverviewCommandHelper's MAIN queue and the original atomic command gates.
use super::{overview_component_observer::OverviewComponentObserver,
    task_animation_manager::{RecentsAnimationController, RecentsAnimationEvent, RecentsAnimationTargets, TaskAnimationManager}};
use crate::{config::feature_flags::FeatureFlags, launcher::{CreatedLauncher, Launcher},
    launcher_state::LauncherState, quickstep::views::recents_view::RecentsView,
    util::{activity_tracker::SchedulerCallback, looper_executor::{LooperExecutor, Runnable}},
};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_task_snapshot_sdk::TaskSnapshot;
use native_view_client::ViewWeak;
use std::{collections::VecDeque, sync::{Arc, Mutex, MutexGuard, PoisonError, Weak}};

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Command { Show, KeyboardInput, Hide, Toggle, Home }

impl Command {
    fn takes_keyboard_focus(self) -> bool { matches!(self, Self::KeyboardInput | Self::Hide) }
}
struct CommandInfo {
    kind: Command,
    created: i64,
    animation: Mutex<Option<CommandAnimation>>,
}

struct CommandAnimation {
    consumer: u64,
    view: Option<(ViewWeak, Arc<RecentsAnimationController>)>,
    launcher_transition: Option<i32>,
}

impl CommandAnimation {
    fn detach(self, snapshots: &[(i32, TaskSnapshot)]) -> Result<(), CallbackFailure> {
        let Some((view, controller)) = self.view else { return Ok(()); };
        if !view.is_alive() { return Ok(()); }
        unsafe {
            RecentsView::with_view(&view.rooted()?, |overview, view| {
                let canceled = self.launcher_transition.map_or(Ok(()), |generation|
                    overview.cancel_launcher_transition(generation));
                canceled.and(overview.cancel_bound_recents_animation(view, &controller, snapshots))
            })
        }
    }
}

impl CommandInfo {
    fn animation(&self) -> MutexGuard<'_, Option<CommandAnimation>> {
        self.animation.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take_animation(&self) -> Option<CommandAnimation> {
        self.animation().take()
    }
}

struct AwaitLauncher {
    owner: Weak<OverviewCommandHelper>,
    command: Arc<CommandInfo>,
    controller: Arc<RecentsAnimationController>,
    targets: Arc<RecentsAnimationTargets>,
}

impl SchedulerCallback<Launcher> for AwaitLauncher {
    fn init(&self, _launcher: &CreatedLauncher, _already_on_home: bool) -> Result<bool, CallbackFailure> {
        if let Some(owner) = self.owner.upgrade() {
            let helper = Arc::downgrade(&owner);
            let command = self.command.clone();
            let controller = self.controller.clone();
            let targets = self.targets.clone();
            let source = owner.context.rooted()?.shared_application_reference();
            owner.main.post(Runnable::new(move || {
                if let Some(helper) = helper.upgrade() {
                    if let Some(launcher) = Launcher::created_activity()? {
                        helper.start_overview_animation(&launcher, &command, &controller, &targets)?;
                    }
                }
                Ok(())
            }), &source)?;
        }
        Ok(false)
    }
}

const MAX_QUEUE_SIZE: usize = 3;
pub struct OverviewCommandHelper {
    context: InwardApplicationContext,
    main: LooperExecutor,
    observer: Arc<OverviewComponentObserver>,
    animation: Arc<TaskAnimationManager>,
    awaiting_launcher: Mutex<Option<Arc<AwaitLauncher>>>,
    commands: Mutex<VecDeque<Arc<CommandInfo>>>,
    same: Weak<Self>,
}

impl OverviewCommandHelper {
    pub fn new(context: InwardApplicationContext, main: LooperExecutor,
        observer: Arc<OverviewComponentObserver>, animation: Arc<TaskAnimationManager>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            context, main, observer, animation, awaiting_launcher: Mutex::new(None),
            commands: Mutex::new(VecDeque::with_capacity(MAX_QUEUE_SIZE)),
            same: same.clone(),
        })
    }

    fn queue(&self) -> MutexGuard<'_, VecDeque<Arc<CommandInfo>>> {
        self.commands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Check admission before executing on MAIN, as when both Binder callbacks
    /// arrive during an in-flight button transition.
    pub fn add_command(&self, kind: Command) -> Result<(), CallbackFailure> {
        if self.queue().len() >= MAX_QUEUE_SIZE { return Ok(()); }
        let command = Arc::new(CommandInfo {
            kind, created: native_system_clock_client::elapsed_realtime(), animation: Mutex::new(None),
        });
        let same = self.same.clone();
        let source = self.context.rooted()?.shared_application_reference();
        self.main.execute(Runnable::new(move || {
            if let Some(owner) = same.upgrade() { owner.enqueue(command.clone())?; }
            Ok(())
        }), &source)
    }

    fn enqueue(&self, command: Arc<CommandInfo>) -> Result<(), CallbackFailure> {
        let run = {
            let mut queue = self.queue();
            if queue.len() >= MAX_QUEUE_SIZE { return Ok(()); }
            let was_empty = queue.is_empty();
            queue.push_back(command);
            was_empty
        };
        if run { self.execute_next()?; }
        Ok(())
    }

    fn execute_next(&self) -> Result<(), CallbackFailure> {
        loop {
            let head = self.queue().front().cloned();
            let Some(head) = head else { return Ok(()); };
            match self.execute(&head) {
                Ok(false) => return Ok(()),
                Ok(true) => {},
                Err(error) => {
                    self.remove_head(&head);
                    let _ = self.retire_command(&head);
                    return Err(error);
                }
            }
            if !self.remove_head(&head) { return Ok(()); }
        }
    }

    fn remove_head(&self, finished: &Arc<CommandInfo>) -> bool {
        let retired = {
            let mut queue = self.queue();
            if queue.front().is_some_and(|head| Arc::ptr_eq(head, finished)) {
                queue.pop_front()
            } else {
                None
            }
        };
        retired.is_some()
    }

    fn schedule_next_task(&self, finished: &Arc<CommandInfo>) -> Result<(), CallbackFailure> {
        if self.remove_head(finished) { self.execute_next()?; }
        Ok(())
    }

    pub fn clear_pending_commands(&self) -> Result<(), CallbackFailure> {
        let retired = std::mem::take(&mut *self.queue());
        let mut result = self.clear_launcher_callback();
        for command in retired {
            result = result.and(self.retire_command(&command));
        }
        result
    }

    fn retire_command(&self, command: &CommandInfo) -> Result<(), CallbackFailure> {
        let Some(animation) = command.take_animation() else { return Ok(()); };
        let consumer = animation.consumer;
        animation.detach(&[]).and(self.animation.finish_consumer(consumer, false, false))
    }

    fn clear_launcher_callback(&self) -> Result<(), CallbackFailure> {
        Self::unregister_launcher_callback(self.take_launcher_callback())
    }

    fn take_launcher_callback(&self) -> Option<Arc<AwaitLauncher>> {
        self.awaiting_launcher.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn unregister_launcher_callback(callback: Option<Arc<AwaitLauncher>>) -> Result<(), CallbackFailure> {
        if let Some(callback) = callback {
            let callback: Arc<dyn SchedulerCallback<Launcher>> = callback;
            crate::image::class_fields()?.activity_tracker()?.unregister_callback(&Some(callback))?;
        }
        Ok(())
    }

    fn visible_launcher(&self) -> Result<Option<CreatedLauncher>, CallbackFailure> {
        if !self.observer.is_home_and_overview_same() {
            return Ok(None);
        }
        let Some(activity) = Launcher::created_activity()? else { return Ok(None); };
        let visible = unsafe {
            activity.with_activity(|launcher| -> Result<_, CallbackFailure> {
                if !launcher.is_started() {
                    return Ok(false);
                }
                Ok(launcher.has_been_resumed() || launcher.state_manager()?.state() == LauncherState::Overview)
            })
        }?;
        Ok(visible.then_some(activity))
    }

    fn visible_overview(launcher: &CreatedLauncher) -> Result<bool, CallbackFailure> {
        unsafe {
            launcher.with_activity(|launcher| {
                if !launcher.state_manager()?.state().has_overview_ui() {
                    return Ok(false);
                }
                if launcher.has_been_resumed() {
                    return Ok(true);
                }
                launcher.with_overview_panel(|overview, _| Ok(overview.has_running_task_view()))
            })
        }
    }

    fn execute(&self, command: &Arc<CommandInfo>) -> Result<bool, CallbackFailure> {
        if let Some(launcher) = self.visible_launcher()? {
            if Self::visible_overview(&launcher)? {
                return self.execute_in_overview(&launcher, command);
            }
        }
        if command.kind == Command::Hide && !self.can_open_keyboard_quick_switch()? {
            return Ok(true);
        }
        self.enter_overview(command).map(|started| !started)
    }

    fn execute_in_overview(&self, launcher: &CreatedLauncher, command: &Arc<CommandInfo>)
        -> Result<bool, CallbackFailure> {
        match command.kind {
            Command::Show => Ok(true),
            Command::Home => unsafe {
                launcher.with_activity(|launcher| launcher.with_overview_panel(|overview, _|
                    overview.start_home()))?;
                Ok(true)
            },
            Command::Hide | Command::Toggle => unsafe {
                launcher.with_activity(|launcher| launcher.with_overview_panel(|overview, view| {
                    let next = command.kind == Command::Toggle;
                    if let Some(card) = overview.selected_task_view(view, next)? {
                        let owner = self.same.clone();
                        let command = command.clone();
                        let completed = Arc::new(move || {
                            let Some(helper) = owner.upgrade() else { return Ok(()); };
                            let source = helper.context.rooted()?.shared_application_reference();
                            let owner = Arc::downgrade(&helper);
                            let command = command.clone();
                            helper.main.post(Runnable::new(move || {
                                owner.upgrade().map_or(Ok(()), |owner| owner.schedule_next_task(&command))
                            }), &source)
                        });
                        if overview.launch_task_card(&card, Some(completed))? {
                            return Ok(false);
                        }
                    }
                    overview.start_home()?;
                    Ok(true)
                }))
            },
            Command::KeyboardInput => self.enter_overview(command).map(|started| !started),
        }
    }

    fn can_open_keyboard_quick_switch(&self) -> Result<bool, CallbackFailure> {
        if !FeatureFlags::enable_keyboard_quick_switch(&self.context)? { return Ok(false); }
        if !self.observer.is_home_and_overview_same() { return Ok(false); }
        let Some(activity) = Launcher::created_activity()? else { return Ok(false); };
        unsafe {
            activity.with_activity(|launcher| {
                if !launcher.has_taskbar_manager() { return Ok(false); }
                let device = launcher.device_profile()?;
                Ok(device.is_tablet || device.is_two_panels)
            })
        }
    }

    fn enter_overview(&self, command: &Arc<CommandInfo>) -> Result<bool, CallbackFailure> {
        if let Some(launcher) = self.visible_launcher()? {
            let live_tile = unsafe {
                launcher.with_activity(|launcher| -> Result<_, CallbackFailure> {
                    Ok(launcher.state_manager()?.state() == LauncherState::Overview)
                })
            }?;
            if !live_tile || Self::visible_overview(&launcher)? {
                return self.switch_to_visible_overview(&launcher, command).map(|()| true);
            }
        }
        let fields = crate::image::class_fields()?;
        if !fields.task_animation_manager_fields.shell_transitions_enabled()? {
            return Err(crate::boundary("Quickstep's legacy Recents runner requires the WMCore legacy controller"));
        }
        let proxy = fields.system_ui_proxy(&self.context)?;
        let intent = self.observer.overview_intent()?;
        let top = native_activity_task_manager_sdk::ActivityTaskManager::get_instance()?
            .query_tasks(1, false, false, 0)?.into_iter().next();
        let desktop = fields.desktop_task_fields.mode_supported()?;
        let home_on_top = top.as_ref().is_some_and(|task|
            task.activity_type() == 2 || (desktop && task.windowing_mode() == 5));
        let owner = self.same.clone();
        let tracked = command.clone();
        let started = self.animation.start_or_continue(&proxy, &intent, !home_on_top, Arc::new(move |event| {
            owner.upgrade().map_or(Ok(()), |helper| helper.on_recents_animation(&tracked, event))
        }))?;
        let Some(started) = started else { return Ok(false); };
        *command.animation() = Some(CommandAnimation {
            consumer: started.consumer, view: None, launcher_transition: None,
        });
        if let Some((controller, targets)) = started.running {
            self.on_recents_animation(command, &RecentsAnimationEvent::Started(controller, targets))?;
        }
        Ok(true)
    }

    fn on_recents_animation(&self, command: &Arc<CommandInfo>, event: &RecentsAnimationEvent)
        -> Result<(), CallbackFailure> {
        match event {
            RecentsAnimationEvent::Started(controller, targets) => {
                if !self.queue().front().is_some_and(|head| Arc::ptr_eq(head, command)) {
                    return self.retire_command(command);
                }
                if let Some(launcher) = Launcher::created_activity()? {
                    return self.start_overview_animation(&launcher, command, controller, targets);
                }
                self.clear_launcher_callback()?;
                let callback = Arc::new(AwaitLauncher {
                    owner: self.same.clone(), command: command.clone(), controller: controller.clone(),
                    targets: targets.clone(),
                });
                self.awaiting_launcher.lock().unwrap_or_else(PoisonError::into_inner).replace(callback.clone());
                unsafe { crate::image::class_fields()?.activity_tracker()?.register_callback(Some(callback)) }
            }
            RecentsAnimationEvent::Canceled(snapshots) => {
                self.on_animation_interrupted(command, snapshots)
            }
            RecentsAnimationEvent::ConsumerSwitched | RecentsAnimationEvent::Finished => {
                self.on_animation_interrupted(command, &[])
            }
            RecentsAnimationEvent::TasksAppeared(targets) => {
                if targets.is_empty() { return Ok(()); }
                let bound = command.animation().as_ref()
                    .and_then(|animation| animation.view.clone().map(|view| (animation.consumer, view)));
                let Some((consumer, (view, controller))) = bound else { return Ok(()); };
                if !view.is_alive() || !self.animation.is_current(consumer, &controller) { return Ok(()); }
                unsafe {
                    RecentsView::with_view(&view.rooted()?, |overview, view|
                        overview.on_recents_tasks_appeared(view, targets))
                }
            }
        }
    }

    fn on_animation_interrupted(&self, command: &Arc<CommandInfo>, snapshots: &[(i32, TaskSnapshot)])
        -> Result<(), CallbackFailure> {
        let cleanup = command.take_animation().map_or(Ok(()), |animation| animation.detach(snapshots));
        if !self.queue().front().is_some_and(|head| Arc::ptr_eq(head, command)) {
            return cleanup;
        }
        let cleanup = cleanup.and(self.clear_launcher_callback());
        // A replacement consumer must be bound before the queued command can
        // request another transition.
        let owner = self.same.clone();
        let command = command.clone();
        let next = self.context.rooted().and_then(|context| self.main.post(Runnable::new(move ||
            owner.upgrade().map_or(Ok(()), |owner| owner.schedule_next_task(&command))),
            &context.shared_application_reference()));
        cleanup.and(next)
    }

    fn start_overview_animation(&self, launcher: &CreatedLauncher, command: &Arc<CommandInfo>,
        controller: &Arc<RecentsAnimationController>, targets: &Arc<RecentsAnimationTargets>)
        -> Result<(), CallbackFailure> {
        let Some(consumer) = command.animation().as_ref().map(|animation| animation.consumer) else {
            return Ok(());
        };
        if !self.animation.is_current(consumer, controller) { return Ok(()); }
        if !self.queue().front().is_some_and(|head| Arc::ptr_eq(head, command)) {
            return self.retire_command(command);
        }
        self.clear_launcher_callback()?;
        let started = (|| unsafe {
            launcher.with_activity(|launcher| launcher.with_overview_panel(|overview, view| {
                let original = overview.original_view()?;
                if let Some(animation) = command.animation().as_mut() {
                    animation.view = Some((original, controller.clone()));
                }
                overview.set_recents_animation_targets(view, controller, targets, None)
            }))?;
            let owner = self.same.clone();
            let tracked = command.clone();
            let targets = targets.clone();
            let transition = launcher.with_activity(|launcher| launcher.state_manager()?.start_recents_state_transition(
                LauncherState::Overview, Box::new(move |success| {
                    let Some(owner) = owner.upgrade() else { return Ok(()); };
                    let Some(animation) = tracked.take_animation() else { return Ok(()); };
                    let complete = (|| {
                        let Some((view, controller)) = animation.view else { return Ok(()); };
                        if !view.is_alive() || !owner.animation.is_current(animation.consumer, &controller) {
                            return Ok(());
                        }
                        RecentsView::with_view(&view.rooted()?, |overview, view| {
                            let focused = if success && tracked.kind.takes_keyboard_focus() {
                                overview.focus_keyboard_selection(view)
                            } else { Ok(()) };
                            focused.and(overview.finish_atomic_recents_animation(view, &controller, &targets, success))
                        })
                    })();
                    complete.and(owner.animation.finish_consumer(animation.consumer, success, false))
                        .and(owner.schedule_next_task(&tracked))
                })))?;
            if let Some(animation) = command.animation().as_mut() {
                animation.launcher_transition = transition;
            }
            Ok(())
        })();
        if started.is_err() {
            self.remove_head(command);
            return started.and(self.retire_command(command));
        }
        started
    }

    fn switch_to_visible_overview(&self, launcher: &CreatedLauncher, command: &Arc<CommandInfo>)
        -> Result<(), CallbackFailure> {
        let owner = self.same.clone();
        let command = command.clone();
        unsafe {
            launcher.with_activity(|launcher| launcher.state_manager()?.go_to_state_with_completion(
                LauncherState::Overview, Some(Box::new(move |success| {
                    let Some(owner) = owner.upgrade() else { return Ok(()); };
                    let focused = if success && command.kind.takes_keyboard_focus() {
                        owner.focus_visible_overview()
                    } else { Ok(()) };
                    focused.and(owner.schedule_next_task(&command))
                }))))
        }
    }

    fn focus_visible_overview(&self) -> Result<(), CallbackFailure> {
        let Some(launcher) = self.visible_launcher()? else { return Ok(()); };
        if !Self::visible_overview(&launcher)? { return Ok(()); }
        unsafe {
            launcher.with_activity(|launcher| launcher.with_overview_panel(|overview, view|
                overview.focus_keyboard_selection(view)))
        }
    }

    pub fn end_live_tile(&self) -> Result<(), CallbackFailure> {
        if let Some(launcher) = self.visible_launcher()? {
            if Self::visible_overview(&launcher)? {
                unsafe {
                    launcher.with_activity(|launcher| launcher.with_overview_panel(|recents, view|
                        recents.finish_recents_animation(view, true, None)))?;
                }
            }
        }
        Ok(())
    }

}
