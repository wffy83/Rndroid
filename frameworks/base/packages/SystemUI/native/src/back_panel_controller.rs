// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/gestural/BackPanelController.kt
// Copyright (C) 2022 The Android Open Source Project

//! BackPanelController's per-display gesture and animation lifecycle.
use crate::{
    back_panel::{BackPanel, PaintStyle, Property, Spring},
    concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable},
    navigation_handle,
};
use native_context_sdk::{Context, Error, WindowManager};
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk::null_pointer_failure;
use native_velocity_tracker_client::VelocityTracker;
use native_view_configuration_client::ViewConfiguration;
use native_window_layout_params_sdk::{IntField, LayoutParams};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const TYPE_NAVIGATION_BAR_PANEL: i32 = 2024;
const WINDOW_FLAGS: i32 = 0x0000_0100 | 0x0000_0010 | 0x0000_0008;
const PRIVATE_FLAGS: i32 = (1 << 29) | (1 << 21) | (1 << 4);
const GRAVITY_TOP: i32 = 48;
const GRAVITY_LEFT: i32 = 3;
const GRAVITY_RIGHT: i32 = 5;
const MIN_ACTIVE_BEFORE_INACTIVE: i64 = 300;
const MIN_INACTIVE_BEFORE_ACTIVE: f32 = 160.0;
const MIN_ENTRY_BEFORE_INACTIVE_FLING: i64 = 50;
const MAX_ENTRY_TO_ACTIVE_FLING: i64 = 100;
const MAX_INACTIVE_TO_ACTIVE_FLING: i64 = 400;
const COMMIT_AFTER_INACTIVE: i64 = 130;
const FLING_DURATION: i64 = 160;
const FLING_POP_DELAY: i64 = 60;
const COMMIT_AFTER_FLING: i64 = 120;
const COMMIT_DURATION: i64 = 80;
const MIN_CANCEL_DURATION: i64 = 200;
const FAILSAFE_DELAY: i64 = 350;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Gone,
    Entry,
    Active,
    Inactive,
    Flung,
    Committed,
    Cancelled,
}

#[derive(Clone, Copy)]
struct Indicator {
    margin: f32,
    scale: f32,
    length: f32,
    arrow_height: f32,
    width: f32,
    height: f32,
    edge_corner: f32,
    far_corner: f32,
}

#[derive(Clone, Copy)]
struct Parameters {
    entry: Indicator,
    active: Indicator,
    pre_threshold: Indicator,
    stretched: Indicator,
    style: PaintStyle,
    window_width: i32,
    window_height: i32,
    finger_offset: i32,
    min_arrow_y: i32,
    static_threshold: f32,
    reactivation: f32,
    deactivation: f32,
    fully_stretched: f32,
    edge_slop: f32,
    touch_slop: f32,
    min_fling_velocity: f32,
    display_height: i32,
}

impl Parameters {
    fn read(context: &Context, display_size: [i32; 2]) -> Result<Self> {
        let resource = context
            .context_resources()
            .map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let package = context.package_name();
        let dimension_id = |name: &str| -> Result<u32> {
            let name = format!("navigation_edge_{name}");
            resource
                .named_identifier(&name, "dimen", &package)
                .map_err(ResourceReadError::into_callback_failure)
        };
        let dim = |name: &str| {
            resource
                .dimension_float(dimension_id(name)?)
                .map_err(ResourceReadError::into_callback_failure)
        };
        let pixels = |name: &str| {
            resource
                .dimension(dimension_id(name)?)
                .map_err(ResourceReadError::into_callback_failure)
        };
        let indicator = |part: &str, arrow: &str| -> Result<Indicator> {
            let scale_id = dimension_id(&format!("{part}_scale"))?;
            let scale = resource
                .float(scale_id)
                .map_err(ResourceReadError::into_callback_failure)?;
            Ok(Indicator {
                margin: dim(&format!("{part}_margin"))?,
                scale,
                length: dim(&format!("{arrow}_arrow_length"))?,
                arrow_height: dim(&format!("{arrow}_arrow_height"))?,
                width: dim(&format!("{part}_background_width"))?,
                height: dim(&format!("{part}_background_height"))?,
                edge_corner: dim(&format!("{part}_edge_corners"))?,
                far_corner: dim(&format!("{part}_far_corners"))?,
            })
        };
        let configuration = resource.configuration()?;
        let dark = configuration.ui_mode() & 0x30 == 0x20;
        let constructor = context.constructor_context()?;
        let theme = constructor.theme()?.ok_or_else(null_pointer_failure)?;
        let color = |name| {
            let id = resource
                .named_identifier(name, "attr", "android")
                .map_err(ResourceReadError::into_callback_failure)?;
            navigation_handle::color(&theme, id)
        };
        let view_configuration = ViewConfiguration::get(&constructor)?;
        Ok(Self {
            entry: indicator("entry", "entry")?,
            active: indicator("active", "active")?,
            pre_threshold: indicator("pre_threshold", "pre_threshold")?,
            stretched: indicator("stretch", "stretched")?,
            style: PaintStyle {
                arrow: color(if dark {
                    "materialColorOnSecondaryContainer"
                } else {
                    "materialColorOnSecondaryFixed"
                })?,
                background: color(if dark {
                    "materialColorSecondaryContainer"
                } else {
                    "materialColorSecondaryFixedDim"
                })?,
                stroke: dim("arrow_thickness")?,
                rtl: configuration.layout_direction()? == 1,
            },
            window_width: pixels("panel_width")?,
            window_height: pixels("panel_height")?,
            finger_offset: pixels("finger_offset")?,
            min_arrow_y: pixels("arrow_min_y")?,
            static_threshold: dim("action_drag_threshold")?,
            reactivation: dim("action_reactivation_drag_threshold")?,
            deactivation: -dim("action_deactivation_drag_threshold")?,
            fully_stretched: dim("action_progress_threshold")?.min(display_size[0] as f32),
            edge_slop: view_configuration.scaled_edge_slop()? as f32,
            touch_slop: view_configuration.scaled_touch_slop()? as f32,
            min_fling_velocity: view_configuration.scaled_minimum_fling_velocity()? as f32,
            display_height: display_size[1],
        })
    }
}

struct Curves {
    entry_width: Interpolator,
    entry_width_towards_edge: Interpolator,
    active_width: Interpolator,
    horizontal: Interpolator,
    vertical: Interpolator,
    far_corner: Interpolator,
    edge_corner: Interpolator,
    height: Interpolator,
}

impl Curves {
    fn new() -> Result<Self> {
        let cubic =
            |x1, y1, x2, y2| Interpolator::cubic(x1, y1, x2, y2).map_err(CallbackFailure::new);
        Ok(Self {
            entry_width: cubic(0.19, 1.27, 0.71, 0.86)?,
            entry_width_towards_edge: cubic(1.0, -3.0, 1.0, 1.2)?,
            active_width: cubic(0.7, -0.24, 0.48, 1.21)?,
            horizontal: cubic(0.2, 1.0, 1.0, 1.0)?,
            vertical: cubic(0.5, 1.15, 0.41, 0.94)?,
            far_corner: cubic(0.03, 0.19, 0.14, 1.09)?,
            edge_corner: cubic(0.0, 1.11, 0.85, 0.84)?,
            height: cubic(1.0, 0.05, 0.9, -0.29)?,
        })
    }
}

pub(super) struct Gesture {
    tracker: Option<VelocityTracker>,
    origin: [f32; 2],
    left: bool,
    phase: Phase,
    entered: i64,
    inactivated: i64,
    after_inactive: bool,
    past_threshold: Option<(i64, f32)>,
    previous_x: f32,
    active_offset: f32,
    active_delta: f32,
    inactive_delta: f32,
    delta_start: f32,
    arrow_opaque: bool,
    stretch_towards_edge: bool,
}

impl Gesture {
    fn new(event: BorrowedMotionEvent<'_>, origin: [f32; 2], left: bool) -> Result<Self> {
        let tracker = VelocityTracker::obtain()?;
        if let Err(failure) = tracker.add_movement(Some(event)) {
            let _ = tracker.recycle();
            return Err(failure);
        }
        Ok(Self {
            tracker: Some(tracker),
            origin,
            left,
            phase: Phase::Gone,
            entered: 0,
            inactivated: 0,
            after_inactive: false,
            past_threshold: None,
            previous_x: 0.0,
            active_offset: 0.0,
            active_delta: 0.0,
            inactive_delta: 0.0,
            delta_start: origin[0],
            arrow_opaque: false,
            stretch_towards_edge: false,
        })
    }

    fn update_movement(&mut self, x: f32, translation: f32, params: Parameters) {
        let delta = translation - self.previous_x;
        self.previous_x = translation;
        if delta != 0.0 {
            let same_direction = delta.signum() == self.active_delta.signum();
            let still_in_range =
                (params.reactivation..=params.deactivation).contains(&self.active_delta);
            if same_direction || still_in_range {
                self.active_delta += delta;
            } else {
                self.active_delta = delta;
                self.delta_start = x;
            }
            self.inactive_delta = (self.inactive_delta + delta).max(-params.touch_slop);
        }
    }

    fn threshold_passed(
        &mut self,
        now: i64,
        passed: bool,
        delay: impl FnOnce() -> Result<f32>,
    ) -> Result<bool> {
        if !passed {
            self.past_threshold = None;
            return Ok(false);
        }
        let (started, delay) = match self.past_threshold {
            Some(threshold) => threshold,
            None => {
                let threshold = (now, delay()?);
                self.past_threshold = Some(threshold);
                threshold
            }
        };
        Ok(now.saturating_sub(started) as f32 > delay)
    }

    pub(super) fn add(&self, event: BorrowedMotionEvent<'_>) -> Result {
        let tracker = self
            .tracker
            .as_ref()
            .expect("this active gesture owns its tracker");
        tracker.add_movement(Some(event))
    }

    fn x_velocity(&self, units: i32) -> Result<f32> {
        let tracker = self
            .tracker
            .as_ref()
            .expect("this active gesture owns its tracker");
        tracker.compute_current_velocity(units, f32::MAX)?;
        tracker.x_velocity(-1)
    }

    fn fling(&self, end_x: f32, params: Parameters) -> Result<bool> {
        let direction = if self.left { 1.0 } else { -1.0 };
        let distance = (end_x - self.delta_start) * direction;
        Ok(distance > params.touch_slop * 3.0
            && self.x_velocity(1000)? * direction > params.min_fling_velocity)
    }

    fn recycle(&mut self) -> Result {
        self.tracker.take().map_or(Ok(()), VelocityTracker::recycle)
    }
}

impl Drop for Gesture {
    fn drop(&mut self) {
        if let Err(failure) = self.recycle() {
            native_log_output::warning_record(
                native_log_output::MAIN,
                "BackPanelController",
                &format!("Could not retire the gesture velocity tracker: {failure}"),
            );
        }
    }
}

struct Delayed {
    transition: Option<Weak<ExecutionToken>>,
    pop: Option<Weak<ExecutionToken>>,
    exit: Option<Weak<ExecutionToken>>,
}
impl Delayed {
    fn new() -> Self {
        Self {
            transition: None,
            pop: None,
            exit: None,
        }
    }
}

pub(super) struct BackPanelController {
    panel: BackPanel,
    params: LayoutParams,
    parameters: Mutex<Parameters>,
    curves: Curves,
    main: Arc<ExecutorImpl>,
    delayed: Mutex<Delayed>,
    phase: Mutex<Phase>,
    same: Weak<Self>,
}

impl BackPanelController {
    pub(super) unsafe fn attach(
        context: &Context,
        display: i32,
        size: [i32; 2],
        main: Arc<ExecutorImpl>,
    ) -> Result<Arc<Self>> {
        let parameters = Parameters::read(context, size)?;
        let params = LayoutParams::new(
            parameters.window_width,
            parameters.window_height,
            TYPE_NAVIGATION_BAR_PANEL,
            WINDOW_FLAGS,
            -3,
        )?;
        params.set_integer(IntField::Gravity, GRAVITY_TOP | GRAVITY_LEFT)?;
        params.set_integer(IntField::FitInsetsTypes, 0)?;
        params.set_integer(IntField::PrivateFlags, PRIVATE_FLAGS)?;
        params.set_integer(IntField::WindowAnimations, 0)?;
        let title: Vec<u16> = format!("EdgeBackGestureHandler{display}")
            .encode_utf16()
            .collect();
        params.set_title(Some(&title))?;
        params.set_accessibility_title(Some(&Self::window_accessibility_title(context)?))?;
        let panel = unsafe { BackPanel::new(&context.constructor_context()?, parameters.style) }?;
        let curves = Curves::new()?;
        let owner = Arc::new_cyclic(|same| Self {
            panel,
            params,
            parameters: Mutex::new(parameters),
            curves,
            main,
            delayed: Mutex::new(Delayed::new()),
            phase: Mutex::new(Phase::Gone),
            same: same.clone(),
        });
        owner.apply_resting(Phase::Gone, parameters)?;
        let manager = context
            .window_manager()
            .map_err(Error::into_callback_failure)?;
        let view = owner.panel.view.acquire_on_owner()?;
        manager.add_view(Some(view.view()), &owner.params)?;
        Ok(owner)
    }

    fn window_accessibility_title(context: &Context) -> Result<Vec<u16>> {
        let resource = context
            .context_resources()
            .map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let id = resource
            .named_identifier("nav_bar_edge_panel", "string", &context.package_name())
            .map_err(ResourceReadError::into_callback_failure)?;
        let title = resource
            .string(id)
            .map_err(ResourceReadError::into_callback_failure)?;
        Ok(title.encode_utf16().collect())
    }

    pub(super) fn refresh(&self, context: &Context, size: [i32; 2]) -> Result {
        let parameters = Parameters::read(context, size)?;
        let previous = std::mem::replace(&mut *lock(&self.parameters), parameters);
        self.panel.set_style(parameters.style)?;
        if previous.window_width != parameters.window_width
            || previous.window_height != parameters.window_height
        {
            self.params
                .set_integer(IntField::Width, parameters.window_width)?;
            self.params
                .set_integer(IntField::Height, parameters.window_height)?;
            self.update_layout(context)?;
        }
        let phase = *lock(&self.phase);
        if phase == Phase::Gone {
            self.apply_resting(phase, parameters)?;
        }
        Ok(())
    }

    fn update_layout(&self, context: &Context) -> Result {
        let manager = context
            .window_manager()
            .map_err(Error::into_callback_failure)?;
        let view = self.panel.view.acquire_on_owner()?;
        manager.update_view_layout(view.view(), &self.params)
    }

    pub(super) fn detach(&self, manager: Result<WindowManager>) -> Result {
        let cancel = self.cancel();
        let remove = manager.and_then(|manager| {
            let view = self.panel.view.acquire_on_owner()?;
            manager.remove_view_immediate(view.view())
        });
        cancel.and(remove)
    }

    pub(super) fn begin(
        &self,
        event: BorrowedMotionEvent<'_>,
        origin: [f32; 2],
        left: bool,
    ) -> Result<Gesture> {
        self.cancel()?;
        let params = *lock(&self.parameters);
        self.panel.set_left(left)?;
        self.params.set_integer(
            IntField::Gravity,
            GRAVITY_TOP | if left { GRAVITY_LEFT } else { GRAVITY_RIGHT },
        )?;
        let center = (origin[1] - params.finger_offset as f32).max(params.min_arrow_y as f32);
        let y = (center - params.window_height as f32 * 0.5) as i32;
        self.params
            .set_integer(IntField::Y, y.clamp(0, params.display_height))?;
        Gesture::new(event, origin, left)
    }

    pub(super) fn move_gesture(
        &self,
        gesture: &mut Gesture,
        event: BorrowedMotionEvent<'_>,
        relayout: impl FnOnce() -> Result,
    ) -> Result {
        gesture.add(event)?;
        let params = *lock(&self.parameters);
        let now = event.event_time()?;
        let x = event.x(0)?;
        let dx = x - gesture.origin[0];
        if gesture.phase == Phase::Gone {
            if dx.abs() <= params.edge_slop {
                return Ok(());
            }
            gesture.phase = Phase::Entry;
            gesture.entered = now;
            self.transition_to(Phase::Entry, params)?;
            relayout()?;
        }
        let dy = event.y(0)? - gesture.origin[1];
        let inward = (if gesture.left { dx } else { -dx }).max(0.0);
        gesture.update_movement(x, inward, params);
        let beyond_threshold = inward > params.static_threshold;
        let within_y = inward * 2.0 >= dy.abs();
        let phase = match gesture.phase {
            Phase::Entry => {
                let delay = if beyond_threshold {
                    let velocity = gesture.x_velocity(1)?.abs();
                    let progress = ((velocity - 0.5) / 0.5).clamp(0.0, 1.0);
                    let smooth = progress * progress * (3.0 - 2.0 * progress);
                    100.0 - 90.0 * smooth
                } else {
                    100.0
                };
                if gesture.threshold_passed(now, beyond_threshold, || Ok(delay))? {
                    Phase::Active
                } else {
                    Phase::Entry
                }
            }
            Phase::Inactive => {
                let passed =
                    beyond_threshold && within_y && gesture.inactive_delta >= params.reactivation;
                if gesture.threshold_passed(now, passed, || Ok(MIN_INACTIVE_BEFORE_ACTIVE))? {
                    Phase::Active
                } else {
                    Phase::Inactive
                }
            }
            Phase::Active => {
                if now.saturating_sub(gesture.entered) > MIN_ACTIVE_BEFORE_INACTIVE
                    && (!within_y || gesture.active_delta <= params.deactivation)
                {
                    Phase::Inactive
                } else {
                    Phase::Active
                }
            }
            other => other,
        };
        if phase != gesture.phase {
            gesture.past_threshold = None;
            if phase == Phase::Inactive {
                gesture.inactivated = now;
                gesture.inactive_delta = params.deactivation;
                self.transition_to(phase, params)?;
                self.panel.pop(Property::Horizontal, -1.5)?;
            } else if phase == Phase::Active {
                gesture.after_inactive = gesture.phase == Phase::Inactive;
                gesture.active_offset = inward;
                self.transition_to(phase, params)?;
                self.panel.pop(
                    Property::Horizontal,
                    if gesture.after_inactive { 4.7 } else { 4.5 },
                )?;
            }
            gesture.phase = phase;
        }
        self.stretch(gesture, params, inward, dy)
    }

    pub(super) fn relayout_for_gesture(&self, context: &Context) -> Result {
        self.update_layout(context)
    }

    pub(super) unsafe fn finish(
        &self,
        mut gesture: Gesture,
        event: BorrowedMotionEvent<'_>,
    ) -> Result<bool> {
        gesture.add(event)?;
        let params = *lock(&self.parameters);
        let now = event.event_time()?;
        let since_entry = now.saturating_sub(gesture.entered);
        let since_inactive = now.saturating_sub(gesture.inactivated);
        let end_x = event.x(0)?;
        let (phase, delay) = match gesture.phase {
            Phase::Entry
                if gesture.fling(end_x, params)?
                    || gesture.previous_x > params.static_threshold =>
            {
                (Phase::Flung, 0)
            }
            Phase::Inactive if gesture.fling(end_x, params)? => {
                (Phase::Flung, MIN_ENTRY_BEFORE_INACTIVE_FLING)
            }
            Phase::Active if !gesture.after_inactive && since_entry < MAX_ENTRY_TO_ACTIVE_FLING => {
                (Phase::Flung, 0)
            }
            Phase::Active
                if gesture.after_inactive && since_inactive < MAX_INACTIVE_TO_ACTIVE_FLING =>
            {
                (Phase::Committed, COMMIT_AFTER_INACTIVE)
            }
            Phase::Active => (Phase::Committed, 0),
            Phase::Gone => (Phase::Gone, 0),
            _ => (
                Phase::Cancelled,
                MIN_CANCEL_DURATION.saturating_sub(since_entry).max(0),
            ),
        };
        gesture.recycle()?;
        if delay == 0 {
            unsafe { self.finish_phase(phase) }?;
        } else {
            let transition = self.post(delay, move |owner| unsafe { owner.finish_phase(phase) })?;
            lock(&self.delayed).transition = Some(transition);
        }
        Ok(matches!(phase, Phase::Flung | Phase::Committed))
    }

    /// InputDispatcher CANCEL, mode switches and new gestures retire the prior visual.
    pub(super) fn cancel(&self) -> Result {
        let pending = std::mem::replace(&mut *lock(&self.delayed), Delayed::new());
        let mut result = Ok(());
        for token in [pending.transition, pending.pop, pending.exit]
            .into_iter()
            .flatten()
        {
            if let Some(token) = token.upgrade() {
                result = result.and(token.run());
            }
        }
        let animations = self.panel.cancel_animations();
        let parameters = *lock(&self.parameters);
        let hidden = self.transition_to(Phase::Gone, parameters);
        result.and(animations).and(hidden)
    }

    fn transition_to(&self, phase: Phase, params: Parameters) -> Result {
        *lock(&self.phase) = phase;
        if phase == Phase::Gone {
            self.panel.set_visible(false)?;
        }
        self.apply_resting(phase, params)?;
        if phase == Phase::Entry {
            self.panel.set_visible(true)?;
        }
        Ok(())
    }

    unsafe fn finish_phase(&self, phase: Phase) -> Result {
        let params = *lock(&self.parameters);
        let from_fling = *lock(&self.phase) == Phase::Flung;
        match phase {
            Phase::Flung => {
                self.transition_to(Phase::Flung, params)?;
                let pop = self.post(FLING_POP_DELAY, |owner| {
                    owner.panel.pop(Property::Scale, 2.0)
                })?;
                let finish = self.post(FLING_DURATION, |owner| unsafe {
                    owner.finish_phase(Phase::Committed)
                })?;
                let mut delayed = lock(&self.delayed);
                delayed.pop = Some(pop);
                delayed.transition = Some(finish);
            }
            Phase::Committed if !from_fling => {
                self.panel.force(Property::Scale, Spring(5700.0, 1.0));
                self.panel.pop(Property::Scale, 3.0)?;
                let finish = self.post(COMMIT_DURATION, |owner| {
                    let params = *lock(&owner.parameters);
                    owner.transition_to(Phase::Committed, params)?;
                    owner.hide_after(Property::BackgroundAlpha)
                })?;
                lock(&self.delayed).transition = Some(finish);
            }
            Phase::Committed => {
                self.transition_to(Phase::Committed, params)?;
                let exit = self.post(COMMIT_AFTER_FLING, |owner| owner.cancel())?;
                lock(&self.delayed).exit = Some(exit);
            }
            Phase::Cancelled => {
                self.transition_to(Phase::Cancelled, params)?;
                self.hide_after(Property::Width)?;
            }
            _ => self.transition_to(phase, params)?,
        }
        Ok(())
    }

    fn hide_after(&self, property: Property) -> Result {
        let owner = self.same.clone();
        self.panel.on_end(
            property,
            Runnable::new(move || {
                if let Some(owner) = owner.upgrade() {
                    let task = owner.post(0, |owner| owner.cancel())?;
                    let previous = lock(&owner.delayed).exit.replace(task);
                    if let Some(token) = previous.and_then(|token| token.upgrade()) {
                        token.run()?;
                    }
                }
                Ok(())
            }),
        );
        let exit = self.post(FAILSAFE_DELAY, |owner| owner.cancel())?;
        lock(&self.delayed).exit = Some(exit);
        Ok(())
    }

    fn post(
        &self,
        delay: i64,
        operation: impl Fn(&Self) -> Result + Send + Sync + 'static,
    ) -> Result<Weak<ExecutionToken>> {
        let owner = self.same.clone();
        let runnable = Runnable::new(move || match owner.upgrade() {
            Some(owner) => operation(&owner),
            None => Ok(()),
        });
        Ok(Arc::downgrade(&self.main.execute_delayed(runnable, delay)?))
    }

    fn apply_resting(&self, phase: Phase, params: Parameters) -> Result {
        use Property::*;
        let entry_forces = [
            (ArrowLength, Spring(600.0, 0.4)),
            (ArrowHeight, Spring(600.0, 0.4)),
            (Scale, Spring(120.0, 0.8)),
            (Horizontal, Spring(800.0, 0.76)),
            (Vertical, Spring(30000.0, 1.0)),
            (Width, Spring(450.0, 0.65)),
            (Height, Spring(1500.0, 0.45)),
            (EdgeCorner, Spring(150.0, 0.5)),
            (FarCorner, Spring(300.0, 0.5)),
        ];
        let active_forces = [
            (ArrowLength, Spring(1500.0, 0.29)),
            (ArrowHeight, Spring(1500.0, 0.29)),
            (Scale, Spring(325.0, 0.55)),
            (Horizontal, Spring(1000.0, 0.8)),
            (Width, Spring(850.0, 0.75)),
            (Height, Spring(10000.0, 1.0)),
            (EdgeCorner, Spring(2600.0, 0.855)),
            (FarCorner, Spring(1200.0, 0.30)),
        ];
        let inactive_forces = [
            (ArrowLength, Spring(100.0, 0.6)),
            (ArrowHeight, Spring(100.0, 0.6)),
            (Scale, Spring(120.0, 0.8)),
            (Horizontal, Spring(6000.0, 1.0)),
            (Width, Spring(650.0, 1.0)),
            (Height, Spring(1500.0, 0.45)),
            (EdgeCorner, Spring(250.0, 0.5)),
            (FarCorner, Spring(300.0, 1.0)),
        ];
        let committed_forces = [
            (Width, Spring(10000.0, 1.0)),
            (Height, Spring(10000.0, 1.0)),
            (EdgeCorner, Spring(10000.0, 1.0)),
            (FarCorner, Spring(10000.0, 1.0)),
            (Scale, Spring(5700.0, 1.0)),
            (BackgroundAlpha, Spring(1400.0, 1.0)),
        ];
        let flung_forces = [
            (Width, Spring(10000.0, 1.0)),
            (Height, Spring(10000.0, 1.0)),
            (EdgeCorner, Spring(10000.0, 1.0)),
            (FarCorner, Spring(10000.0, 1.0)),
            (ArrowLength, Spring(850.0, 0.46)),
            (ArrowHeight, Spring(850.0, 0.46)),
        ];
        let forces: &[(Property, Spring)] = match phase {
            Phase::Gone | Phase::Entry => &entry_forces,
            Phase::Active => &active_forces,
            Phase::Inactive => &inactive_forces,
            Phase::Flung => &flung_forces,
            Phase::Committed => &committed_forces,
            Phase::Cancelled => &[(BackgroundAlpha, Spring(450.0, 1.0))],
        };
        for &(property, force) in forces {
            self.panel.force(property, force);
        }
        let entry = params.entry;
        let active = params.active;
        let (indicator, scale, horizontal, width, alpha) = match phase {
            Phase::Gone => (
                entry,
                entry.scale,
                Some(-active.width),
                Some(entry.width),
                0.0,
            ),
            Phase::Entry | Phase::Inactive => (
                entry,
                entry.scale,
                Some(entry.margin),
                Some(entry.width),
                1.0,
            ),
            Phase::Active | Phase::Flung => (
                active,
                active.scale,
                Some(active.margin),
                Some(active.width),
                1.0,
            ),
            Phase::Committed => (active, 0.86, None, None, 0.0),
            Phase::Cancelled => (entry, entry.scale, Some(entry.margin), Some(0.0), 0.0),
        };
        let animated = !matches!(phase, Phase::Gone | Phase::Flung);
        self.panel.rest(Scale, scale, animated)?;
        if let Some(horizontal) = horizontal {
            self.panel.rest(Horizontal, horizontal, animated)?;
        }
        if let Some(width) = width {
            self.panel.rest(Width, width, animated)?;
        }
        if phase != Phase::Committed {
            self.panel.rest(ArrowLength, indicator.length, animated)?;
            self.panel
                .rest(ArrowHeight, indicator.arrow_height, animated)?;
        }
        if !matches!(phase, Phase::Committed | Phase::Flung) {
            let pivot = if phase == Phase::Active {
                active.width
            } else {
                params.pre_threshold.width
            };
            self.panel.rest(ScalePivot, pivot, animated)?;
        }
        self.panel.rest(Height, indicator.height, animated)?;
        self.panel
            .rest(EdgeCorner, indicator.edge_corner, animated)?;
        self.panel.rest(FarCorner, indicator.far_corner, animated)?;
        self.panel.rest(BackgroundAlpha, alpha, animated)?;
        if phase == Phase::Gone {
            self.panel.rest(Vertical, 0.0, false)?;
            self.panel.rest(ArrowAlpha, 0.0, false)?;
        } else if phase == Phase::Cancelled {
            self.panel.force(ArrowAlpha, Spring(2000.0, 0.6));
            self.panel.rest(ArrowAlpha, 0.0, true)?;
        }
        Ok(())
    }

    fn stretch(&self, gesture: &mut Gesture, params: Parameters, x: f32, y: f32) -> Result {
        use Property::*;
        let curves = &self.curves;
        let (target, progress) = match gesture.phase {
            Phase::Entry => (params.pre_threshold, fraction(x, params.static_threshold)),
            Phase::Inactive => (
                params.pre_threshold,
                fraction(gesture.inactive_delta, params.reactivation),
            ),
            Phase::Active => (
                params.stretched,
                fraction(x - gesture.active_offset, params.fully_stretched),
            ),
            _ => return Ok(()),
        };
        let active = gesture.phase == Phase::Active;
        let interpolation = |curve: &Interpolator| curve.get_interpolation(progress);
        let width = if active {
            &curves.active_width
        } else if gesture.phase == Phase::Inactive {
            if gesture.inactive_delta.abs() > params.touch_slop {
                gesture.stretch_towards_edge = gesture.inactive_delta < 0.0;
            }
            if gesture.stretch_towards_edge {
                &curves.entry_width_towards_edge
            } else {
                &curves.entry_width
            }
        } else {
            &curves.entry_width
        };
        let width_fraction = interpolation(width);
        let angle = interpolation(&curves.entry_width);
        self.panel.stretch(
            Width,
            target.width,
            if gesture.phase == Phase::Inactive {
                width_fraction.max(0.0)
            } else {
                width_fraction
            },
        )?;
        self.panel.stretch(
            Height,
            target.height,
            if active {
                1.0
            } else {
                interpolation(&curves.height)
            },
        )?;
        self.panel.stretch(ArrowLength, target.length, angle)?;
        self.panel
            .stretch(ArrowHeight, target.arrow_height, angle)?;
        self.panel.stretch(
            EdgeCorner,
            target.edge_corner,
            if active {
                1.0
            } else {
                interpolation(&curves.edge_corner)
            },
        )?;
        self.panel.stretch(
            FarCorner,
            target.far_corner,
            if active {
                1.0
            } else {
                interpolation(&curves.far_corner)
            },
        )?;
        if active {
            self.panel
                .stretch(Horizontal, target.margin, interpolation(&curves.horizontal))?;
        }
        let opaque = active
            || if gesture.arrow_opaque {
                progress >= 0.165 / 1.05
            } else {
                progress > 0.165 * 1.05
            };
        if opaque != gesture.arrow_opaque {
            gesture.arrow_opaque = opaque;
            self.panel.force(
                ArrowAlpha,
                if opaque {
                    Spring(180.0, 0.9)
                } else {
                    Spring(2000.0, 0.6)
                },
            );
            self.panel
                .rest(ArrowAlpha, if opaque { 1.0 } else { 0.0 }, true)?;
        }
        let max_y = ((params.window_height as f32 - params.entry.height) * 0.5).max(0.0);
        let vertical = curves
            .vertical
            .get_interpolation(fraction(y.abs(), max_y * 15.0))
            * max_y
            * y.signum();
        self.panel.rest(Vertical, vertical, true)
    }
}

fn fraction(value: f32, limit: f32) -> f32 {
    if limit > 0.0 {
        (value / limit).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
