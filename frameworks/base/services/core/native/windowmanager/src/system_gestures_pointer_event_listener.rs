// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Constructor and configuration source of WMS SystemGesturesPointerEventListener.
//! Pointer dispatch must not be registered until the real MotionEvent history/
//! pointer-ID ABI and DisplayPolicy callback consumer are connected.

use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_display_manager_global::get_compatible_display;
use native_framework::native_display_manager_global::get_display_info;
use native_framework::native_graphics_region_client::Region;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_handler_runtime::Handler;
use native_framework::native_handler_runtime::{HandlerExecutor, HandlerError};
use native_framework::native_gesture_detector::{
    GestureDetector, OnGestureListener, OnDoubleTapListener, OnContextClickListener,
};
use native_framework::native_motion_event::MotionEvent;
use native_framework::native_over_scroller::OverScroller;
use native_framework::MotionEventView;
use native_framework::native_rect::Rect;
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use std::{
    error::Error,
    io,
    sync::{Arc, Mutex, Weak},
};

type AnyError = Box<dyn Error + Send + Sync>;
const DEFAULT_DISPLAY: i32 = 0;
const MAX_TRACKED_POINTERS: usize = 32;
const INVALID_POINTER_ID: i32 = -1;
const SOURCE_MOUSE: i32 = 0x0000_2002;
const SWIPE_TIMEOUT_MS: i64 = 500;
const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_MOVE: i32 = 2;
const ACTION_CANCEL: i32 = 3;
const ACTION_POINTER_DOWN: i32 = 5;
const ACTION_HOVER_MOVE: i32 = 7;
const EDGE_TOP: i32 = 1;
const EDGE_BOTTOM: i32 = 2;
const EDGE_RIGHT: i32 = 3;
const EDGE_LEFT: i32 = 4;

/// The exact callback object is provided by DisplayPolicy and retained across
/// registration, hover timer cancellation and sensor touch notifications.
#[allow(dead_code)]
pub(in crate::window_manager) trait SystemGesturesCallbacks: Send + Sync {
    fn on_swipe_from_top(&self) -> Result<(), AnyError>;
    fn on_swipe_from_bottom(&self) -> Result<(), AnyError>;
    fn on_swipe_from_right(&self) -> Result<(), AnyError>;
    fn on_swipe_from_left(&self) -> Result<(), AnyError>;
    fn on_fling(&self, duration_ms: i32) -> Result<(), AnyError>;
    fn on_down(&self) -> Result<(), AnyError>;
    fn on_up_or_cancel(&self) -> Result<(), AnyError>;
    fn on_mouse_hover(&self, edge: i32) -> Result<(), AnyError>;
    fn on_mouse_leave(&self, edge: i32) -> Result<(), AnyError>;
}

#[allow(dead_code)]
struct GestureState {
    display_cutout_touchable_region_size: i32,
    swipe_start_threshold: Rect,
    swipe_distance_threshold: i32,
    down_pointer_id: [i32; MAX_TRACKED_POINTERS],
    down_x: [f32; MAX_TRACKED_POINTERS],
    down_y: [f32; MAX_TRACKED_POINTERS],
    down_time: [i64; MAX_TRACKED_POINTERS],
    screen_height: i32,
    screen_width: i32,
    down_pointers: usize,
    swipe_fireable: bool,
    debug_fireable: bool,
    mouse_hovering_at_left: bool,
    mouse_hovering_at_top: bool,
    mouse_hovering_at_right: bool,
    mouse_hovering_at_bottom: bool,
    last_fling_time: i64,
}
impl Default for GestureState {
    fn default() -> Self {
        Self {
            display_cutout_touchable_region_size: 0,
            swipe_start_threshold: Rect::default(),
            swipe_distance_threshold: 0,
            down_pointer_id: [0; MAX_TRACKED_POINTERS],
            down_x: [0.0; MAX_TRACKED_POINTERS],
            down_y: [0.0; MAX_TRACKED_POINTERS],
            down_time: [0; MAX_TRACKED_POINTERS],
            screen_height: 0,
            screen_width: 0,
            down_pointers: 0,
            swipe_fireable: false,
            debug_fireable: false,
            mouse_hovering_at_left: false,
            mouse_hovering_at_top: false,
            mouse_hovering_at_right: false,
            mouse_hovering_at_bottom: false,
            last_fling_time: 0,
        }
    }
}

#[allow(dead_code)]
pub(in crate::window_manager) struct SystemGesturesPointerEventListener {
    context: NativeApplicationContext,
    handler: Handler,
    callbacks: Arc<dyn SystemGesturesCallbacks>,
    state: Mutex<GestureState>,
    threshold_resource_id: u32,
    cutout_region_resource_id: u32,
    gesture_detector: Mutex<Option<Arc<GestureDetector>>>,
}

#[allow(dead_code)]
impl SystemGesturesPointerEventListener {
    pub(in crate::window_manager) fn current_gesture_started_in_region(&self, region: &Region) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        region.contains(state.down_x[0] as i32, state.down_y[0] as i32)
    }

    pub(in crate::window_manager) fn new(
        context: NativeApplicationContext,
        handler: Handler,
        callbacks: Arc<dyn SystemGesturesCallbacks>,
        threshold_resource_id: u32,
        cutout_region_resource_id: u32,
    ) -> Result<Arc<Self>, AnyError> {
        let listener = Arc::new(Self {
            context,
            handler,
            callbacks,
            state: Mutex::new(GestureState::default()),
            threshold_resource_id,
            cutout_region_resource_id,
            gesture_detector: Mutex::new(None),
        });
        listener.on_configuration_changed()?;
        Ok(listener)
    }

    /// Original posted construction, outside the WMS global lock. This Runnable
    /// retains the same pointer listener until dispatch/rejection/recycle.
    pub(in crate::window_manager) fn system_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let owner = Arc::clone(self);
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let display_id = owner.context.get_display_id()
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            let global = native_framework::native_display_manager_global::global_instance()?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            if global.get_display_info(display_id)?.is_none() {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("Cannot create GestureDetector, display removed:{display_id}"));
                return Ok(());
            }
            let scroller = OverScroller::new_for_system_context(&owner.context)?;
            let listener: Arc<dyn OnGestureListener> = Arc::<FlingGestureDetector>::new_cyclic(|this| FlingGestureDetector {
                this: this.clone(), owner: Arc::downgrade(&owner), scroller: Mutex::new(scroller),
            });
            let context = Arc::new(owner.context.clone());
            // inflation_context consumes its argument but retains only a weak facet.
            // Keep this exact allocation through the constructor's virtual getters and
            // the existing replacement/release; moving the last Arc would invalidate it.
            let projection = context.clone().inflation_context();
            let ids = native_framework::native_view::ConstructorResources::framework();
            let detector = unsafe { GestureDetector::new_with_handler(projection.as_ref(),
                &ids.configuration, Some(listener), Some(&owner.handler))? };
            let old = owner.gesture_detector.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).replace(detector);
            drop(old);
            drop(context);
            Ok(())
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original post(false) ignored
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Reads Context Resources first, then DisplayManagerGlobal's real default
    /// Display, then Display.getCutout (which refreshes via the same Global).
    pub(in crate::window_manager) fn on_configuration_changed(&self) -> Result<(), AnyError> {
        let threshold = self
            .context
            .context_dimension_pixel_size(self.threshold_resource_id)?;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.swipe_start_threshold = Rect {
                left: threshold,
                top: threshold,
                right: threshold,
                bottom: threshold,
            };
            state.swipe_distance_threshold = threshold;
        }
        let display = get_compatible_display(DEFAULT_DISPLAY, None)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Other,
                "NullPointerException: SystemGestures DisplayManagerGlobal.getRealDisplay(0).getCutout()",
            )
        })?;
        let mut info = DisplayInfo::default();
        get_display_info(&display, &mut info)?;
        if let Some(cutout) = info.cutout {
            let region_size = self
                .context
                .context_dimension_pixel_size(self.cutout_region_resource_id)?;
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.display_cutout_touchable_region_size = region_size;
            let [left, top, right, bottom] = cutout.0.bounds();
            let expand = |size: i32| threshold.max(size.wrapping_add(region_size));
            state.swipe_start_threshold = Rect {
                left: expand(left[2].wrapping_sub(left[0])),
                top: expand(top[3].wrapping_sub(top[1])),
                right: expand(right[2].wrapping_sub(right[0])),
                bottom: expand(bottom[3].wrapping_sub(bottom[1])),
            };
        }
        Ok(())
    }

    pub(in crate::window_manager) fn on_display_info_changed(&self, info: &DisplayInfo) -> Result<(), AnyError> {
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.screen_width = info.logical_width;
            state.screen_height = info.logical_height;
        }
        self.on_configuration_changed()
    }

    fn capture_down(
        &self,
        event: &MotionEventView<'_>,
        pointer_index: i32,
    ) -> Result<(), CallbackFailure> {
        let pointer_id = event
            .pointer_id(pointer_index)
            .map_err(CallbackFailure::new)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = find_index(&mut state, pointer_id);
        if let Some(index) = index {
            let index_in_event = usize::try_from(pointer_index).map_err(CallbackFailure::new)?;
            state.down_x[index] = event.x(index_in_event).ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "MotionEvent pointer X unavailable after validated pointer ID",
                ))
            })?;
            state.down_y[index] = event.y(index_in_event).ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "MotionEvent pointer Y unavailable after validated pointer ID",
                ))
            })?;
            state.down_time[index] = event.event_time_millis();
        }
        Ok(())
    }

    fn detect_swipe(&self, event: &MotionEventView<'_>) -> Result<Option<i32>, CallbackFailure> {
        for pointer in 0..event.pointer_count() {
            let pointer = i32::try_from(pointer).map_err(CallbackFailure::new)?;
            let pointer_id = event.pointer_id(pointer).map_err(CallbackFailure::new)?;
            let index = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                find_index(&mut state, pointer_id)
            };
            let Some(index) = index else { continue; };
            for history in 0..event.history_size() {
                let history = i32::try_from(history).map_err(CallbackFailure::new)?;
                let time = event
                    .historical_event_time_millis(history)
                    .map_err(CallbackFailure::new)?;
                let x = event
                    .historical_x(pointer, history)
                    .map_err(CallbackFailure::new)?;
                let y = event
                    .historical_y(pointer, history)
                    .map_err(CallbackFailure::new)?;
                if let Some(edge) = self.detect_swipe_sample(index, time, x, y) {
                    return Ok(Some(edge));
                }
            }
            let pointer_index = usize::try_from(pointer).map_err(CallbackFailure::new)?;
            let x = event.x(pointer_index).ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "MotionEvent pointer X missing",
                ))
            })?;
            let y = event.y(pointer_index).ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "MotionEvent pointer Y missing",
                ))
            })?;
            if let Some(edge) = self.detect_swipe_sample(index, event.event_time_millis(), x, y) {
                return Ok(Some(edge));
            }
        }
        Ok(None)
    }

    fn detect_swipe_sample(&self, index: usize, time: i64, x: f32, y: f32) -> Option<i32> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let from_x = state.down_x[index];
        let from_y = state.down_y[index];
        let elapsed = time.wrapping_sub(state.down_time[index]);
        let threshold = &state.swipe_start_threshold;
        let distance = state.swipe_distance_threshold as f32;
        if from_y <= threshold.top as f32 && y > from_y + distance && elapsed < SWIPE_TIMEOUT_MS {
            Some(EDGE_TOP)
        } else if from_y >= (state.screen_height - threshold.bottom) as f32
            && y < from_y - distance
            && elapsed < SWIPE_TIMEOUT_MS
        {
            Some(EDGE_BOTTOM)
        } else if from_x >= (state.screen_width - threshold.right) as f32
            && x < from_x - distance
            && elapsed < SWIPE_TIMEOUT_MS
        {
            Some(EDGE_RIGHT)
        } else if from_x <= threshold.left as f32
            && x > from_x + distance
            && elapsed < SWIPE_TIMEOUT_MS
        {
            Some(EDGE_LEFT)
        } else {
            None
        }
    }

    fn hover_edge(&self, edge: i32, at_edge: bool) -> Result<(), CallbackFailure> {
        let was_hovering = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match edge {
                EDGE_LEFT => state.mouse_hovering_at_left,
                EDGE_TOP => state.mouse_hovering_at_top,
                EDGE_RIGHT => state.mouse_hovering_at_right,
                EDGE_BOTTOM => state.mouse_hovering_at_bottom,
                _ => unreachable!(),
            }
        };
        if was_hovering == at_edge {
            return Ok(());
        }
        if at_edge {
            self.callbacks
                .on_mouse_hover(edge)
                .map_err(CallbackFailure::from_boxed)?;
        } else {
            self.callbacks
                .on_mouse_leave(edge)
                .map_err(CallbackFailure::from_boxed)?;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match edge {
            EDGE_LEFT => state.mouse_hovering_at_left = at_edge,
            EDGE_TOP => state.mouse_hovering_at_top = at_edge,
            EDGE_RIGHT => state.mouse_hovering_at_right = at_edge,
            EDGE_BOTTOM => state.mouse_hovering_at_bottom = at_edge,
            _ => unreachable!(),
        }
        Ok(())
    }

    fn hover_edge_sample(
        &self,
        edge: i32,
        enters: bool,
        leaves: bool,
    ) -> Result<(), CallbackFailure> {
        let hovering = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match edge {
                EDGE_LEFT => state.mouse_hovering_at_left,
                EDGE_TOP => state.mouse_hovering_at_top,
                EDGE_RIGHT => state.mouse_hovering_at_right,
                EDGE_BOTTOM => state.mouse_hovering_at_bottom,
                _ => unreachable!(),
            }
        };
        if (!hovering && enters) || (hovering && leaves) {
            self.hover_edge(edge, !hovering)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn dump_anr(
        &self,
        writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16],
    ) -> Result<(), CallbackFailure> {
        use crate::window_manager::wms_instance::anr_diagnostics::{line_str, print, print_str};
        let mut inner = prefix.to_vec();
        inner.extend([32, 32]);
        let (cutout_size, start_threshold, distance_threshold) = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                state.display_cutout_touchable_region_size,
                state.swipe_start_threshold,
                state.swipe_distance_threshold,
            )
        };
        print(writer, prefix)?;
        line_str(writer, "SystemGestures:")?;
        print(writer, &inner)?;
        print_str(writer, "mDisplayCutoutTouchableRegionSize=")?;
        line_str(writer, &cutout_size.to_string())?;
        print(writer, &inner)?;
        print_str(writer, "mSwipeStartThreshold=")?;
        line_str(writer, &start_threshold.to_string_native())?;
        print(writer, &inner)?;
        print_str(writer, "mSwipeDistanceThreshold=")?;
        line_str(writer, &distance_threshold.to_string())
    }
}

fn find_index(state: &mut GestureState, pointer_id: i32) -> Option<usize> {
    if let Some(index) = state.down_pointer_id[..state.down_pointers]
        .iter()
        .position(|candidate| *candidate == pointer_id)
    {
        return Some(index);
    }
    if state.down_pointers == MAX_TRACKED_POINTERS || pointer_id == INVALID_POINTER_ID {
        return None;
    }
    let index = state.down_pointers;
    state.down_pointer_id[index] = pointer_id;
    state.down_pointers += 1;
    Some(index)
}

impl PointerEventListener for SystemGesturesPointerEventListener {
    fn diagnostic_string(&self)->String{
        format!("com.android.server.wm.SystemGesturesPointerEventListener@{:x}",self as *const Self as usize as u32)
    }
    fn on_pointer_event(self: Arc<Self>, motion: &Arc<MotionEvent>) -> Result<(), CallbackFailure> {
        let detector=self.gesture_detector.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(detector)=detector{
            if motion.is_touch_event(){
                unsafe{detector.on_touch_event(Some(motion.clone()),native_framework::native_application_abi::SourceLease::Rust(self.clone()))?;}
            }
        }
        let event=unsafe{MotionEventView::from_borrowed(motion.borrowed_native_for_dispatch())};
        match event.action_masked() {
            ACTION_DOWN => {
                {
                    let mut state = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.swipe_fireable = true;
                    state.debug_fireable = true;
                    state.down_pointers = 0;
                }
                self.capture_down(&event, 0)?;
                for edge in [EDGE_LEFT, EDGE_TOP, EDGE_RIGHT, EDGE_BOTTOM] {
                    self.hover_edge(edge, false)?;
                }
                self.callbacks
                    .on_down()
                    .map_err(CallbackFailure::from_boxed)?;
            }
            ACTION_POINTER_DOWN => {
                self.capture_down(&event, event.action_index())?;
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.debug_fireable {
                    // The original DEBUG callback is intentionally empty.
                    state.debug_fireable = event.pointer_count() < 5;
                }
            }
            ACTION_MOVE => {
                let fireable = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .swipe_fireable;
                if fireable {
                    let swipe = self.detect_swipe(&event)?;
                    self.state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .swipe_fireable = swipe.is_none();
                    let callback = match swipe {
                        Some(EDGE_TOP) => Some(self.callbacks.on_swipe_from_top()),
                        Some(EDGE_BOTTOM) => Some(self.callbacks.on_swipe_from_bottom()),
                        Some(EDGE_RIGHT) => Some(self.callbacks.on_swipe_from_right()),
                        Some(EDGE_LEFT) => Some(self.callbacks.on_swipe_from_left()),
                        _ => None,
                    };
                    if let Some(result) = callback {
                        result.map_err(CallbackFailure::from_boxed)?;
                    }
                }
            }
            ACTION_HOVER_MOVE if event.is_from_source(SOURCE_MOUSE) => {
                let x = event.x(0).ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "mouse hover MotionEvent has no pointer zero",
                    ))
                })?;
                let y = event.y(0).ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "mouse hover MotionEvent has no pointer zero",
                    ))
                })?;
                let (width, height) = {
                    let state = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    (state.screen_width, state.screen_height)
                };
                self.hover_edge_sample(EDGE_LEFT, x == 0.0, x > 0.0)?;
                self.hover_edge_sample(EDGE_TOP, y == 0.0, y > 0.0)?;
                self.hover_edge_sample(
                    EDGE_RIGHT,
                    x >= (width - 1) as f32,
                    x < (width - 1) as f32,
                )?;
                self.hover_edge_sample(
                    EDGE_BOTTOM,
                    y >= (height - 1) as f32,
                    y < (height - 1) as f32,
                )?;
            }
            ACTION_UP | ACTION_CANCEL => {
                {
                    let mut state = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.swipe_fireable = false;
                    state.debug_fireable = false;
                }
                self.callbacks
                    .on_up_or_cancel()
                    .map_err(CallbackFailure::from_boxed)?;
            }
            _ => {}
        }
        Ok(())
    }
}

struct FlingGestureDetector {
    this: Weak<Self>,
    owner: Weak<SystemGesturesPointerEventListener>,
    scroller: Mutex<OverScroller>,
}
impl OnGestureListener for FlingGestureDetector {
    fn double_tap_listener(&self) -> Option<Arc<dyn OnDoubleTapListener>> {
        self.this.upgrade().map(|this| this as Arc<dyn OnDoubleTapListener>)
    }
    fn context_click_listener(&self) -> Option<Arc<dyn OnContextClickListener>> {
        self.this.upgrade().map(|this| this as Arc<dyn OnContextClickListener>)
    }
    unsafe fn on_down(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_show_press(&self, _: Option<&MotionEvent>) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_single_tap_up(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> {
        let mut scroller = self.scroller.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !scroller.is_finished() { scroller.force_finished(true); }
        Ok(true)
    }
    unsafe fn on_scroll(&self, _: Option<&MotionEvent>, _: Option<&MotionEvent>, _: f32, _: f32)
        -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_long_press(&self, _: Option<&MotionEvent>) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_fling(&self, _: Option<&MotionEvent>, _: Option<&MotionEvent>, x: f32, y: f32)
        -> Result<bool, CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "SystemGestures fling owner was released")))?;
        self.scroller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .compute_scroll_offset()?;
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        let last = owner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_fling_time;
        if last != 0 && now > last.wrapping_add(5000) {
            self.scroller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_finished(true);
        }
        self.scroller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fling_from_origin(x as i32, y as i32)?;
        let duration = self.scroller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).duration().min(5000);
        owner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_fling_time = now;
        owner.callbacks.on_fling(duration).map_err(CallbackFailure::from_boxed)?;
        Ok(true)
    }
}
impl OnDoubleTapListener for FlingGestureDetector {
    unsafe fn on_single_tap_confirmed(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_double_tap(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_double_tap_event(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
}
impl OnContextClickListener for FlingGestureDetector {
    unsafe fn on_context_click(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
}
