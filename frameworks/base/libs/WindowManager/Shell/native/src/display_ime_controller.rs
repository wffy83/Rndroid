// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/DisplayImeController.java
// Copyright (C) 2019 The Android Open Source Project

//! Original DisplayImeController, display registrations and same-Frame animation path.
use crate::sorted_map::SortedMap;
use crate::{display_controller::{DisplayController, OnDisplaysChangedListener},
    display_insets_controller::{DisplayInsetsController, OnInsetsChangedListener},
    handler_executor::{HandlerExecutor, Runnable}, shell_init::ShellInit, transaction_pool::TransactionPool};
use native_application_abi::{Reference, SourceBinding};
use native_configuration_client::Configuration;
use native_display_window_insets_sdk::{Component, ControlArray, StatsToken};
use native_handler_runtime::CallbackFailure;
use native_insets_source_sdk::{InsetsSource, Frame};
use native_insets_source_control_sdk::InsetsSourceControl;
use native_insets_state_sdk::InsetsState;
use native_interpolator_client::Interpolator;
use native_monitor_client::Monitor;
use native_surface_control_sdk::Transaction;
use native_value_animator_client::{AnimationListener, ValueAnimator, ValueListener, ValueUpdateAction, ValueUpdateListener};
use native_window_manager_service_sdk::WindowManagerService;
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak,
    atomic::{AtomicBool, Ordering}}};
const TAG: &str = "DisplayImeController";
const IME: i32 = 8;
const ID_IME: i32 = 3;
const DIRECTION_NONE: i32 = 0;
const DIRECTION_SHOW: i32 = 1;
const DIRECTION_HIDE: i32 = 2;
const ANIMATION_CREATE: i32 = 26;
const ANIMATION_RUNNING: i32 = 27;

/// Same original DisplayImeController class cohort, not a process-global APP registry.
pub struct ClassFields { interpolator: OnceCell<Interpolator> }
impl ClassFields {
    /// Original class fields are initialized on first actual construction in this cohort.
    pub fn new() -> Arc<Self> { Arc::new(Self { interpolator: OnceCell::new() }) }
    fn initialize(&self) -> Result<(), CallbackFailure> {
        self.interpolator.get_or_try_init(|| Interpolator::cubic(0.4, 0.0, 0.2, 1.0)
            .map_err(CallbackFailure::new)).map(|_| ())
    }
}
/// Original ImePositionProcessor defaults, synchronously entered under the same monitor.
pub trait ImePositionProcessor: Send + Sync {
    /// Flags are ORed in live list order; bit1 disables alpha.
    fn on_ime_start_positioning(&self, _display: i32, _hidden: i32, _shown: i32,
        _show: bool, _floating: bool, _transaction: &Transaction) -> Result<i32, CallbackFailure> { Ok(0) }
    /// Same transaction as the position producer, not an independent apply.
    fn on_ime_position_changed(&self, _display: i32, _top: i32, _transaction: &Transaction) -> Result<(), CallbackFailure> { Ok(()) }
    /// Same end transaction, including the original cancelled flag.
    fn on_ime_end_positioning(&self, _display: i32, _cancelled: bool, _transaction: &Transaction) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original target-ownership change.
    fn on_ime_control_target_changed(&self, _display: i32, _controlling: bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original visible-state change, not source-map or client-visible substitution.
    fn on_ime_visibility_changed(&self, _display: i32, _showing: bool) -> Result<(), CallbackFailure> { Ok(()) }
}
struct Processors { entries: Vec<Arc<dyn ImePositionProcessor>>, modification: usize }
/// Same Shell controller and constructor-supplied owners; it owns no Frame animation clock.
pub struct DisplayImeController {
    service: Option<WindowManagerService>, _executor: Arc<HandlerExecutor>,
    pool: Arc<TransactionPool>, display: Arc<DisplayController>, insets: Arc<DisplayInsetsController>,
    per_display: Mutex<SortedMap<i32, Arc<PerDisplay>>>, processors: Mutex<Processors>,
    processor_monitor: Monitor, source: SourceBinding, classes: Arc<ClassFields>,
    same: Weak<Self>, display_listener: Arc<DisplayListener>,
}
struct DisplayListener { enclosing: Weak<DisplayImeController> }
impl OnDisplaysChangedListener for DisplayListener {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> { self.enclosing.upgrade().ok_or_else(retired)?.on_display_added(id) }
    fn on_display_configuration_changed(&self, id: i32, _: Option<&Configuration>) -> Result<(), CallbackFailure> {
        self.enclosing.upgrade().ok_or_else(retired)?.on_display_configuration_changed(id)
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> { self.enclosing.upgrade().ok_or_else(retired)?.on_display_removed(id) }
}
struct Fields {
    requested_types: i32, control: Option<InsetsSourceControl>, direction: i32,
    animation: Option<ValueAnimator>, rotation: i32, showing: bool, frame: [i32;4], animate_alpha: bool,
}
/// One original PerDisplay; inward enclosing references avoid permanent component cycles.
pub struct PerDisplay { id: i32, insets: InsetsState, fields: Mutex<Fields>, enclosing: Weak<DisplayImeController>, same: Weak<Self> }
impl DisplayImeController {
    /// Original class initialization, field allocations, assignments, then this::onInit.
    // The original six constructor inputs stay independent. These two additional
    // Native-only arguments preserve the instance source and separate class cohort.
    #[allow(clippy::too_many_arguments)]
    pub fn new(service: Option<WindowManagerService>, shell_init: &ShellInit,
        display: Arc<DisplayController>, insets: Arc<DisplayInsetsController>, pool: Arc<TransactionPool>,
        executor: Arc<HandlerExecutor>, source: SourceBinding, classes: Arc<ClassFields>) -> Result<Arc<Self>, CallbackFailure> {
        classes.initialize()?;
        let owner = Arc::new_cyclic(|same| Self { service, _executor: executor, pool, display, insets,
            per_display: Mutex::new(SortedMap::default()), processors: Mutex::new(Processors { entries: Vec::new(), modification: 0 }),
            processor_monitor: Monitor::new(), source, classes, same: same.clone(),
            display_listener: Arc::new(DisplayListener { enclosing: same.clone() }) });
        let same = owner.clone(); shell_init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?; Ok(owner)
    }
    fn on_init(&self) -> Result<(), CallbackFailure> { self.display.add_display_window_listener(self.display_listener.clone()) }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        native_input_method_manager_client::remove_ime_surface(Some(&mut |original| {
            let Some(readout) = native_throwable_sdk::borrowed_readout(&original) else { return Err(original); };
            unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
                &TAG.encode_utf16().collect::<Vec<_>>(), &"Failed to remove IME surface.".encode_utf16().collect::<Vec<_>>(), readout) }.map(|_| ())
        }))
    }
    fn layout(&self, id: i32) -> Result<Arc<crate::display_layout::DisplayLayout>, CallbackFailure> {
        self.display.get_display_layout(id).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        let rotation = self.layout(id)?.rotation();
        let state = InsetsState::new()?;
        let pd = Arc::new_cyclic(|same| PerDisplay { id, insets: state, enclosing: self.same.clone(), same: same.clone(),
            fields: Mutex::new(Fields { requested_types: !IME, control: None, direction: DIRECTION_NONE,
                animation: None, rotation, showing: false, frame: [0;4], animate_alpha: true }) });
        self.insets.add_insets_changed_listener(id, pd.clone());
        let previous = lock(&self.per_display).insert(id, pd); drop(previous); Ok(())
    }
    fn on_display_configuration_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let pd = lock(&self.per_display).get(&id).cloned(); let Some(pd) = pd else { return Ok(()); };
        let rotation = lock(&pd.fields).rotation;
        if self.layout(id)?.rotation() != rotation && pd.is_ime_showing()? { pd.start_animation(true, false, None)?; }
        Ok(())
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        let pd = lock(&self.per_display).get(&id).cloned(); let Some(pd) = pd else { return Ok(()); };
        let listener: Arc<dyn OnInsetsChangedListener> = pd;
        self.insets.remove_insets_changed_listener(id, &listener);
        let previous = lock(&self.per_display).remove(&id); drop(previous); Ok(())
    }
    /// Original contains/append under the same recursive monitor.
    pub fn add_position_processor(&self, processor: Arc<dyn ImePositionProcessor>) {
        let _monitor = self.processor_monitor.enter(); let mut fields = lock(&self.processors);
        if fields.entries.iter().any(|value| std::ptr::eq(Arc::as_ptr(value) as *const (), Arc::as_ptr(&processor) as *const ())) { return; }
        fields.entries.push(processor); fields.modification = fields.modification.wrapping_add(1);
    }
    /// Original removes first same-identity processor and updates the live list's modCount.
    pub fn remove_position_processor(&self, processor: &Arc<dyn ImePositionProcessor>) {
        let _monitor = self.processor_monitor.enter();
        let removed = { let mut fields = lock(&self.processors);
            fields.entries.iter().position(|value| std::ptr::eq(Arc::as_ptr(value) as *const (), Arc::as_ptr(processor) as *const ())).map(|index| {
                fields.modification = fields.modification.wrapping_add(1); fields.entries.remove(index)
            }) };
        drop(removed);
    }
    fn processors(&self, mut call: impl FnMut(&dyn ImePositionProcessor) -> Result<i32, CallbackFailure>) -> Result<i32, CallbackFailure> {
        let _monitor = self.processor_monitor.enter();
        let expected = lock(&self.processors).modification; let mut cursor = 0; let mut flags = 0;
        loop {
            let processor = { let fields = lock(&self.processors);
                // ArrayList.Itr.hasNext compares cursor to the LIVE size before next's modCount check.
                if cursor == fields.entries.len() { return Ok(flags); }
                if expected != fields.modification { drop(fields); return Err(native_throwable_sdk::concurrent_modification_failure()); }
                fields.entries[cursor].clone()
            };
            cursor += 1; flags |= call(processor.as_ref())?;
        }
    }
}
impl PerDisplay {
    fn owner(&self) -> Result<Arc<DisplayImeController>, CallbackFailure> { self.enclosing.upgrade().ok_or_else(retired) }
    fn control(&self) -> Option<InsetsSourceControl> { lock(&self.fields).control.clone() }
    fn animation(&self) -> Option<ValueAnimator> { lock(&self.fields).animation.clone() }
    fn showing(&self) -> bool { lock(&self.fields).showing }
    fn is_ime_showing(&self) -> Result<bool, CallbackFailure> {
        let source = self.insets.peek_source(ID_IME)?;
        Ok(match source { None => false, Some(source) => self.control().is_some() && source.is_visible()? })
    }
    fn update_visibility(&self, showing: bool) -> Result<(), CallbackFailure> {
        { let mut fields = lock(&self.fields); if fields.showing == showing { return Ok(()); } fields.showing = showing; }
        self.owner()?.processors(|processor| processor.on_ime_visibility_changed(self.id, showing).map(|()| 0)).map(|_| ())
    }
    fn apply_visibility_to_leash(&self, control: &InsetsSourceControl) -> Result<(), CallbackFailure> {
        let leash = control.leash()?; let Some(leash) = leash else { return Ok(()); };
        let owner = self.owner()?; let transaction = owner.pool.acquire()?;
        if self.showing() { transaction.show(Some(&leash))?; } else { transaction.hide(Some(&leash))?; }
        transaction.apply()?; owner.pool.release(transaction)
    }
    fn set_visible_directly(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.insets.set_source_visible(ID_IME, visible)?;
        let types = { let mut fields = lock(&self.fields);
            fields.requested_types = if visible { fields.requested_types | IME } else { fields.requested_types & !IME }; fields.requested_types };
        let owner = self.owner()?; let service = owner.service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match service.update_display_window_requested_visible_types(self.id, types) {
            Err(failure) if failure.remote_exception => Ok(()), Err(failure) => Err(failure.original), Ok(()) => Ok(()),
        }
    }
    fn ime_top(&self, offset: f32) -> i32 { lock(&self.fields).frame[1].wrapping_add(offset as i32) }

    fn start_animation(&self, show: bool, force_restart: bool, token: Option<&StatsToken>) -> Result<(), CallbackFailure> {
        let source = self.insets.peek_source(ID_IME)?;
        if source.is_none() || self.control().is_none() { return native_display_window_insets_sdk::on_failed(token, ANIMATION_CREATE); }
        let source = source.expect("original source null branch"); let new_frame = source.frame()?;
        let frame = new_frame.values()?; let height = frame[3].wrapping_sub(frame[1]);
        let owner = self.owner()?;
        let floating = (height == 0 || height <= owner.layout(self.id)?.nav_bar_frame_height()) && show;
        if floating {
            lock(&self.fields).frame = new_frame.values()?;
            let inset = (owner.layout(self.id)?.density() * -80.0) as i32;
            let mut fields = lock(&self.fields); fields.frame[3] = fields.frame[3].wrapping_sub(inset);
        } else {
            let frame = new_frame.values()?;
            if frame[3].wrapping_sub(frame[1]) != 0 { lock(&self.fields).frame = frame; }
        }
        let direction = lock(&self.fields).direction;
        if (!force_restart && direction == DIRECTION_SHOW && show) || (direction == DIRECTION_HIDE && !show) {
            return native_display_window_insets_sdk::on_cancelled(token, ANIMATION_CREATE);
        }
        let mut seek = None;
        if let Some(animation) = self.animation() {
            if animation.is_running()? { seek = Some(animation.animated_value()?); }
            animation.cancel()?;
        }
        let default_y = self.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .surface_position()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.y()? as f32;
        let x = self.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .surface_position()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.x()? as f32;
        let height = { let fields = lock(&self.fields); fields.frame[3].wrapping_sub(fields.frame[1]) };
        let hidden_y = default_y + height as f32; let shown_y = default_y;
        let start_y = if show { hidden_y } else { shown_y }; let end_y = if show { shown_y } else { hidden_y };
        let direction = lock(&self.fields).direction;
        if direction == DIRECTION_NONE && self.showing() && show { seek = Some(shown_y); }
        lock(&self.fields).direction = if show { DIRECTION_SHOW } else { DIRECTION_HIDE };
        self.update_visibility(show)?;
        let animation = ValueAnimator::of_float_pair(start_y, end_y)?;
        let previous = lock(&self.fields).animation.replace(animation); drop(previous);
        self.animation().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_duration(if show { 275 } else { 340 })?;
        if let Some(seek) = seek {
            self.animation().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_current_fraction((seek - start_y) / (end_y - start_y))?;
        }
        // The original lambda and anonymous AnimatorListener are TWO separate
        // objects. Neither holds a strong inward PerDisplay/component backedge.
        let update = Arc::new(UpdateCallback { per_display: self.same.clone(), x, hidden_y, shown_y, floating });
        self.animation().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .add_update_listener(ValueUpdateListener::shared(update))?;
        self.animation().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_interpolator(owner.classes.interpolator.get())?;
        native_display_window_insets_sdk::on_progress(token, ANIMATION_CREATE)?;
        let listener = Arc::new(ImeAnimationListener { per_display: self.same.clone(), x, hidden_y, shown_y, start_y, end_y,
            floating, token: token.cloned(), cancelled: AtomicBool::new(false) });
        self.animation().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .add_listener(ValueListener::shared(listener))?;
        if !show { self.set_visible_directly(false)?; }
        let root = Arc::new(AnimationRoot { _per_display: self.same.upgrade().ok_or_else(retired)?, _enclosing: owner.clone() });
        let root = unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_animation_root, release_animation_root) };
        self.animation().ok_or_else(native_throwable_sdk::null_pointer_failure)?.start(&root, &owner.source)?;
        if show { self.set_visible_directly(true)?; }
        Ok(())
    }
}
struct AnimationRoot { _per_display: Arc<PerDisplay>, _enclosing: Arc<DisplayImeController> }
struct UpdateCallback { per_display: Weak<PerDisplay>, x: f32, hidden_y: f32, shown_y: f32, floating: bool }
struct ImeAnimationListener { per_display: Weak<PerDisplay>, x: f32, hidden_y: f32, shown_y: f32,
    start_y: f32, end_y: f32, floating: bool, token: Option<StatsToken>, cancelled: AtomicBool }
impl ValueUpdateAction for UpdateCallback {
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        let pd = self.per_display.upgrade().ok_or_else(retired)?; let owner = pd.owner()?;
        let transaction = owner.pool.acquire()?;
        let value = animator.animated_value()?;
        transaction.set_position(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref(), self.x, value)?;
        let alpha = if lock(&pd.fields).animate_alpha || self.floating { (value - self.hidden_y) / (self.shown_y - self.hidden_y) } else { 1.0 };
        transaction.set_alpha(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref(), alpha)?;
        let top = pd.ime_top(value);
        owner.processors(|processor| processor.on_ime_position_changed(pd.id, top, &transaction).map(|()| 0))?;
        transaction.apply()?; owner.pool.release(transaction)
    }
}
impl ImeAnimationListener {
    fn start(&self) -> Result<(), CallbackFailure> {
        let pd = self.per_display.upgrade().ok_or_else(retired)?; let owner = pd.owner()?;
        let transaction = owner.pool.acquire()?;
        transaction.set_position(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref(), self.x, self.start_y)?;
        let hidden_top = pd.ime_top(self.hidden_y);
        let shown_top = pd.ime_top(self.shown_y);
        let showing = lock(&pd.fields).direction == DIRECTION_SHOW;
        let flags = owner.processors(|processor| processor.on_ime_start_positioning(
            pd.id, hidden_top, shown_top, showing, self.floating, &transaction))?;
        lock(&pd.fields).animate_alpha = flags & 1 == 0;
        let alpha = if lock(&pd.fields).animate_alpha || self.floating { (self.start_y - self.hidden_y) / (self.shown_y - self.hidden_y) } else { 1.0 };
        transaction.set_alpha(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref(), alpha)?;
        let direction = lock(&pd.fields).direction;
        if direction == DIRECTION_SHOW {
            native_display_window_insets_sdk::on_progress(self.token.as_ref(), ANIMATION_RUNNING)?;
            transaction.show(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref())?;
        }
        if native_display_window_insets_sdk::debug_ime_visibility()? { self.log_start(&pd, alpha)?; }
        transaction.apply()?; owner.pool.release(transaction)
    }
    fn cancel(&self) -> Result<(), CallbackFailure> {
        self.cancelled.store(true, Ordering::Relaxed);
        if native_display_window_insets_sdk::debug_ime_visibility()? {
            let pd = self.per_display.upgrade().ok_or_else(retired)?;
            let tag = stats_tag(self.token.as_ref())?; let hint = hint_text(&pd)?;
            native_event_log_client::write_event_array(32011, Some(&[tag_item(tag.as_deref()), native_event_log_client::EventItem::Int32(pd.id), native_event_log_client::EventItem::String(&hint)]));
        } Ok(())
    }
    fn end(&self) -> Result<(), CallbackFailure> {
        let pd = self.per_display.upgrade().ok_or_else(retired)?; let owner = pd.owner()?;
        let transaction = owner.pool.acquire()?;
        if !self.cancelled.load(Ordering::Relaxed) {
            transaction.set_position(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref(), self.x, self.end_y)?;
            transaction.set_alpha(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref(), 1.0)?;
        }
        let cancelled = self.cancelled.load(Ordering::Relaxed);
        owner.processors(|processor| processor.on_ime_end_positioning(pd.id, cancelled, &transaction).map(|()| 0))?;
        let direction = lock(&pd.fields).direction;
        if direction == DIRECTION_HIDE && !self.cancelled.load(Ordering::Relaxed) {
            native_display_window_insets_sdk::on_progress(self.token.as_ref(), ANIMATION_RUNNING)?;
            transaction.hide(pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?.as_ref())?;
            owner.remove_ime_surface()?;
            native_display_window_insets_sdk::on_hidden(self.token.as_ref())?;
        } else if direction == DIRECTION_SHOW && !self.cancelled.load(Ordering::Relaxed) {
            native_display_window_insets_sdk::on_shown(self.token.as_ref())?;
        } else if self.cancelled.load(Ordering::Relaxed) { native_display_window_insets_sdk::on_cancelled(self.token.as_ref(), ANIMATION_RUNNING)?; }
        if native_display_window_insets_sdk::debug_ime_visibility()? { self.log_end(&pd)?; }
        transaction.apply()?; owner.pool.release(transaction)?;
        lock(&pd.fields).direction = DIRECTION_NONE;
        let previous = lock(&pd.fields).animation.take(); drop(previous); Ok(())
    }
    fn log_start(&self, pd: &PerDisplay, alpha: f32) -> Result<(), CallbackFailure> {
        let tag = stats_tag(self.token.as_ref())?; let direction = lock(&pd.fields).direction;
        let leash = leash_text(pd)?; let hint = hint_text(pd)?; let position = position_text(pd)?; let frame = frame_text(pd);
        native_event_log_client::write_event_array(32009, Some(&[tag_item(tag.as_deref()), native_event_log_client::EventItem::Int32(pd.id),
            native_event_log_client::EventItem::Int32(direction), native_event_log_client::EventItem::Float32(alpha), native_event_log_client::EventItem::Float32(self.start_y),
            native_event_log_client::EventItem::Float32(self.end_y), native_event_log_client::EventItem::StringUtf16(&leash),
            native_event_log_client::EventItem::String(&hint), native_event_log_client::EventItem::String(&position), native_event_log_client::EventItem::String(&frame)])); Ok(())
    }
    fn log_end(&self, pd: &PerDisplay) -> Result<(), CallbackFailure> {
        let tag = stats_tag(self.token.as_ref())?; let direction = lock(&pd.fields).direction;
        let leash = leash_text(pd)?; let hint = hint_text(pd)?; let position = position_text(pd)?; let frame = frame_text(pd);
        native_event_log_client::write_event_array(32010, Some(&[tag_item(tag.as_deref()), native_event_log_client::EventItem::Int32(pd.id),
            native_event_log_client::EventItem::Int32(direction), native_event_log_client::EventItem::Float32(self.end_y), native_event_log_client::EventItem::StringUtf16(&leash),
            native_event_log_client::EventItem::String(&hint), native_event_log_client::EventItem::String(&position), native_event_log_client::EventItem::String(&frame)])); Ok(())
    }
}
fn stats_tag(token: Option<&StatsToken>) -> Result<Option<Vec<u16>>, CallbackFailure> {
    match token { None => Ok(Some("TOKEN_NONE".encode_utf16().collect())), Some(token) => token.tag() }
}
fn tag_item(tag: Option<&[u16]>) -> native_event_log_client::EventItem<'_> { match tag { None => native_event_log_client::EventItem::Null, Some(tag) => native_event_log_client::EventItem::StringUtf16(tag) } }
fn leash_text(pd: &PerDisplay) -> Result<Vec<u16>, CallbackFailure> {
    let leash = pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash()?;
    match leash { None => Ok("null".encode_utf16().collect()), Some(leash) => leash.object_to_string() }
}
fn hint_text(pd: &PerDisplay) -> Result<String, CallbackFailure> {
    Ok(match pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.insets_hint()? {
        None => "null".to_owned(), Some([left,top,right,bottom]) => format!("Insets{{left={left}, top={top}, right={right}, bottom={bottom}}}"),
    })
}
fn position_text(pd: &PerDisplay) -> Result<String, CallbackFailure> {
    Ok(match pd.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_position()? {
        None => "null".to_owned(), Some(point) => format!("Point({}, {})", point.x()?, point.y()?),
    })
}
fn frame_text(pd: &PerDisplay) -> String { let [left,top,right,bottom] = lock(&pd.fields).frame; format!("Rect({left}, {top} - {right}, {bottom})") }
impl AnimationListener<ValueAnimator> for ImeAnimationListener {
    fn start(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> { ImeAnimationListener::start(self) }
    fn cancel(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> { ImeAnimationListener::cancel(self) }
    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> { ImeAnimationListener::end(self) }
}
// API: M:android.animation.Animator#start()
unsafe extern "C" fn retain_animation_root(value: *const c_void) { Arc::increment_strong_count(value.cast::<AnimationRoot>()); }
// API: M:android.animation.Animator#start()
unsafe extern "C" fn release_animation_root(value: *const c_void) { drop(Arc::from_raw(value.cast::<AnimationRoot>())); }
impl OnInsetsChangedListener for PerDisplay {
    fn top_focused_window_changed(&self, _: Option<&Component>, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn insets_changed(&self, state: Option<&InsetsState>) -> Result<(), CallbackFailure> {
        if self.insets.equals(state)? { return Ok(()); }
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.update_visibility(state.is_source_or_default_visible(ID_IME, IME)?)?;
        let new_source = state.peek_source(ID_IME)?;
        let new_frame = new_source.as_ref().map(InsetsSource::frame).transpose()?;
        let new_visible = new_source.as_ref().map(InsetsSource::is_visible).transpose()?.unwrap_or(false);
        let old_source = self.insets.peek_source(ID_IME)?;
        let old_frame = old_source.as_ref().map(InsetsSource::frame).transpose()?;
        self.insets.set(Some(state), true)?;
        if self.showing() && !equal_frames(old_frame.as_ref(), new_frame.as_ref())? && new_visible {
            self.start_animation(self.showing(), true, None)?;
        } Ok(())
    }
    fn insets_control_changed(&self, state: Option<&InsetsState>, controls: Option<&ControlArray>) -> Result<(), CallbackFailure> {
        self.insets_changed(state)?;
        let mut control = None;
        if let Some(controls) = controls { for index in 0..controls.len() {
            let candidate = controls.element(index)?;
            if let Some(candidate) = candidate { if candidate.source_type()? == IME { control = Some(candidate); } }
        } }
        let had = self.control().is_some(); let has = control.is_some();
        if had != has { self.owner()?.processors(|processor| processor.on_ime_control_target_changed(self.id, has).map(|()| 0))?; }
        if let Some(new) = control.as_ref() {
            if self.animation().is_some() {
                let old = if had { self.control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_position()? } else { None };
                let position = new.surface_position()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !position.equals(old.as_ref())? { self.start_animation(self.showing(), true, None)?; }
            } else {
                if !same_leash(self.control().as_ref(), Some(new))? { self.apply_visibility_to_leash(new)?; }
                if !self.showing() { self.owner()?.remove_ime_surface()?; }
            }
        } else if let Some(animation) = self.animation() { animation.cancel()?; }
        let old = self.control();
        if had && !same_control(old.as_ref(), control.as_ref()) {
            old.ok_or_else(native_throwable_sdk::null_pointer_failure)?.release_leash()?;
        }
        let previous = std::mem::replace(&mut lock(&self.fields).control, control); drop(previous); Ok(())
    }
    fn show_insets(&self, types: i32, _: bool, token: Option<&StatsToken>) -> Result<(), CallbackFailure> {
        if types & IME == 0 { Ok(()) } else { self.start_animation(true, false, token) }
    }
    fn hide_insets(&self, types: i32, _: bool, token: Option<&StatsToken>) -> Result<(), CallbackFailure> {
        if types & IME == 0 { Ok(()) } else { self.start_animation(false, false, token) }
    }
}
fn same_control(first: Option<&InsetsSourceControl>, second: Option<&InsetsSourceControl>) -> bool {
    match (first, second) { (None, None) => true, (Some(first), Some(second)) => first.same_object(second), _ => false }
}
fn same_leash(first: Option<&InsetsSourceControl>, second: Option<&InsetsSourceControl>) -> Result<bool, CallbackFailure> {
    if same_control(first, second) { return Ok(true); }
    let (Some(first), Some(second)) = (first, second) else { return Ok(false); };
    let first = first.leash()?; let second = second.leash()?;
    Ok(match (first, second) { (None, None) => true, (Some(first), Some(second)) => first.same_object(&second) || first.is_same_surface(&second)?, _ => false })
}
fn equal_frames(first: Option<&Frame>, second: Option<&Frame>) -> Result<bool, CallbackFailure> {
    match (first, second) { (None, None) => Ok(true), (Some(first), Some(second)) => first.equals(second), _ => Ok(false) }
}
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
    "DisplayImeController original enclosing graph was retired")) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
