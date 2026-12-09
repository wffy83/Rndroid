// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Dimmer state, child color surface and alpha animation.

use super::{
    display_area::{
        ordering_failure, AreaParent, DisplayAreaNode, DisplayAreaObject, PendingTransactionLease,
    },
    display_content::DisplayContent,
    surface_animator::{attach_animation_leash, RunningAnimationOwner},
    task::Task,
    window_animation_spec::AnimationSpec,
    window_container_sync::ContainerSync,
    window_state::WindowState,
    wms_instance::WindowManagerService,
};
use native_framework::{
    native_handler_runtime::CallbackFailure,
    native_rect::Rect,
    native_surface_control_client::{
        SurfaceControl, SurfaceControlBuilder, SurfaceCreateError, Transaction,
    },
};
use std::sync::{Arc, Mutex, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
type TransactionOwner = Arc<Mutex<Option<Transaction>>>;

#[derive(Clone)]
pub(super) enum DimHost {
    Task(Arc<Task>),
    Area(Arc<DisplayAreaNode>),
    Display(Arc<DisplayContent>),
}

impl DimHost {
    pub(super) fn find(mut parent: Option<AreaParent>) -> Result<Option<Self>> {
        while let Some(current) = parent {
            match &current {
                AreaParent::Task(task) => {
                    let task = upgrade(task)?;
                    if task.owns_dimmer()? {
                        return Ok(Some(Self::Task(task)));
                    }
                }
                AreaParent::DisplayArea(area) => {
                    let area = upgrade(area)?;
                    if area.has_dimmer() {
                        return Ok(Some(Self::Area(area)));
                    }
                }
                AreaParent::DisplayContent(display) => {
                    return Ok(Some(Self::Display(upgrade(display)?)));
                }
                _ => {}
            }
            parent = current.parent_for_input()?;
        }
        Ok(None)
    }

    pub(super) fn for_task(task: &Arc<Task>) -> Result<Option<Self>> {
        if task.owns_dimmer()? {
            Ok(Some(Self::Task(task.clone())))
        } else {
            Self::find(task.parent_for_ordering())
        }
    }

    pub(super) fn identity(&self) -> usize {
        (match self {
            Self::Task(task) => Arc::as_ptr(task).cast::<()>(),
            Self::Area(area) => Arc::as_ptr(area).cast::<()>(),
            Self::Display(display) => Arc::as_ptr(display).cast::<()>(),
        }) as usize
    }

    fn with_dimmer<T>(&self, run: impl FnOnce(&mut DimmerState) -> Result<T>) -> Result<T> {
        match self {
            Self::Task(task) => task.with_dimmer(run),
            Self::Area(area) => area.with_dimmer(run),
            Self::Display(display) => display.with_dimmer(run),
        }
    }

    fn display(&self) -> Result<Arc<DisplayContent>> {
        match self {
            Self::Task(task) => task.display_for_app_animation()?,
            Self::Area(area) => area.display_for_window_context()?,
            Self::Display(display) => Some(display.clone()),
        }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn surface(&self) -> Result<Arc<SurfaceControl>> {
        match self {
            Self::Task(task) => task.surface_control(),
            Self::Area(area) => area.surface_control(),
            Self::Display(display) => {
                return display.policy_surface_control().map_err(ordering_failure)
            }
        }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn pending_transaction(&self) -> Result<TransactionOwner> {
        match self {
            Self::Task(task) => task.pending_transaction(),
            Self::Area(area) => area.pending_transaction(),
            Self::Display(display) => display.pending_transaction_for_container(),
        }
    }

    fn sync_transaction(&self) -> Result<TransactionOwner> {
        match self {
            Self::Task(task) => task.sync_transaction_for_children(),
            Self::Area(area) => area
                .with_sync_container(|state| state.sync_transaction_reference())?
                .owner(),
            Self::Display(display) => display
                .with_sync_container(|state| state.sync_transaction_reference())?
                .owner(),
        }
    }

    fn bounds(&self) -> Result<Rect> {
        let mut bounds = match self {
            Self::Task(task) => {
                let mut bounds = task.dim_bounds_for_input()?;
                if task.windowing_mode_for_launch()? == 5 {
                    let task_bounds = task.bounds_for_metrics()?;
                    bounds.offset_to(
                        bounds.left.wrapping_sub(task_bounds.left),
                        bounds.top.wrapping_sub(task_bounds.top),
                    );
                } else {
                    bounds.offset_to(0, 0);
                }
                return Ok(bounds);
            }
            Self::Area(area) => {
                area.configuration_pair()
                    .map_err(ordering_failure)?
                    .0
                    .window
                    .bounds
            }
            Self::Display(display) => {
                display
                    .configuration_pair_for_child()
                    .map_err(ordering_failure)?
                    .0
                    .window
                    .bounds
            }
        };
        bounds.offset_to(0, 0);
        Ok(bounds)
    }

    fn name(&self) -> Result<Vec<u16>> {
        Ok(match self {
            Self::Task(task) => task.area_name(),
            Self::Area(area) => area.area_name(),
            Self::Display(display) => {
                let info = display
                    .display_info_for_policy()
                    .map_err(ordering_failure)?;
                format!(
                    r#"Display {} name="{}""#,
                    display.display_id_for_root(),
                    info.name.as_deref().unwrap_or("null")
                )
                .encode_utf16()
                .collect()
            }
        })
    }

    fn suppress_for_recents(&self) -> Result<bool> {
        fn has_suppressed_task(children: Vec<Arc<dyn DisplayAreaObject>>) -> Result<bool> {
            for child in children {
                if let Some(task) = child.clone().as_task() {
                    if !task.can_affect_system_ui_flags() {
                        return Ok(true);
                    }
                }
                if has_suppressed_task(child.animation_children()?)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }

        let children = match self {
            Self::Task(_) => return Ok(false),
            Self::Area(area) => {
                let controller = area.with_sync_container(|state| state.transition_controller())?;
                if controller.is_shell_transitions_enabled() {
                    return Ok(false);
                }
                area.animation_children()?
            }
            Self::Display(display) => {
                let controller =
                    display.with_sync_container(|state| state.transition_controller())?;
                if controller.is_shell_transitions_enabled() {
                    return Ok(false);
                }
                display.policy_area_child_snapshot()
            }
        };
        has_suppressed_task(children)
    }

    pub(super) fn dim_below(
        &self,
        requester: &Arc<WindowState>,
        alpha: f32,
        blur: i32,
    ) -> Result<()> {
        let pending = self.pending_transaction()?;
        let relative = requester
            .surface_control()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active = self.with_dimmer(|dimmer| Ok(dimmer.state.is_some()))?;
        let new_layer = if active {
            None
        } else {
            let display = self.display()?;
            let service = display.service_for_window()?;
            let parent = self.surface()?;
            let mut name: Vec<u16> = "Dim Layer for - ".encode_utf16().collect();
            name.extend(self.name()?);
            let layer = display
                .make_policy_child_surface_builder(&service)
                .and_then(|mut builder| {
                    builder
                        .set_parent_nullable(Some(parent))
                        .set_color_layer()
                        .set_name_utf16(&name)
                        .set_callsite("Dimmer.makeDimLayer")
                        .build()
                });
            match layer {
                Ok(layer) => Some(layer),
                Err(SurfaceCreateError::OutOfResources(_)) => {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM,
                        "WindowManager",
                        "OutOfResourcesException creating dim surface",
                    );
                    return Ok(());
                }
                Err(error) => return Err(error.into_callback_failure()),
            }
        };
        let mut transaction = PendingTransactionLease::new(pending).map_err(ordering_failure)?;
        self.with_dimmer(|dimmer| {
            if let Some(layer) = new_layer {
                dimmer.state = Some(DimState::new(layer));
            }
            let state = dimmer.state.as_mut().expect("DimState assigned by request");
            let transaction = transaction.transaction();
            transaction.set_relative_layer(&state.layer, &relative, -1)?;
            transaction.set_alpha(&state.layer, alpha)?;
            transaction.set_background_blur_radius(&state.layer, blur)?;
            state.dimming = true;
            state.requester = Arc::downgrade(requester);
            state.duration = requester.dim_animation_duration();
            Ok(())
        })
    }

    pub(super) fn finish_placement(&self) -> Result<()> {
        if !self.with_dimmer(|dimmer| Ok(dimmer.state.is_some()))? {
            return Ok(());
        }
        let bounds = self.bounds()?;
        let suppress = self.suppress_for_recents()?;
        let display = self.display()?;
        let service = display.service_for_window()?;
        let mut lease =
            PendingTransactionLease::new(self.sync_transaction()?).map_err(ordering_failure)?;
        let active = self.with_dimmer(|dimmer| {
            if suppress {
                dimmer.reset_dim_states();
            }
            dimmer.update(self, &display, &service, bounds, lease.transaction())
        })?;
        drop(lease);
        if active {
            service.schedule_animation_locked()?;
        }
        Ok(())
    }
}

fn upgrade<T>(reference: &Weak<T>) -> Result<Arc<T>> {
    reference
        .upgrade()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

#[derive(Default)]
pub(super) struct DimmerState {
    state: Option<DimState>,
}

impl DimmerState {
    pub(super) fn has_surface(&self) -> bool {
        self.state.is_some()
    }

    pub(super) fn reset_dim_states(&mut self) {
        if let Some(state) = &mut self.state {
            state.dimming = false;
        }
    }

    pub(super) fn remove_immediately(
        &mut self,
        service: &Arc<WindowManagerService>,
        transaction: &mut Transaction,
    ) -> Result<()> {
        if let Some(mut state) = self.state.take() {
            let cancel = state.cancel_animation(service, transaction);
            let remove = if state.layer.is_valid() {
                transaction.remove(&state.layer).map(|_| ())
            } else {
                Ok(())
            };
            return cancel.and(remove);
        }
        Ok(())
    }

    fn update(
        &mut self,
        host: &DimHost,
        display: &Arc<DisplayContent>,
        service: &Arc<WindowManagerService>,
        bounds: Rect,
        transaction: &mut Transaction,
    ) -> Result<bool> {
        let Some(state) = self.state.as_mut() else {
            return Ok(false);
        };
        if !state.dimming {
            let mut state = self.state.take().expect("same dim state");
            let result = state.start_animation(host, display, service, transaction, false);
            if result.is_err() && state.layer.is_valid() {
                let _ = transaction.remove(&state.layer);
            }
            result?;
            return Ok(false);
        }

        transaction.set_position(&state.layer, bounds.left as f32, bounds.top as f32)?;
        transaction.set_window_crop(&state.layer, bounds.width(), bounds.height())?;
        if !state.visible {
            transaction.show(&state.layer)?;
            state.start_animation(host, display, service, transaction, true)?;
            state.visible = true;
        }
        Ok(true)
    }
}

struct DimState {
    layer: Arc<SurfaceControl>,
    dimming: bool,
    visible: bool,
    requester: Weak<WindowState>,
    duration: i64,
    animation: Option<Arc<DimAnimation>>,
}

impl DimState {
    fn new(layer: Arc<SurfaceControl>) -> Self {
        Self {
            layer,
            dimming: true,
            visible: false,
            requester: Weak::new(),
            duration: 200,
            animation: None,
        }
    }

    fn cancel_animation(
        &mut self,
        service: &Arc<WindowManagerService>,
        transaction: &mut Transaction,
    ) -> Result<()> {
        let Some(AnimationLeash { leash, parent }) =
            self.animation.take().and_then(|animation| animation.take())
        else {
            return Ok(());
        };
        let cancel = service
            .surface_animation_runner_for_container()
            .and_then(|runner| runner.on_animation_cancelled(Some(&leash)));
        cancel.and(release_leash(
            transaction,
            &self.layer,
            &parent,
            &leash,
            false,
        ))
    }

    fn start_animation(
        &mut self,
        host: &DimHost,
        display: &Arc<DisplayContent>,
        service: &Arc<WindowManagerService>,
        transaction: &mut Transaction,
        entering: bool,
    ) -> Result<()> {
        self.cancel_animation(service, transaction)?;
        let worker = service.surface_animation_runner_for_container()?;
        let parent = host.surface()?;
        let builder = display
            .make_policy_child_surface_builder(service)
            .map_err(SurfaceCreateError::into_callback_failure)?;
        let leash = make_leash(builder, &self.layer, &parent)?;
        let animation = Arc::new(DimAnimation(Mutex::new(Some(AnimationLeash {
            leash: leash.clone(),
            parent: parent.clone(),
        }))));
        let accepted = (|| {
            attach_animation_leash(
                transaction,
                &leash,
                &self.layer,
                [parent.width(), parent.height()],
                false,
            )?;

            let duration = self
                .requester
                .upgrade()
                .map_or(self.duration, |window| window.dim_animation_duration());
            let (from, to) = if entering { (0.0, 1.0) } else { (1.0, 0.0) };
            let finish = {
                let host = host.clone();
                let service = Arc::downgrade(service);
                let animation = animation.clone();
                let layer = self.layer.clone();
                Arc::new(move || {
                    let service = upgrade(&service)?;
                    let global = service.global_lock_for_animator()?;
                    global.with_lock(|| {
                        let Some(AnimationLeash { leash, parent }) = animation.take() else {
                            return Ok(());
                        };
                        let mut lease = PendingTransactionLease::new(host.sync_transaction()?)
                            .map_err(ordering_failure)?;
                        release_leash(lease.transaction(), &layer, &parent, &leash, !entering)?;
                        drop(lease);
                        service.schedule_animation_locked()
                    })
                })
            };
            worker.start_animation(
                AnimationSpec::Alpha { from, to, duration },
                leash.clone(),
                transaction,
                finish,
                RunningAnimationOwner::Dimmer {
                    _host: host.clone(),
                    service: Arc::downgrade(service),
                },
            )
        })();
        if accepted.is_err() {
            drop(animation.take());
            let _ = worker.on_animation_cancelled(Some(&leash));
            let _ = release_leash(transaction, &self.layer, &parent, &leash, !entering);
            return accepted;
        }
        self.animation = Some(animation);
        Ok(())
    }
}

struct DimAnimation(Mutex<Option<AnimationLeash>>);

impl DimAnimation {
    fn take(&self) -> Option<AnimationLeash> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

struct AnimationLeash {
    leash: Arc<SurfaceControl>,
    parent: Arc<SurfaceControl>,
}

fn make_leash(
    mut builder: SurfaceControlBuilder,
    layer: &Arc<SurfaceControl>,
    parent: &Arc<SurfaceControl>,
) -> Result<Arc<SurfaceControl>> {
    let mut name = layer.description_utf16();
    name.extend(" - animation-leash of dimmer".encode_utf16());
    builder
        .set_parent_nullable(Some(parent.clone()))
        .set_name_utf16(&name)
        .set_effect_layer()
        .set_hidden(false)
        .set_callsite("SurfaceAnimator.createAnimationLeash")
        .build()
        .map_err(SurfaceCreateError::into_callback_failure)
}

fn release_leash(
    transaction: &mut Transaction,
    layer: &Arc<SurfaceControl>,
    parent: &Arc<SurfaceControl>,
    leash: &Arc<SurfaceControl>,
    exiting: bool,
) -> Result<()> {
    let surface = if layer.is_valid() && exiting {
        transaction.remove(layer).map(|_| ())
    } else if layer.is_valid() && parent.is_valid() {
        transaction.reparent(layer, parent).map(|_| ())
    } else {
        Ok(())
    };
    surface.and(transaction.remove(leash).map(|_| ()))
}
