// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayContent's asynchronous rotation of non-activity window tokens.

use crate::window_manager::display_area::{ordering_failure, DisplayAreaObject, PendingTransactionLease};
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::root_window_container::RootDisplayChild;
use crate::window_manager::window_state::WindowState;
use crate::window_manager::window_token::{WindowToken, WindowTokenReference};
use crate::window_manager::wms_instance::{resources, WindowManagerService};
use native_framework::native_graphics_matrix_client::Matrix;
use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use native_framework::native_surface_control_client::{SurfaceControl, Transaction, TransactionCommittedListener};
use native_framework::native_view_animation::{AlphaAnimation, Animation};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TRANSIT_CHANGE: i32 = 6;
const TYPE_NAVIGATION_BAR: i32 = 2019;
const ROTATION_ANIMATION_SEAMLESS: i32 = 3;
const WINDOW_FREEZE_TIMEOUT_MS: u64 = 2000;

type Result<T> = std::result::Result<T, CallbackFailure>;
type DrawTransaction = Arc<Mutex<Option<Transaction>>>;

#[derive(Clone, Copy, Eq, PartialEq)]
enum TransitionOp {
    Change,
    ChangeMaySeamless,
    AppSwitch,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Action {
    Fade,
    Seamless,
}

struct Operation {
    token: Arc<WindowToken>,
    action: Action,
    leash: Option<Arc<SurfaceControl>>,
    completion_pending: bool,
    draw_transaction: Option<DrawTransaction>,
}

struct State {
    targets: Vec<Operation>,
    rotator: Option<SeamlessRotator>,
    sync_draw_requested: bool,
    start_transaction_committed: bool,
}

/// Only actual work rooting the enclosed DisplayContent escapes to Handler or
/// SurfaceFlinger. The installed controller retains its display as a weak backedge.
pub(in crate::window_manager) struct AsyncRotationController {
    same: Weak<Self>,
    display: Weak<DisplayContent>,
    handler: Handler,
    timeout_token: CallbackToken,
    original_rotation: i32,
    transition_op: TransitionOp,
    has_screen_rotation_animation: bool,
    uses_blast_sync: bool,
    always_wait_for_start: bool,
    state: Mutex<State>,
}

impl AsyncRotationController {
    pub(in crate::window_manager) fn can_be_async(window_type: i32) -> bool {
        window_type > 99 && !matches!(window_type, 2011 | 2013 | 2040)
    }

    pub(in crate::window_manager) fn new(display: &Arc<DisplayContent>, old: i32, new: i32) -> Result<Arc<Self>> {
        let service = display.window_manager_for_orientation()?;
        let controller = display.transition_controller_for_activity_start()?;
        let policy = display.display_policy_for_window_add()?;
        let rotation = display.display_rotation_for_configuration().map_err(ordering_failure)?;
        let transition_op = if controller.collecting_transition_type_for_launch()? == TRANSIT_CHANGE {
            let mut may_seamless = false;
            if let Some(window) = policy.top_fullscreen_opaque_window() {
                may_seamless = window.attributes.rotation_animation.load(Ordering::Relaxed) == ROTATION_ANIMATION_SEAMLESS
                    && window.activity_record()?.map(|activity| activity.task_for_info()).transpose()
                        .map_err(ordering_failure)?.flatten().is_some()
                    && rotation.can_rotate_seamlessly(old, new);
            }
            if may_seamless { TransitionOp::ChangeMaySeamless } else { TransitionOp::Change }
        } else {
            TransitionOp::AppSwitch
        };
        let has_screen_rotation_animation = display.has_rotation_animation_for_transition()
            || transition_op == TransitionOp::Change;
        let uses_blast_sync = controller.uses_blast_sync();
        let always_wait_for_start = uses_blast_sync && controller.is_collecting_container(display.as_ref())?;

        let mut targets: Vec<Operation> = Vec::new();
        display.for_all_windows_top_to_bottom(&mut |entry| {
            let window = entry.retained_window_reference();
            if !window.has_surface() { return Ok(false); }
            let Some(token) = window.token.as_non_activity() else { return Ok(false); };
            // IME, wallpaper and the notification shade stay in the display sync.
            if !Self::can_be_async(token.window_type()?) {
                return Ok(false);
            }
            let seamless = if window.window_type() == TYPE_NAVIGATION_BAR {
                policy.navigation_bar_can_move() || transition_op == TransitionOp::ChangeMaySeamless
            } else {
                transition_op == TransitionOp::ChangeMaySeamless || window.force_seamlessly_rotate()
            };
            let operation = Operation { token: token.clone(),
                action: if seamless { Action::Seamless } else { Action::Fade },
                leash: None, completion_pending: false, draw_transaction: None };
            if let Some(existing) = targets.iter_mut().find(|entry| Arc::ptr_eq(&entry.token, token)) {
                *existing = operation;
            } else {
                let hash = token.animation_identity_hash();
                let index = targets.partition_point(|entry| entry.token.animation_identity_hash() <= hash);
                targets.insert(index, operation);
            }
            Ok(false)
        })?;

        let owner = Arc::new_cyclic(|same| Self {
            same: same.clone(), display: Arc::downgrade(display), handler: service.handler_for_display_rotation(),
            timeout_token: CallbackToken::new(), original_rotation: old, transition_op,
            has_screen_rotation_animation, uses_blast_sync, always_wait_for_start,
            state: Mutex::new(State { targets, rotator: None, sync_draw_requested: false,
                start_transaction_committed: false }),
        });
        if controller.is_collecting_container(display.as_ref())? { owner.keep_appearance()?; }
        Ok(owner)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn display(&self) -> Result<Arc<DisplayContent>> {
        self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn target_tokens(&self) -> Vec<Arc<WindowToken>> {
        self.state().targets.iter().rev().map(|operation| operation.token.clone()).collect()
    }

    pub(in crate::window_manager) fn has_targets(&self) -> bool { !self.state().targets.is_empty() }

    fn may_draw_before_start(&self, action: Action) -> bool {
        !self.always_wait_for_start && action != Action::Seamless
    }

    fn keep_appearance(&self) -> Result<()> {
        let windows = self.state().targets.iter().rev()
            .filter(|operation| !self.may_draw_before_start(operation.action))
            .map(|operation| operation.token.clone()).collect::<Vec<_>>();
        for token in windows {
            for child in token.animation_children()?.into_iter().rev() {
                let child = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                child.retained_window_reference().apply_with_next_draw(Arc::new(|_| Ok(())))?;
            }
        }
        self.state().sync_draw_requested = true;
        Ok(())
    }

    pub(in crate::window_manager) fn start(&self) -> Result<()> {
        for token in self.target_tokens() {
            let Some(action) = self.action_for(&token) else { continue; };
            let leash = match action {
                Action::Seamless => token.surface_control(),
                Action::Fade => self.fade(&token, false)?,
            };
            if let Some(operation) = self.state().targets.iter_mut()
                .find(|operation| Arc::ptr_eq(&operation.token, &token)) {
                operation.leash = leash;
            }
        }
        if self.has_screen_rotation_animation { self.schedule_timeout()?; }
        Ok(())
    }

    fn action_for(&self, token: &Arc<WindowToken>) -> Option<Action> {
        self.state().targets.iter().find(|operation| Arc::ptr_eq(&operation.token, token))
            .map(|operation| operation.action)
    }

    fn fade(&self, token: &Arc<WindowToken>, show: bool) -> Result<Option<Arc<SurfaceControl>>> {
        let animation = if !show && self.has_screen_rotation_animation {
            // CHANGE sets its final hide alpha in the transaction that shows the screenshot.
            let alpha = if self.transition_op == TransitionOp::Change { 1.0 } else { 0.0 };
            Some(Arc::new(AlphaAnimation::new(alpha, alpha).into_animation()))
        } else {
            let id = match (show, self.has_screen_rotation_animation) {
                (false, _) => resources::FADE_OUT,
                (true, true) => resources::SCREEN_ROTATE_0_ENTER,
                (true, false) => resources::FADE_IN,
            };
            self.load_animation(id)?
        };
        if let Some(animation) = animation { token.start_token_fade(animation, show, None) }
        else { Ok(None) }
    }

    fn load_animation(&self, resource: u32) -> Result<Option<Arc<Animation>>> {
        let context = self.display()?.window_manager_for_orientation()?
            .context_for_display_content().map_err(CallbackFailure::new)?;
        native_framework::native_transition_animation::TransitionAnimation::load_animation_from_context(
            &context, resource as i32)
    }

    pub(in crate::window_manager) fn is_target_token(&self, token: Option<&WindowTokenReference>) -> Result<bool> {
        Ok(token.and_then(WindowTokenReference::as_non_activity)
            .is_some_and(|token| self.action_for(token).is_some()))
    }

    pub(in crate::window_manager) fn owns_token(&self, token: &WindowToken) -> bool {
        self.state().targets.iter().any(|operation| std::ptr::eq(operation.token.as_ref(), token))
    }

    pub(in crate::window_manager) fn is_async(&self, window: &WindowState) -> bool {
        window.token.upgrade().as_ref().and_then(WindowTokenReference::as_non_activity)
            .is_some_and(|token| self.action_for(token).is_some())
    }

    pub(in crate::window_manager) fn should_freeze_insets_position(&self, window: &WindowState) -> Result<bool> {
        let committed = self.state().start_transaction_committed;
        Ok(self.uses_blast_sync && !committed && self.is_async(window))
    }

    pub(in crate::window_manager) fn draw_transaction(&self, token: &WindowTokenReference) -> Result<Option<DrawTransaction>> {
        let Some(token) = token.as_non_activity() else { return Ok(None); };
        Ok(self.state().targets.iter_mut().find(|operation| Arc::ptr_eq(&operation.token, token))
            .map(|operation| operation.draw_transaction.get_or_insert_with(new_draw_transaction).clone()))
    }

    pub(in crate::window_manager) fn handle_finish_drawing(&self, window: &WindowState,
        post_draw: Option<&Arc<Mutex<Transaction>>>) -> Result<bool> {
        let Some(token) = window.token.upgrade() else { return Ok(false); };
        let Some(non_activity) = token.as_non_activity() else { return Ok(false); };
        let retained = {
            let mut state = self.state();
            let sync_draw_requested = state.sync_draw_requested;
            let Some(operation) = state.targets.iter_mut().find(|entry| Arc::ptr_eq(&entry.token, non_activity))
                else { return Ok(false); };
            if post_draw.is_some() && sync_draw_requested && !self.may_draw_before_start(operation.action) {
                Some(operation.draw_transaction.get_or_insert_with(new_draw_transaction).clone())
            } else { None }
        };
        if let (Some(owner), Some(post_draw)) = (&retained, post_draw) {
            // Native finishDrawing can keep the same post-draw wrapper through
            // callback return. Consume its operations and keep our own transaction.
            let mut draw = PendingTransactionLease::new(owner.clone()).map_err(ordering_failure)?;
            draw.transaction().merge(&mut post_draw.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
        self.display()?.finish_async_rotation_for_token(&token)?;
        Ok(retained.is_some())
    }

    fn finish_operation(&self, token: &Arc<WindowToken>) -> Result<()> {
        let removed = {
            let mut state = self.state();
            state.targets.iter().position(|entry| Arc::ptr_eq(&entry.token, token))
                .map(|index| state.targets.remove(index))
        };
        let Some(operation) = removed else { return Ok(()); };
        if let Some(draw) = operation.draw_transaction {
            let mut draw = PendingTransactionLease::new(draw).map_err(ordering_failure)?;
            PendingTransactionLease::new(token.sync_transaction_for_window()?).map_err(ordering_failure)?
                .transaction().merge(draw.transaction());
        }
        if operation.action == Action::Fade && operation.leash.is_some() {
            self.fade(token, true)?;
        } else if operation.action == Action::Seamless {
            if let Some(leash) = operation.leash.filter(|leash| leash.is_valid()) {
                if self.state().rotator.is_some() {
                    let mut sync = PendingTransactionLease::new(token.sync_transaction_for_window()?)
                        .map_err(ordering_failure)?;
                    SeamlessRotator::reset(sync.transaction(), &leash)?;
                }
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn complete_rotation(&self, token: &WindowTokenReference) -> Result<bool> {
        let Some(token) = token.as_non_activity() else { return Ok(false); };
        let action = {
            let mut state = self.state();
            let committed = state.start_transaction_committed;
            let Some(operation) = state.targets.iter_mut().find(|entry| Arc::ptr_eq(&entry.token, token))
                else { return Ok(false); };
            if !committed { operation.completion_pending = true; return Ok(false); }
            operation.action
        };
        if self.transition_op == TransitionOp::AppSwitch && action == Action::Fade
            && self.display()?.transition_controller_for_activity_start()?.in_transition() {
            return Ok(false);
        }
        self.finish_operation(token)?;
        let empty = self.state().targets.is_empty();
        if empty { self.handler.remove_callbacks(self.timeout_token, None); }
        Ok(empty)
    }

    pub(in crate::window_manager) fn complete_all(&self) -> Result<()> {
        self.handler.remove_callbacks(self.timeout_token, None);
        let mut result = Ok(());
        for token in self.target_tokens() {
            result = result.and(self.finish_operation(&token));
        }
        result
    }

    pub(in crate::window_manager) fn update_target_windows(&self) -> Result<()> {
        let tokens = {
            let state = self.state();
            if !state.start_transaction_committed { return Ok(()); }
            state.targets.iter().rev().filter(|entry| !entry.completion_pending && entry.action != Action::Seamless)
                .map(|entry| entry.token.clone()).collect::<Vec<_>>()
        };
        for token in tokens {
            let mut ready = true;
            for child in token.animation_children()?.into_iter().rev() {
                let child = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .retained_window_reference();
                if !child.is_drawn() && child.window_animator()?.get_shown()? { ready = false; break; }
            }
            if ready { self.display()?.finish_async_rotation_for_token(&WindowTokenReference::Token(token))?; }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn setup_start_transaction(&self, transaction: &mut Transaction) -> Result<()> {
        let display = self.display()?;
        {
            let mut state = self.state();
            if state.start_transaction_committed { return Ok(()); }
            for index in (0..state.targets.len()).rev() {
                let operation = &state.targets[index];
                let Some(leash) = operation.leash.clone().filter(|leash| leash.is_valid()) else { continue; };
                if self.has_screen_rotation_animation && operation.action == Action::Fade {
                    transaction.set_alpha(&leash, 0.0)?;
                } else {
                    if state.rotator.is_none() {
                        let info = display.display_info_for_policy().map_err(ordering_failure)?;
                        state.rotator = Some(SeamlessRotator::new(self.original_rotation, &info)?);
                    }
                    state.rotator.as_ref().expect("initialized rotation matrix").apply(transaction, &leash)?;
                }
            }
        }
        transaction.add_transaction_committed_listener(self.work()?)
    }

    pub(in crate::window_manager) fn on_transition_finished(&self) -> Result<()> {
        if self.transition_op == TransitionOp::Change { return Ok(()); }
        let display = self.display()?;
        for token in self.target_tokens() {
            let mut finished = !token.is_visible();
            if !finished {
                for child in token.animation_children()?.into_iter().rev() {
                    let window = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .retained_window_reference();
                    if window.is_draw_finished_for_wallpaper() { finished = true; break; }
                }
            }
            if finished { display.finish_async_rotation_for_token(&WindowTokenReference::Token(token))?; }
        }
        if !self.state().targets.is_empty() { self.schedule_timeout()?; }
        Ok(())
    }

    pub(in crate::window_manager) fn dump(&self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<()> {
        use crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str;
        let mode = match self.transition_op {
            TransitionOp::Change => "CHANGE",
            TransitionOp::ChangeMaySeamless => "CHANGE_MAY_SEAMLESS",
            TransitionOp::AppSwitch => "APP_SWITCH",
        };
        let (committed, requested, targets) = {
            let state = self.state();
            let targets = state.targets.iter().rev().map(|entry| {
                (entry.token.clone(), entry.action, entry.leash.as_ref().is_some_and(|leash| leash.is_valid()),
                    entry.completion_pending, entry.draw_transaction.is_some())
            }).collect::<Vec<_>>();
            (state.start_transaction_committed, state.sync_draw_requested, targets)
        };
        line_prefix_str(writer, prefix, &format!("AsyncRotationController mode={mode} oldRotation={} startCommitted={committed} syncDrawRequested={requested}",
            self.original_rotation))?;
        let mut indent = prefix.to_vec();
        indent.extend([32, 32]);
        for (token, action, leash, pending, transaction) in targets {
            let action = match action { Action::Fade => "FADE", Action::Seamless => "SEAMLESS" };
            line_prefix_str(writer, &indent, &format!("type={} token={:x} action={action} leash={leash} pending={pending} drawTransaction={transaction}",
                token.window_type()?, token.animation_identity_hash() as u32))?;
        }
        Ok(())
    }

    fn start_transaction_committed(&self, display: &DisplayContent) -> Result<()> {
        let pending = {
            let mut state = self.state();
            state.start_transaction_committed = true;
            state.targets.iter().rev().filter(|entry| entry.completion_pending)
                .map(|entry| entry.token.clone()).collect::<Vec<_>>()
        };
        for token in pending {
            display.finish_async_rotation_for_token(&WindowTokenReference::Token(token))?;
        }
        Ok(())
    }

    fn work(&self) -> Result<Arc<RotationWork>> {
        let display = self.display()?;
        let service = display.window_manager_for_orientation()?;
        Ok(Arc::new(RotationWork { owner: self.same.clone(), handler: self.handler.clone(), display, service }))
    }

    fn schedule_timeout(&self) -> Result<()> {
        self.work()?.post(Work::Timeout, WINDOW_FREEZE_TIMEOUT_MS, Some(self.timeout_token))
    }
}

fn new_draw_transaction() -> DrawTransaction { Arc::new(Mutex::new(Some(Transaction::new()))) }

#[derive(Clone, Copy)]
enum Work { StartCommitted, Timeout }

struct RotationWork {
    owner: Weak<AsyncRotationController>,
    handler: Handler,
    display: Arc<DisplayContent>,
    service: Arc<WindowManagerService>,
}

impl RotationWork {
    fn post(self: &Arc<Self>, event: Work, delay: u64, token: Option<CallbackToken>) -> Result<()> {
        let queue = self.handler.typed(self.clone());
        match queue.send_delayed(event, delay, MessageOptions { callback_token: token, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn dispatch_work(&self, event: Work) -> Result<()> {
        self.service.global_lock_for_animator()?.with_lock(|| {
            let Some(owner) = self.owner.upgrade() else { return Ok(()); };
            if !self.display.async_rotation_controller_for_drawing()?.as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &owner)) { return Ok(()); }
            match event {
                Work::StartCommitted => owner.start_transaction_committed(&self.display),
                Work::Timeout => {
                    native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                        "WindowManager", "Async rotation timeout");
                    owner.state().start_transaction_committed = true;
                    self.display.finish_async_rotation_if_possible()?;
                    self.service.perform_surface_placement_locked()
                }
            }
        })
    }
}

impl TypedEventDispatcher<Work> for RotationWork {
    fn dispatch(&self, event: Work) {
        self.dispatch_work(event).expect("AsyncRotationController Handler callback failed");
    }

    fn try_dispatch(&self, event: Work) -> Result<()> { self.dispatch_work(event) }
}

// SurfaceFlinger invokes a native listener; its original Executor dispatches to WMS mH.
impl TransactionCommittedListener for RotationWork {
    unsafe fn on_transaction_committed(&self) -> Result<()> {
        if let Some(owner) = self.owner.upgrade() { owner.work()?.post(Work::StartCommitted, 0, None)?; }
        Ok(())
    }

    fn source_roots(&self) -> Result<Vec<native_framework::native_application_abi::SourceLease>> {
        Ok(Vec::new())
    }
}

// CoordinateTransforms: old logical -> physical -> new logical. SurfaceControl's
// Matrix overload applies both the linear part and the translated origin.
struct SeamlessRotator { values: [f32; 9] }

impl SeamlessRotator {
    fn new(old: i32, info: &native_framework::native_display_info::DisplayInfo) -> Result<Self> {
        let new = info.rotation;
        let (width, height) = if matches!(new, 1 | 3) { (info.logical_height, info.logical_width) }
            else { (info.logical_width, info.logical_height) };
        let old_transform = Self::physical_to_logical(old, width as f32, height as f32)?;
        let new_transform = Self::physical_to_logical(new, width as f32, height as f32)?;
        let mut transform = Matrix::new();
        if !old_transform.invert(&mut transform) {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        transform.post_concat(&new_transform);
        let mut values = [0.0; 9];
        transform.get_values(&mut values);
        Ok(Self { values })
    }

    fn physical_to_logical(rotation: i32, width: f32, height: f32) -> Result<Matrix> {
        let mut matrix = Matrix::new();
        let (degrees, x, y) = match rotation {
            0 => return Ok(matrix),
            1 => (270.0, 0.0, width),
            2 => (180.0, width, height),
            3 => (90.0, height, 0.0),
            _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Unknown rotation: {rotation}").encode_utf16().collect::<Vec<_>>()))),
        };
        matrix.set_rotate_origin(degrees);
        matrix.post_translate(x, y);
        Ok(matrix)
    }

    fn apply(&self, transaction: &mut Transaction, leash: &SurfaceControl) -> Result<()> {
        let [xx, xy, x, yx, yy, y, ..] = self.values;
        transaction.set_matrix(leash, xx, yx, xy, yy)?;
        transaction.set_position(leash, x, y)?;
        Ok(())
    }

    fn reset(transaction: &mut Transaction, leash: &SurfaceControl) -> Result<()> {
        transaction.set_matrix(leash, 1.0, 0.0, 0.0, 1.0)?;
        transaction.set_position(leash, 0.0, 0.0)?;
        Ok(())
    }
}
