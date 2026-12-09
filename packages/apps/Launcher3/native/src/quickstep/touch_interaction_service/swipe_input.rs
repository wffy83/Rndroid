// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The TouchInteractionService gesture monitor and the single display swipe-up sequence.
use super::{Attached, EndTarget, TouchInteractionService};
use super::swipe_animation::SwipeAnimation;
use crate::util::looper_executor::Runnable;
use native_application_abi::SharedReference;
use native_choreographer_client::Choreographer;
use native_handler_runtime::CallbackFailure;
use native_input_event_receiver_sdk::{Event, InputEventHandler, InputEventReceiver};
use native_input_manager_global_client::InputManagerGlobal;
use native_input_monitor_sdk::InputMonitor;
use native_motion_event_client::BorrowedMotionEvent;
use native_velocity_tracker_client::VelocityTracker;
use native_view_configuration_client::ViewConfiguration;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct Binding(Weak<TouchInteractionService>);

pub(super) struct GestureMonitor {
    receiver: InputEventReceiver,
    monitor: InputMonitor,
    thresholds: Mutex<Thresholds>,
    swipe: Mutex<Option<Swipe>>,
}

#[derive(Clone, Copy)]
struct Thresholds {
    slop: f32,
    squared_pilfer_slop: f32,
    maximum_fling: f32,
    fling: f32,
    pause_distance: f32,
    very_slow: f32,
    somewhat_fast: f32,
    fast: f32,
    pause_timeout: i64,
}

#[derive(Clone, Copy)]
pub(super) struct Release {
    pub(super) target: EndTarget,
    pub(super) fling_speed: Option<f32>,
}

impl Release {
    const CANCEL: Self = Self { target: EndTarget::LastTask, fling_speed: None };
}

#[derive(Default)]
struct Pause {
    previous_velocity: Option<f32>,
    paused: bool,
    ever_paused: bool,
    disallowed: bool,
}

struct Swipe {
    down_time: i64,
    device_id: i32,
    pointer: i32,
    origin: [f32; 2],
    horizontal: bool,
    direction: f32,
    limits: Thresholds,
    window_move_start: Option<f32>,
    pilfered: bool,
    tracker: VelocityTracker,
    pause: Arc<Mutex<Pause>>,
    timeout: Runnable,
    animation: Option<Arc<SwipeAnimation>>,
}

impl GestureMonitor {
    pub(super) fn new(service: &TouchInteractionService, attached: &Attached) -> Result<Arc<Self>> {
        let display = attached.device.display_id()?;
        let thresholds = Thresholds::load(attached)?;
        let choreographer = Choreographer::get_instance()?;
        let manager = InputManagerGlobal::get_instance_original()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name: Vec<u16> = "swipe-up".encode_utf16().collect();
        let monitor = manager.monitor_gesture_input(Some(&name), display)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let constructed = monitor.input_channel().and_then(|channel| {
            let queue = attached.main.queue();
            InputEventReceiver::new_batched(&channel, &queue, &choreographer,
                Binding(service.same.clone()), attached.context.source_binding())
        });
        match constructed {
            Ok(receiver) => Ok(Arc::new(Self { receiver, monitor, thresholds: Mutex::new(thresholds),
                swipe: Mutex::new(None) })),
            Err(error) => {
                let _ = monitor.dispose();
                Err(error)
            }
        }
    }

    pub(super) fn dispose(&self, attached: &Attached) -> Result<()> {
        let canceled = self.cancel_current(attached);
        let receiver = self.receiver.dispose();
        canceled.and(receiver).and(self.monitor.dispose())
    }

    pub(super) fn cancel_current(&self, attached: &Attached) -> Result<()> {
        let swipe = lock(&self.swipe).take();
        if let Some(swipe) = swipe {
            return self.finish_swipe(attached, swipe, Release::CANCEL);
        }
        attached.device.end_swipe()
    }

    pub(super) fn cancel_animation(&self, attached: &Attached, animation: &SwipeAnimation) -> Result<()> {
        let swipe = {
            let mut active = lock(&self.swipe);
            let matches = active.as_ref().and_then(|swipe| swipe.animation.as_deref())
                .is_some_and(|current| std::ptr::eq(current, animation));
            if matches { active.take() } else { None }
        };
        swipe.map_or(Ok(()), |swipe| self.finish_swipe(attached, swipe, Release::CANCEL))
    }

    fn finish_swipe(&self, attached: &Attached, swipe: Swipe, release: Release) -> Result<()> {
        let batching = self.receiver.set_batching_enabled(true);
        swipe.retire(attached, release).and(batching)
    }

    pub(super) fn update_configuration(&self, attached: &Attached) -> Result<()> {
        let thresholds = Thresholds::load(attached)?;
        *lock(&self.thresholds) = thresholds;
        attached.device.update_gesture_touch_regions()
    }

    fn dispatch(&self, service: &TouchInteractionService, event: &Event<'_>) -> Result<bool> {
        let Some(motion) = event.original_motion() else { return Ok(false); };
        const SOURCE_TOUCHSCREEN: i32 = 0x1002;
        if motion.source()? & SOURCE_TOUCHSCREEN != SOURCE_TOUCHSCREEN { return Ok(false); }
        let attached = service.attached()?;
        let action = motion.action_masked()?;
        let down_time = motion.down_time()?;
        let device_id = motion.device_id()?;
        const DOWN: i32 = 0;
        if action == DOWN {
            self.cancel_current(attached)?;
            return self.start_tracking(service, attached, event, motion, down_time, device_id);
        }
        let pending = {
            let mut active = lock(&self.swipe);
            if active.as_ref().is_some_and(|swipe| swipe.down_time == down_time && swipe.device_id == device_id) {
                active.take()
            } else {
                None
            }
        };
        let Some(mut swipe) = pending else { return Ok(false); };
        let update = self.update_swipe(service, attached, &mut swipe, event, motion, action);
        let handled = swipe.pilfered;
        match update {
            Ok(None) => { *lock(&self.swipe) = Some(swipe); Ok(handled) }
            Ok(Some(end)) => self.finish_swipe(attached, swipe, end).map(|()| handled),
            Err(error) => {
                let _ = self.finish_swipe(attached, swipe, Release::CANCEL);
                Err(error)
            }
        }
    }

    fn start_tracking(&self, service: &TouchInteractionService, attached: &Attached,
        event: &Event<'_>, motion: BorrowedMotionEvent<'_>, down_time: i64, device_id: i32)
        -> Result<bool> {
        let selection = (|| {
            let Some(nav_bar) = attached.device.begin_swipe(motion)? else { return Ok(None); };
            let point = position(motion, 0)?;
            let limits = *lock(&self.thresholds);
            let swipe = Swipe::new(nav_bar.inward_axis(), down_time, device_id,
                motion.pointer_id(0)?, point, limits)?;
            Ok(Some(swipe))
        })();
        let mut swipe = match selection {
            Ok(Some(swipe)) => swipe,
            Ok(None) => return Ok(false),
            Err(failure) => {
                let _ = attached.device.end_swipe();
                return Err(failure);
            }
        };
        let prepared = (|| {
            event.add_movement(&swipe.tracker)?;
            self.receiver.set_batching_enabled(false)?;
            // The foreground-App consumer can start the real window animation on
            // DOWN, while a deferred target waits for the user's swipe intent.
            if !attached.device.defer_swipe_window_start(swipe.origin[0], swipe.origin[1])? {
                swipe.animation = service.start_swipe_animation(swipe.inward_axis())?;
            }
            Ok(())
        })();
        if let Err(failure) = prepared {
            let _ = self.finish_swipe(attached, swipe, Release::CANCEL);
            return Err(failure);
        }
        *lock(&self.swipe) = Some(swipe);
        Ok(false)
    }

    #[allow(clippy::too_many_arguments)]
    fn update_swipe(
        &self, service: &TouchInteractionService, attached: &Attached, swipe: &mut Swipe,
        event: &Event<'_>, motion: BorrowedMotionEvent<'_>, action: i32,
    ) -> Result<Option<Release>> {
        const UP: i32 = 1;
        const MOVE: i32 = 2;
        const CANCEL: i32 = 3;
        const POINTER_DOWN: i32 = 5;
        const POINTER_UP: i32 = 6;
        let limits = swipe.limits;
        if action == CANCEL { return Ok(Some(Release::CANCEL)); }
        // Adjust the same event before adding any historical samples to the
        // velocity tracker or using current coordinates for displacement.
        attached.device.transform_swipe(motion)?;
        event.add_movement(&swipe.tracker)?;
        if action == POINTER_DOWN && !swipe.pilfered {
            let [x, y] = position(motion, motion.action_index()?)?;
            if !attached.device.active_swipe_contains(x, y)? {
                return Ok(Some(Release::CANCEL));
            }
        }
        let count = motion.pointer_count()?;
        let index = motion.find_pointer_index(swipe.pointer)?;
        if index < 0 { return Ok(Some(Release::CANCEL)); }
        let point = position(motion, index)?;
        if action == POINTER_UP && motion.action_index()? == index {
            let replacement = i32::from(index == 0);
            if replacement < count {
                swipe.reassign_pointer(motion, replacement, point)?;
                return Ok(None);
            }
            return Ok(Some(Release::CANCEL));
        }

        let displacement = swipe.primary(point) - swipe.primary(swipe.origin);
        let orthogonal = swipe.secondary(point) - swipe.secondary(swipe.origin);
        if action == MOVE {
            if swipe.animation.is_some() && swipe.window_move_start.is_none() && displacement.abs() > limits.slop {
                swipe.window_move_start = Some(displacement.max(limits.slop));
            }
            if !swipe.pilfered {
                if displacement * displacement + orthogonal * orthogonal < limits.squared_pilfer_slop {
                    return Ok(None);
                }
                if displacement <= limits.slop || displacement <= orthogonal.abs() {
                    return Ok(Some(Release::CANCEL));
                }
                if swipe.animation.is_none() {
                    swipe.animation = service.start_swipe_animation(swipe.inward_axis())?;
                    if swipe.animation.is_none() { return Ok(Some(Release::CANCEL)); }
                }
                swipe.window_move_start.get_or_insert(displacement);
                self.monitor.pilfer_pointers()?;
                swipe.pilfered = true;
                self.receiver.set_batching_enabled(true)?;
                attached.device.on_swipe_started()?;
            }
            swipe.tracker.compute_current_velocity(1, limits.maximum_fling)?;
            let velocity = swipe.velocity()?;
            if attached.device.is_fully_gestural() {
                self.update_pause(attached, swipe, displacement, velocity, limits)?;
            }
            if let (Some(animation), Some(start)) = (&swipe.animation, swipe.window_move_start) {
                animation.update_displacement(displacement - start)?;
            }
            return Ok(None);
        }

        if action != UP { return Ok(None); }
        if !swipe.pilfered { return Ok(Some(Release::CANCEL)); }
        let Some(animation) = swipe.animation.as_ref() else { return Ok(Some(Release::CANCEL)); };
        // The UP sample includes the final window displacement even when no
        // MOVE was delivered at that position by the batched receiver.
        if let Some(start) = swipe.window_move_start {
            animation.update_displacement(displacement - start)?;
        }
        swipe.tracker.compute_current_velocity(1, limits.maximum_fling)?;
        let velocity = swipe.velocity()?;
        let paused = lock(&swipe.pause).paused && displacement >= limits.pause_distance;
        let fling = !paused && velocity.abs() > limits.fling;
        let mut target = if fling {
            if velocity > 0.0 { EndTarget::Home } else { EndTarget::LastTask }
        } else if paused {
            EndTarget::Recents
        } else if velocity > 0.0 && displacement >= limits.pause_distance {
            EndTarget::Home
        } else {
            EndTarget::LastTask
        };
        if matches!(target, EndTarget::Home) && attached.device.is_home_disabled()
            || matches!(target, EndTarget::Recents) && attached.device.overview_disabled() {
            target = EndTarget::LastTask;
        }
        let fling_speed = (fling && (velocity < 0.0 || matches!(target, EndTarget::Home))).then_some(velocity);
        Ok(Some(Release { target, fling_speed }))
    }

    fn update_pause(&self, attached: &Attached, swipe: &Swipe, displacement: f32, velocity: f32,
        limits: Thresholds)
        -> Result<()> {
        let mut pause = lock(&swipe.pause);
        pause.disallowed = displacement < limits.pause_distance;
        pause.update(velocity, limits);
        drop(pause);
        let handler = attached.main.handler();
        swipe.timeout.remove_from(handler);
        let source = attached.context.rooted()?.shared_application_reference();
        swipe.timeout.post_delayed_to(handler, &source, limits.pause_timeout)
    }
}

fn position(event: BorrowedMotionEvent<'_>, index: i32)
    -> Result<[f32; 2]> {
    Ok([event.x(index)?, event.y(index)?])
}

impl Swipe {
    fn new((horizontal, direction): (bool, f32), down_time: i64, device_id: i32,
        pointer: i32, position: [f32; 2], limits: Thresholds) -> Result<Self> {
        let tracker = VelocityTracker::obtain()?;
        let pause = Arc::new(Mutex::new(Pause { disallowed: true, ..Pause::default() }));
        let weak = Arc::downgrade(&pause);
        let timeout = Runnable::new(move || {
            if let Some(pause) = weak.upgrade() {
                let mut pause = lock(&pause);
                if !pause.disallowed { pause.paused = true; pause.ever_paused = true; }
            }
            Ok(())
        });
        Ok(Self { down_time, device_id, pointer, origin: position, horizontal, direction, limits,
            window_move_start: None, pilfered: false,
            tracker, pause, timeout, animation: None })
    }

    fn primary(&self, point: [f32; 2]) -> f32 {
        point[usize::from(!self.horizontal)] * self.direction
    }

    fn secondary(&self, point: [f32; 2]) -> f32 { point[usize::from(self.horizontal)] }
    fn inward_axis(&self) -> (bool, f32) { (self.horizontal, self.direction) }

    fn velocity(&self) -> Result<f32> {
        let axis = i32::from(!self.horizontal);
        Ok(self.tracker.axis_velocity(axis, self.pointer)? * self.direction)
    }

    fn reassign_pointer(&mut self,
        motion: BorrowedMotionEvent<'_>,
        replacement: i32, previous: [f32; 2]) -> Result<()> {
        let incoming = position(motion, replacement)?;
        let pointer = motion.pointer_id(replacement)?;
        for axis in 0..2 {
            self.origin[axis] += incoming[axis] - previous[axis];
        }
        self.pointer = pointer;
        Ok(())
    }

    fn retire(self, attached: &Attached, release: Release) -> Result<()> {
        self.timeout.remove_from(attached.main.handler());
        let region = attached.device.end_swipe();
        let recycled = self.tracker.recycle();
        let finish = self.animation.map_or(Ok(()), |animation| animation.release(release));
        region.and(recycled).and(finish)
    }
}

impl Pause {
    fn update(&mut self, velocity: f32, limits: Thresholds) {
        let Some(previous) = self.previous_velocity.replace(velocity) else { return; };
        if self.disallowed {
            self.paused = false;
            return;
        }
        let speed = velocity.abs();
        let previous_speed = previous.abs();
        let paused = if self.paused {
            speed < limits.fast || previous_speed < limits.fast
        } else if (velocity < 0.0) != (previous < 0.0) {
            false
        } else {
            let changed = speed < previous_speed * 0.6 && speed < limits.somewhat_fast;
            speed < limits.very_slow && previous_speed < limits.very_slow
                || !self.ever_paused && changed
        };
        self.paused = paused;
        self.ever_paused |= paused;
    }
}

impl Thresholds {
    fn load(attached: &Attached) -> Result<Self> {
        let resources = attached.base.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = attached.base.package_name();
        let dimension = |name: &str| {
            let id = resources.named_identifier(name, "dimen", &package)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            resources.dimension_float(id)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
        };
        let config = ViewConfiguration::get(&attached.base.constructor_context()?)?;
        let slop = config.scaled_touch_slop()? as f32;
        let slop_ratio = if attached.device.is_fully_gestural() { 2.0 } else { 9.0 };
        let test_harness = crate::utilities::Utilities::is_running_in_test_harness()?;
        Ok(Self {
            slop, squared_pilfer_slop: slop_ratio * slop * slop,
            maximum_fling: config.scaled_maximum_fling_velocity()? as f32 / 1000.0,
            fling: dimension("quickstep_fling_threshold_speed")?,
            pause_distance: dimension("motion_pause_detector_min_displacement_from_app")?,
            very_slow: dimension("motion_pause_detector_speed_very_slow")?,
            somewhat_fast: dimension("motion_pause_detector_speed_somewhat_fast")?,
            fast: dimension("motion_pause_detector_speed_fast")?,
            pause_timeout: if test_harness { 2000 } else { 300 },
        })
    }
}

fn lock<T>(cell: &Mutex<T>) -> MutexGuard<'_, T> { cell.lock().unwrap_or_else(PoisonError::into_inner) }

struct ReceiverSource {
    _service: Arc<TouchInteractionService>,
    _application: SharedReference,
}

impl InputEventHandler for Binding {
    fn callback_source(&self) -> Option<SharedReference> {
        let service = self.0.upgrade()?;
        let source = service.attached().and_then(|attached| attached.context.rooted()).ok()?;
        Some(InputEventReceiver::retain_callback_source(Arc::new(ReceiverSource {
            _service: service,
            _application: source.shared_application_reference(),
        })))
    }

    fn on_input_event(&self, _receiver: &InputEventReceiver, event: Event<'_>) -> Result<()> {
        let outcome = match self.0.upgrade() {
            Some(service) => {
                let monitor = service.fields().monitor.clone();
                monitor.map_or(Ok(false), |monitor| monitor.dispatch(&service, &event))
            }
            None => Ok(false),
        };
        let finished = event.finish(matches!(outcome, Ok(true)));
        outcome.map(drop).and(finished)
    }
}
