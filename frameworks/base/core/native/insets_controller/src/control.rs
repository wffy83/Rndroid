// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InsetsAnimationControlImpl. Its initial State, control map, side
//! sets, pending values and SurfaceParams belong to this same animation object.
//! Main/InsetsAnimationThread callbacks remain the original separate receivers.
#[cfg(native_framework_libcore)]
use crate::native_event_log_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_insets_controller::{InsetsController, animation::{AnimationRunner, ControlListener,
    InternalAnimationController}};
use crate::native_compatibility_info_translator::Translator;
use native_event_log_client::{EventItem, write_event_array};
use crate::native_graphics_insets::Insets;
use crate::native_graphics_matrix_client::Matrix;
use native_handler_runtime::CallbackFailure;
use crate::native_insets_source_control::InsetsSourceControl;
use crate::native_insets_state::{InsetsState, WindowInsetsCalculation};
use native_interpolator_client::Interpolator;
use crate::native_rect::Rect;
use crate::native_surface_control_client::SurfaceControl;
use crate::native_sync_rt_surface_transaction_applier::{Builder, SurfaceParams};
use crate::native_window_insets_animation::{Bounds, WindowInsetsAnimation};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

// Same SparseArray constructed by collectSourceControls. Reads remain live;
// neither a controller-state snapshot nor a second provider map is stored here.
pub(in crate::native_insets_controller) struct ControlMap(Mutex<Vec<(i32, Option<Arc<InsetsSourceControl>>)>>);
impl ControlMap {
    pub(in crate::native_insets_controller) fn new() -> Arc<Self> { Arc::new(Self(Mutex::new(Vec::new()))) }
    pub(in crate::native_insets_controller) fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }
    pub(in crate::native_insets_controller) fn at(&self, index: usize) -> Result<Option<Arc<InsetsSourceControl>>, CallbackFailure> {
        let values = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = values.get(index).map(|(_, control)| control.clone());
        let length = values.len();
        drop(values);
        result.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(&
            format!("Index {index} out of bounds for length {length}").to_utf16_vec())))
    }
    pub(in crate::native_insets_controller) fn get(&self, id: i32) -> Option<Arc<InsetsSourceControl>> {
        let values = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.binary_search_by_key(&id, |(id, _)| *id).ok()
            .and_then(|index| values[index].1.clone())
    }
    pub(in crate::native_insets_controller) fn put(&self, id: i32, control: Option<Arc<InsetsSourceControl>>) {
        let previous = {
            let mut values = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match values.binary_search_by_key(&id, |(id, _)| *id) {
                Ok(index) => std::mem::replace(&mut values[index].1, control),
                Err(index) => { values.insert(index, (id, control)); None },
            }
        };
        drop(previous);
    }
}

/// The actual original InsetsAnimationControlCallbacks interface. Main calls
/// bind to the same Controller; RT calls bind to the original runner's inner
/// callback object. A weak inward edge avoids a permanent Running -> Root cycle.
pub(in crate::native_insets_controller) trait ControlCallbacks: Send + Sync {
    fn start_animation(&self, runner: Arc<dyn AnimationRunner>, listener: Arc<dyn ControlListener>,
        types: i32, animation: Arc<WindowInsetsAnimation>, bounds: Arc<Bounds>)
        -> Result<(), CallbackFailure>;
    fn schedule_apply(&self, runner: &Arc<dyn AnimationRunner>) -> Result<(), CallbackFailure>;
    fn notify_finished(&self, runner: &Arc<dyn AnimationRunner>, shown: bool)
        -> Result<(), CallbackFailure>;
    fn apply_surface_params(&self, params: Vec<SurfaceParams>) -> Result<(), CallbackFailure>;
    fn release_surface_control(&self, surface: &SurfaceControl) -> Result<(), CallbackFailure>;
    fn report_perceptible(&self, types: i32, perceptible: bool) -> Result<(), CallbackFailure>;
}
impl ControlCallbacks for InsetsController {
    fn start_animation(&self, runner: Arc<dyn AnimationRunner>, listener: Arc<dyn ControlListener>,
        types: i32, animation: Arc<WindowInsetsAnimation>, bounds: Arc<Bounds>)
        -> Result<(), CallbackFailure> {
        self.animations.start_animation(runner, listener, types, animation, bounds)
    }
    fn schedule_apply(&self, runner: &Arc<dyn AnimationRunner>) -> Result<(), CallbackFailure> {
        self.animations.schedule_apply_change_insets(runner)
    }
    fn notify_finished(&self, runner: &Arc<dyn AnimationRunner>, shown: bool)
        -> Result<(), CallbackFailure> { self.animations.notify_finished(runner, shown) }
    fn apply_surface_params(&self, params: Vec<SurfaceParams>) -> Result<(), CallbackFailure> {
        unsafe { self.host.apply_surface_params(params) }
    }
    fn release_surface_control(&self, surface: &SurfaceControl) -> Result<(), CallbackFailure> {
        unsafe { self.host.release_surface_control_from_rt(surface) }
    }
    fn report_perceptible(&self, types: i32, perceptible: bool) -> Result<(), CallbackFailure> {
        InsetsController::report_perceptible(self, types, perceptible)
    }
}

struct SideEntry { hash: i32, control: Arc<InsetsSourceControl> }
type SideMap = BTreeMap<i32, Vec<SideEntry>>;
fn add_side(map: &mut SideMap, side: i32, control: Arc<InsetsSourceControl>)
    -> Result<(), CallbackFailure> {
    let hash = control.hash_code()?;
    let entries = map.entry(side).or_default();
    let start = entries.partition_point(|old| old.hash < hash);
    let end = entries.partition_point(|old| old.hash <= hash);
    // ArraySet invokes the new argument's equals within its stored hash range,
    // appending a distinct equal-hash value after all collisions.
    for old in &entries[start..end] {
        if Arc::ptr_eq(&control, &old.control) || control.equals(&old.control)? { return Ok(()); }
    }
    entries.insert(end, SideEntry { hash, control });
    Ok(())
}

struct Fields {
    current_insets: Arc<Insets>,
    pending_insets: Arc<Insets>,
    pending_fraction: f32,
    current_alpha: f32,
    pending_alpha: f32,
    finished: bool,
    cancelled: bool,
    shown_on_finish: bool,
    ready_dispatched: bool,
    perceptible: Option<bool>,
    controlling_types: i32,
}
struct Temporaries { frame: Rect, matrix: Matrix }
pub(in crate::native_insets_controller) struct InsetsAnimationControlImpl {
    same: Weak<Self>,
    listener: Arc<dyn ControlListener>,
    controls: Arc<ControlMap>,
    side_controls: SideMap,
    hidden_insets: Arc<Insets>,
    shown_insets: Arc<Insets>,
    initial_state: InsetsState,
    animation_type: i32,
    layout_during_animation: i32,
    types: i32,
    callbacks: Weak<dyn ControlCallbacks>,
    animation: Arc<WindowInsetsAnimation>,
    zero_insets_ime: bool,
    translator: Option<Arc<Translator>>,
    stats_token: Option<Arc<crate::native_ime_tracker::Token>>,
    fields: Mutex<Fields>,
    temporaries: Mutex<Temporaries>,
    // The same original object's monitor, used ONLY where the RT runner
    // explicitly synchronizes(mControl); main methods do not gain a new lock.
    monitor: native_monitor_client::Monitor,
}
impl InsetsAnimationControlImpl {
    #[allow(clippy::too_many_arguments)] // Original InsetsAnimationControlImpl constructor arguments.
    pub(in crate::native_insets_controller) fn new(controls: Arc<ControlMap>, frame: Option<Rect>, state: &Mutex<InsetsState>,
        listener: Arc<dyn ControlListener>, types: i32, callbacks: &Arc<dyn ControlCallbacks>,
        duration: i64, interpolator: Option<Interpolator>, animation_type: i32,
        layout_during_animation: i32, translator: Option<Arc<Translator>>,
        stats_token: Option<Arc<crate::native_ime_tracker::Token>>) -> Result<Arc<Self>, CallbackFailure> {
        // Original Matrix field initializer precedes the copied State and body.
        let matrix = Matrix::new();
        let initial_state = InsetsState::copy_of(&state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), true);
        // The original copy constructor has completed. Do not carry this
        // Native fields guard through log/startAnimation or Host/APP callbacks.
        let mut side_controls = SideMap::new();
        let (current, hidden, shown, zero_insets_ime) = if let Some(frame) = frame {
            let current = insets_from_state(&initial_state, frame, types, None)?;
            set_controls_visible(&initial_state, &controls, false)?;
            let hidden = insets_from_state(&initial_state, frame, types, None)?;
            set_controls_visible(&initial_state, &controls, true)?;
            let mut sides = BTreeMap::new();
            let shown = insets_from_state(&initial_state, frame, types, Some(&mut sides))?;
            let zero = shown.bottom == 0 && types & 8 != 0;
            if zero { sides.insert(crate::native_insets_source_client::ID_IME, 3); }
            for (id, side) in sides.iter().rev() {
                if let Some(control) = controls.get(*id) { add_side(&mut side_controls, *side, control)?; }
            }
            (current, hidden, shown, zero)
        } else {
            let current = hinted_insets(Some(&initial_state), &controls, true)?;
            let hidden = hinted_insets(None, &controls, false)?;
            let shown = hinted_insets(None, &controls, true)?;
            let zero = shown.bottom == 0 && types & 8 != 0;
            let count = controls.len();
            for index in (0..count).rev() {
                let Some(control) = controls.at(index)? else { continue; };
                let hint = control.insets_hint().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut side = inset_side(hint);
                if side == 4 && control.source_type() == 8 { side = 3; }
                add_side(&mut side_controls, side, control)?;
            }
            (current, hidden, shown, zero)
        };
        let animation = WindowInsetsAnimation::new(types, interpolator, duration);
        animation.set_alpha(1.0);
        let control = Arc::new_cyclic(|same| Self { same: same.clone(), listener: listener.clone(),
            controls, side_controls, hidden_insets: hidden, shown_insets: shown, initial_state,
            animation_type, layout_during_animation, types, callbacks: Arc::downgrade(callbacks),
            animation, zero_insets_ime, translator, stats_token,
            fields: Mutex::new(Fields { current_insets: current.clone(), pending_insets: current,
                pending_fraction: 0.0, current_alpha: 1.0, pending_alpha: 1.0,
                finished: false, cancelled: false, shown_on_finish: false, ready_dispatched: false,
                perceptible: None, controlling_types: types }),
            temporaries: Mutex::new(Temporaries { frame: Rect::default(), matrix }),
            monitor: native_monitor_client::Monitor::new() });
        control.log_start()?;
        callbacks.start_animation(control.clone(), listener, types, control.animation.clone(),
            Bounds::new(Some(control.hidden_insets.clone()), Some(control.shown_insets.clone())))?;
        Ok(control)
    }
    fn actual(&self) -> Arc<dyn AnimationRunner> {
        self.same.upgrade().expect("active original animation/Running or callback source")
    }
    pub(in crate::native_insets_controller) fn controls(&self) -> &Arc<ControlMap> { &self.controls }
    pub(in crate::native_insets_controller) fn with_monitor<T>(&self, operation: impl FnOnce() -> T) -> T {
        let _monitor = self.monitor.enter();
        operation()
    }
    fn callbacks(&self) -> Arc<dyn ControlCallbacks> {
        self.callbacks.upgrade().expect("active original Controller or RT-runner callback source")
    }
    fn set_values(&self, insets: Option<Arc<Insets>>, alpha: f32, fraction: f32,
        allow_finished: bool) -> Result<(), CallbackFailure> {
        if !allow_finished && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Can't change insets on an animation that is finished.".to_utf16_vec())));
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelled {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Can't change insets on an animation that is cancelled.".to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_fraction = sanitize(fraction);
        let insets = insets.unwrap_or_else(|| self.current_insets());
        let insets = if self.zero_insets_ime { insets }
            else { Insets::max(&Insets::min(&insets, &self.shown_insets), &self.hidden_insets) };
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).pending_insets, insets);
        drop(retired);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_alpha = sanitize(alpha);
        self.callbacks().schedule_apply(&self.actual())?;
        // scheduleApply may execute immediately/reenter. Read live values only
        // after it returns, and commit mPerceptible only after its callback.
        let (insets, alpha, previous) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.pending_insets.clone(), fields.pending_alpha, fields.perceptible)
        };
        let perceptible = insets.values().into_iter().zip(self.shown_insets.values())
            .zip(self.hidden_insets.values()).all(|((value, shown), hidden)|
                value.wrapping_mul(100) >= shown.wrapping_sub(hidden).wrapping_mul(5)) && alpha >= 0.5;
        if previous != Some(perceptible) {
            self.callbacks().report_perceptible(self.types, perceptible)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).perceptible = Some(perceptible);
        }
        Ok(())
    }
    pub(in crate::native_insets_controller) fn apply_change(&self, mut out: Option<&mut InsetsState>) -> Result<bool, CallbackFailure> {
        if self.is_cancelled() { return Ok(false); }
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_insets.clone();
        let offset = Insets::subtract(&self.shown_insets, &pending);
        let mut params = Vec::new();
        for side in 0..4 {
            let insets = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_insets.clone();
            let alpha = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_alpha;
            self.update_side(side, offset.values()[side as usize], insets.values()[side as usize],
                &mut params, out.as_deref_mut(), alpha)?;
        }
        self.callbacks().apply_surface_params(params)?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let pending = fields.pending_insets.clone();
            std::mem::replace(&mut fields.current_insets, pending)
        };
        drop(retired);
        self.animation.set_fraction(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_fraction);
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.current_alpha = fields.pending_alpha;
        }
        self.animation.set_alpha(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_alpha);
        if self.is_finished() {
            let shown = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown_on_finish;
            self.callbacks().notify_finished(&self.actual(), shown)?;
            self.release_leashes()?;
        }
        Ok(self.is_finished())
    }
    fn update_side(&self, side: i32, offset: i32, inset: i32, params: &mut Vec<SurfaceParams>,
        mut out: Option<&mut InsetsState>, alpha: f32) -> Result<(), CallbackFailure> {
        let Some(entries) = self.side_controls.get(&side) else { return Ok(()); };
        for entry in entries.iter().rev() {
            let control = &entry.control;
            let source = self.initial_state.peek_source(control.id());
            let leash = control.leash();
            let first_point = control.surface_position().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let x = first_point.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
            let second_point = control.surface_position().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let y = second_point.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
            let mut temporary = self.temporaries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            temporary.matrix.set_translate(x as f32, y as f32);
            if let Some(source) = source {
                let [left, top, right, bottom] = unsafe { crate::native_insets_source::source_frame(source.as_handle()) };
                temporary.frame = Rect { left, top, right, bottom };
            }
            let surface_offset = self.translator.as_ref().map_or(offset as f32, |translator|
                translator.translate_length_in_app_window_to_screen(offset as f32));
            match side {
                0 => { temporary.matrix.post_translate(-surface_offset, 0.0); temporary.frame.offset(offset.wrapping_neg(), 0); }
                1 => { temporary.matrix.post_translate(0.0, -surface_offset); temporary.frame.offset(0, offset.wrapping_neg()); }
                2 => { temporary.matrix.post_translate(surface_offset, 0.0); temporary.frame.offset(offset, 0); }
                3 => { temporary.matrix.post_translate(0.0, surface_offset); temporary.frame.offset(0, offset); }
                _ => {}
            }
            let visible = if self.zero_insets_ime && side == 3 { self.animation_type == 0 || !self.is_finished() }
                else { inset != 0 };
            if let (Some(out), Some(source)) = (out.as_deref_mut(), source) {
                let copy = source.copy();
                unsafe { crate::native_insets_source::source_set_visible(copy.as_handle(), visible) };
                let frame = temporary.frame;
                copy.set_frame(frame.left, frame.top, frame.right, frame.bottom);
                out.add_source(copy);
            }
            if let Some(leash) = leash {
                params.push(Builder::new(leash).with_alpha(alpha)
                    .with_matrix(Some(&temporary.matrix)).with_visibility(visible).build());
            }
        }
        Ok(())
    }
    fn release_leashes(&self) -> Result<(), CallbackFailure> {
        let count = self.controls.len();
        for index in (0..count).rev() {
            if let Some(control) = self.controls.at(index)? {
                control.release(|surface| self.callbacks().release_surface_control(surface))?;
            }
        }
        Ok(())
    }
    fn stats_log_item(&self) -> EventItem<'_> {
        match &self.stats_token {
            None => EventItem::String("TOKEN_NONE"),
            Some(token) => token.tag().map_or(EventItem::Null, EventItem::StringUtf16),
        }
    }
    fn log_start(&self) -> Result<(), CallbackFailure> {
        if crate::native_ime_tracker::debug_ime_visibility()? && self.types & 8 != 0 {
            let current = format!("Current:{}", self.current_insets());
            let shown = format!("Shown:{}", self.shown_insets);
            let hidden = format!("Hidden:{}", self.hidden_insets);
            write_event_array(32006, Some(&[self.stats_log_item(), EventItem::Int32(self.animation_type),
                EventItem::Float32(self.current_alpha()), EventItem::String(&current),
                EventItem::String(&shown), EventItem::String(&hidden)]));
        }
        Ok(())
    }
}
impl AnimationRunner for InsetsAnimationControlImpl {
    fn types(&self) -> i32 { self.types }
    fn controlling_types(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).controlling_types
    }
    fn animation(&self) -> Arc<WindowInsetsAnimation> { self.animation.clone() }
    fn animation_type(&self) -> i32 { self.animation_type }
    fn is_cancelled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelled
    }
    fn stats_token(&self) -> Option<Arc<crate::native_ime_tracker::Token>> { self.stats_token.clone() }
    fn internal_controller(&self) -> Option<&dyn InternalAnimationController> { Some(self) }
    fn notify_control_revoked(&self, types: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).controlling_types &= !types;
        Ok(())
    }
    fn update_surface_position(&self, controller: &InsetsController) -> Result<(), CallbackFailure> {
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_controls.len();
        for index in (0..count).rev() {
            let control = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .tmp_controls[index].1.clone();
            let Some(target) = self.controls.get(control.id()) else { continue; };
            let point = control.surface_position().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let point = *point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            target.set_surface_position(point.x, point.y)?;
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), CallbackFailure> {
        if self.is_finished() { return Ok(()); }
        let insets = if self.layout_during_animation == 0 { self.shown_insets.clone() }
            else { self.hidden_insets.clone() };
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).pending_insets, insets);
        drop(retired);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_alpha = 1.0;
        self.apply_change(None)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelled = true;
        let ready = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready_dispatched;
        self.listener.on_cancelled(ready.then(|| self.actual()).as_ref())?;
        if crate::native_ime_tracker::debug_ime_visibility()? && self.types & 8 != 0 {
            let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_insets.to_string();
            write_event_array(32008, Some(&[self.stats_log_item(), EventItem::Int32(self.animation_type),
                EventItem::String(&pending)]));
        }
        self.release_leashes()
    }
}
impl InternalAnimationController for InsetsAnimationControlImpl {
    fn hidden_state_insets(&self) -> Arc<Insets> { self.hidden_insets.clone() }
    fn shown_state_insets(&self) -> Arc<Insets> { self.shown_insets.clone() }
    fn current_insets(&self) -> Arc<Insets> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_insets.clone()
    }
    fn current_fraction(&self) -> f32 { self.animation.fraction() }
    fn current_alpha(&self) -> f32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_alpha
    }
    fn has_zero_insets_ime(&self) -> bool { self.zero_insets_ime }
    fn is_finished(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished
    }
    fn set_ready_dispatched(&self, dispatched: bool) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready_dispatched = dispatched;
    }
    fn set_insets_and_alpha(&self, insets: Option<Arc<Insets>>, alpha: f32, fraction: f32)
        -> Result<(), CallbackFailure> { self.set_values(insets, alpha, fraction, false) }
    fn apply_change_insets(&self, state: &mut InsetsState) -> Result<bool, CallbackFailure> {
        self.apply_change(Some(state))
    }
    fn finish(&self, shown: bool) -> Result<(), CallbackFailure> {
        if self.is_cancelled() || self.is_finished() { return Ok(()); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown_on_finish = shown;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished = true;
        let insets = if shown { self.shown_insets.clone() } else { self.hidden_insets.clone() };
        let alpha = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_alpha;
        self.set_values(Some(insets.clone()), alpha, 1.0, true)?;
        self.listener.on_finished(&self.actual())?;
        if crate::native_ime_tracker::debug_ime_visibility()? && self.types & 8 != 0 {
            let insets = insets.to_string();
            write_event_array(32007, Some(&[self.stats_log_item(), EventItem::Int32(self.animation_type),
                EventItem::Float32(self.current_alpha()), EventItem::Int32(i32::from(shown)),
                EventItem::String(&insets)]));
        }
        Ok(())
    }
}
fn sanitize(value: f32) -> f32 {
    if value >= 1.0 { 1.0 } else if value <= 0.0 { 0.0 } else { value }
}
fn inset_side(value: [i32; 4]) -> i32 {
    if value == [0; 4] { 4 } else if value[0] != 0 { 0 } else if value[1] != 0 { 1 }
        else if value[2] != 0 { 2 } else if value[3] != 0 { 3 } else { 5 }
}
fn insets_from_state(state: &InsetsState, frame: Rect, types: i32,
    sides: Option<&mut BTreeMap<i32, i32>>) -> Result<Arc<Insets>, CallbackFailure> {
    Ok(state.calculate_window_insets(frame, None, WindowInsetsCalculation {
        legacy_soft_input_mode: 0x10, window_type: 2, ..WindowInsetsCalculation::default()
    }, sides)?.get_insets(types))
}
fn set_controls_visible(state: &InsetsState, controls: &ControlMap, shown: bool)
    -> Result<(), CallbackFailure> {
    let count = controls.len();
    for index in (0..count).rev() {
        let Some(control) = controls.at(index)? else { continue; };
        if let Some(source) = state.peek_source(control.id()) {
            unsafe { crate::native_insets_source::source_set_visible(source.as_handle(), shown) };
        }
    }
    Ok(())
}
fn hinted_insets(state: Option<&InsetsState>, controls: &ControlMap, shown: bool)
    -> Result<Arc<Insets>, CallbackFailure> {
    let mut insets = Insets::none();
    if !shown { return Ok(insets); }
    let count = controls.len();
    for index in (0..count).rev() {
        let Some(control) = controls.at(index)? else { continue; };
        if state.map_or(true, |state| state.is_source_or_default_visible(control.id(), control.source_type())) {
            let hint = control.insets_hint().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            insets = Insets::max(&insets, &Insets::of_array(hint));
        }
    }
    Ok(insets)
}
