// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Per-display InsetsPolicy's constructor and initial control-target identities.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::display_policy::DisplayPolicy;
use crate::window_manager::insets_state_controller::{InsetsStateController, InsetsControlTarget};
use crate::window_manager::wms_instance::resources;
use crate::window_manager::window_state::WindowStateReference;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_insets_source_client::ID_IME;
use native_framework::InsetsState;
use native_framework::native_window_manager_layout_params::WindowAttributes;
use std::sync::atomic::Ordering;
use std::error::Error;
use std::io;
use std::sync::{Arc, Mutex, Weak};

type AnyError = Box<dyn Error + Send + Sync>;

const WINDOW_STATUS_BAR: i32 = 1;
const WINDOW_NAVIGATION_BAR: i32 = 2;
const WINDOW_STATE_SHOWING: i32 = 0;

/// This is the actual anonymous InsetsControlTarget object retained by the
/// Policy. Its later notify callback must perform the original leash alpha
/// changes; no callback is registered at construction time.
#[allow(dead_code)]
struct DummyControlTarget {
    policy: Weak<InsetsPolicy>,
}

impl InsetsControlTarget for DummyControlTarget {
    fn identity(&self) -> usize { self as *const Self as usize }
    fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> {
        let policy = self.policy.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = policy.controller()?;
        let Some(controls) = controller.get_controls_for_dispatch(self)? else { return Ok(()); };
        let mut has_leash = false;
        for index in 0..controls.len() {
            let control = unsafe { controls.get(index) }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if policy.is_transient(control.source_type()) { continue; }
            if let Some(leash) = control.leash() {
                has_leash = true;
                let display = policy.display()?;
                let mut transaction = display.lease_policy_pending_transaction()
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                transaction.transaction().set_alpha(&leash, if control.source_type() & !8 != 0 { 1.0 } else { 0.0 })?;
            }
        }
        if has_leash { policy.display()?.service_for_window()?.schedule_animation_locked()?; }
        Ok(())
    }
}

#[allow(dead_code)]
struct BarWindow {
    id: i32,
    state: i32,
}

/// The original per-display policy object; no system-bar authority is copied
/// from DisplayPolicy or InsetsStateController into a second owner.
#[allow(dead_code)]
pub(in crate::window_manager) struct InsetsPolicy {
    state_controller: Mutex<Option<Arc<InsetsStateController>>>,
    display: Mutex<Option<Weak<DisplayContent>>>,
    display_policy: Mutex<Option<Arc<DisplayPolicy>>>,
    dummy_control_target: Arc<DummyControlTarget>,
    // The last control window can outlive its removal from the window tree.
    focused_window: Mutex<Option<WindowStateReference>>,
    status_bar: Mutex<BarWindow>,
    navigation_bar: Mutex<BarWindow>,
    showing_transient_types: Mutex<i32>,
    animating_shown: Mutex<bool>,
    hide_nav_bar_for_keyboard: Mutex<Option<bool>>,
    tmp_float9: Mutex<[f32; 9]>,
}

impl InsetsPolicy {
    fn controller(&self) -> Result<Arc<InsetsStateController>, CallbackFailure> {
        self.state_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn display(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn policy(&self) -> Result<Arc<DisplayPolicy>, CallbackFailure> {
        self.display_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn is_transient(&self, types: i32) -> bool {
        *self.showing_transient_types.lock().unwrap_or_else(std::sync::PoisonError::into_inner) & types != 0
    }
    pub(in crate::window_manager) fn has_hidden_sources(&self, types: i32) -> Result<bool, CallbackFailure> {
        let state = self.controller()?.raw_state();
        let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
        for index in (0..count).rev() {
            let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
            if source.source_type() & types == 0 { continue; }
            let frame = unsafe { native_framework::native_insets_source::source_frame(source.as_handle()) };
            if frame[0] < frame[2] && frame[1] < frame[3]
                && !unsafe { native_framework::native_insets_source::source_is_visible(source.as_handle()) } {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(in crate::window_manager) fn forces_showing_navigation_bars(&self, window: Option<&WindowStateReference>)
        -> Result<bool, CallbackFailure> {
        if !self.policy()?.force_show_navigation_bar_enabled() { return Ok(false); }
        match window { Some(window) => Ok(window.activity_type_for_policy()? == 1), None => Ok(false) }
    }
    pub(in crate::window_manager) fn remote_controls_system_bars(&self, window: Option<&WindowStateReference>)
        -> Result<bool, CallbackFailure> {
        let Some(window) = window else { return Ok(false); };
        if !self.policy()?.remote_insets_controller_controls_system_bars() { return Ok(false); }
        if self.display()?.remote_insets_control_target().is_none() { return Ok(false); }
        Ok((1..=99).contains(&window.attributes.window_type.load(Ordering::Relaxed)))
    }
    fn remote_target_for_window(&self, window: &WindowStateReference)
        -> Result<Arc<dyn InsetsControlTarget>, CallbackFailure> {
        let remote = self.display()?.remote_insets_control_target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = window.token.as_activity_record()
            .map(|activity| activity.activity_component_reference_for_insets()).transpose()?;
        remote.top_focused_window_changed(component.as_ref(), window.requested_visible_types())?;
        Ok(remote.as_control_target())
    }
    fn can_be_top_fullscreen_opaque_window(window: Option<&WindowStateReference>) -> Result<bool, CallbackFailure> {
        let Some(window) = window else { return Ok(false); };
        if !(1..=99).contains(&window.attributes.window_type.load(Ordering::Relaxed))
            || !window.attributes.is_fullscreen()
            || *window.attributes.alpha.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == 0.0 {
            return Ok(false);
        }
        let mode = window.windowing_mode_for_policy()?;
        Ok(mode == 0 || mode == 1)
    }
    fn same_window(first: Option<&WindowStateReference>, second: Option<&WindowStateReference>) -> bool {
        match (first, second) {
            (None, None) => true,
            (Some(first), Some(second)) => Arc::ptr_eq(&first.window, &second.window),
            _ => false,
        }
    }
    fn window_target(window: Option<WindowStateReference>) -> Option<Arc<dyn InsetsControlTarget>> {
        window.map(|window| window.window as Arc<dyn InsetsControlTarget>)
    }
    fn status_control_target(&self, window: Option<WindowStateReference>, fake: bool)
        -> Result<Option<Arc<dyn InsetsControlTarget>>, CallbackFailure> {
        if !fake && self.is_transient(1) { return Ok(Some(self.dummy_control_target.clone())); }
        let policy = self.policy()?;
        let shade = policy.notification_shade();
        if Self::same_window(window.as_ref(), shade.as_ref()) { return Ok(Self::window_target(window)); }
        if self.remote_controls_system_bars(window.as_ref())? {
            return Ok(Some(self.remote_target_for_window(window.as_ref().expect("remote requires a window"))?));
        }
        if policy.are_system_bars_forced_shown() { return Ok(None); }
        let force_transient = policy.status_bar_window().map_or(false, |window|
            window.attributes.private_flags.load(Ordering::Relaxed) & (1 << 11) != 0);
        if force_transient && !fake { return Ok(Some(self.dummy_control_target.clone())); }
        if !Self::can_be_top_fullscreen_opaque_window(window.as_ref())?
            && policy.top_app_hides_system_bar(1)
            && match shade.as_ref() { None => true, Some(shade) => !shade.can_receive_keys(false)? } {
            return Ok(Self::window_target(policy.top_fullscreen_opaque_window()));
        }
        Ok(Self::window_target(window))
    }
    fn nav_control_target(&self, window: Option<WindowStateReference>, fake: bool)
        -> Result<Option<Arc<dyn InsetsControlTarget>>, CallbackFailure> {
        let display = self.display()?;
        if let Some(ime) = display.input_method_window_for_insets() {
            if ime.is_visible() {
                let hide = *self.hide_nav_bar_for_keyboard.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !hide.ok_or_else(native_throwable_sdk::null_pointer_failure)? { return Ok(None); }
            }
        }
        if !fake && self.is_transient(2) { return Ok(Some(self.dummy_control_target.clone())); }
        let policy = self.policy()?;
        let shade = policy.notification_shade();
        if Self::same_window(window.as_ref(), shade.as_ref()) { return Ok(Self::window_target(window)); }
        if let Some(window) = window.as_ref() {
            if window.controllable_inset_provider_for_policy().map_or(false, |provider| provider.source().source_type() == 2) {
                return Ok(Self::window_target(Some(window.clone())));
            }
        }
        if self.forces_showing_navigation_bars(window.as_ref())? { return Ok(None); }
        if self.remote_controls_system_bars(window.as_ref())? {
            return Ok(Some(self.remote_target_for_window(window.as_ref().expect("remote requires a window"))?));
        }
        if policy.are_system_bars_forced_shown() { return Ok(None); }
        let force_transient = shade.as_ref().map_or(false, |window|
            window.attributes.private_flags.load(Ordering::Relaxed) & (1 << 23) != 0);
        if force_transient && !fake { return Ok(Some(self.dummy_control_target.clone())); }
        if !Self::can_be_top_fullscreen_opaque_window(window.as_ref())?
            && policy.top_app_hides_system_bar(2)
            && match shade.as_ref() { None => true, Some(shade) => !shade.can_receive_keys(false)? } {
            return Ok(Self::window_target(policy.top_fullscreen_opaque_window()));
        }
        Ok(Self::window_target(window))
    }
    pub(in crate::window_manager) fn update_bar_control_target(&self, window: Option<WindowStateReference>)
        -> Result<(), CallbackFailure> {
        let previous = self.focused_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !Self::same_window(previous.as_ref(), window.as_ref()) { self.abort_transient()?; }
        let retired = std::mem::replace(&mut *self.focused_window.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), window.clone());
        drop(retired);
        let status = self.status_control_target(window.clone(), false)?;
        let navigation = self.nav_control_target(window.clone(), false)?;
        let policy = self.policy()?;
        let shade = policy.notification_shade();
        let top = policy.top_fullscreen_opaque_window();
        let fake_status = if status.as_ref().map_or(false, |target| target.identity() == self.dummy_control_target.identity()) {
            self.status_control_target(window.clone(), true)?
        } else if status.as_ref().map(|target| target.identity()) == shade.as_ref().map(|window| Arc::as_ptr(&window.window) as usize) {
            self.status_control_target(top.clone(), true)?
        } else { None };
        let fake_navigation = if navigation.as_ref().map_or(false, |target| target.identity() == self.dummy_control_target.identity()) {
            self.nav_control_target(window, true)?
        } else if navigation.as_ref().map(|target| target.identity()) == shade.as_ref().map(|window| Arc::as_ptr(&window.window) as usize) {
            self.nav_control_target(top, true)?
        } else { None };
        self.controller()?.on_bar_control_target_changed(status.clone(), fake_status, navigation.clone(), fake_navigation)?;
        self.update_bar_visibility(&self.status_bar, status.as_deref(), 1)?;
        self.update_bar_visibility(&self.navigation_bar, navigation.as_deref(), 2)
    }
    fn update_bar_visibility(&self, bar: &Mutex<BarWindow>, target: Option<&dyn InsetsControlTarget>, types: i32)
        -> Result<(), CallbackFailure> {
        let visible = match target { Some(target) => target.is_requested_visible(types)?, None => true };
        let state = if visible { 0 } else { 2 };
        let id = {
            let mut bar = bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if bar.state == state { return Ok(()); }
            bar.state = state;
            bar.id
        };
        if let Some(service) = self.policy()?.status_bar_manager_internal() {
            service.set_window_state(self.display()?.display_id_for_root(), id, state)?;
        }
        Ok(())
    }
    fn abort_transient(&self) -> Result<(), CallbackFailure> {
        if *self.showing_transient_types.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == 0 { return Ok(()); }
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "InsetsPolicy active transient-bar abort/TaskSystemBars notification is not paired")))
    }
    pub(in crate::window_manager) fn on_insets_modified(&self, caller: &dyn InsetsControlTarget) -> Result<(), CallbackFailure> {
        self.controller()?.on_insets_modified(caller)?;
        if *self.showing_transient_types.lock().unwrap_or_else(std::sync::PoisonError::into_inner) != 0 {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "InsetsPolicy checkAbortTransient active types receiver is not paired")));
        }
        let focused = self.focused_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        self.update_bar_control_target(focused)
    }
    /// Original policy filtering before adjustInsetsForWindow. Source copies are
    /// made only at the original identity-dependent mutation points.
    pub(in crate::window_manager) fn enforce_insets_policy_for_target(&self, attributes: &WindowAttributes,
        windowing_mode: i32, is_always_on_top: bool, original: Arc<Mutex<InsetsState>>)
        -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        let mut state = Arc::clone(&original);
        if attributes.window_type.load(Ordering::Relaxed) == 2011 {
            state = Self::copy_state(&state);
            state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove_source(ID_IME);
        } else {
            let providers = attributes.provided_insets.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(providers) = providers {
                // Enhanced-for retains the original array once; elements remain live.
                let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                for index in 0..count {
                    let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                    let provider = provider.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
                        &"Attempt to invoke virtual method 'int android.view.InsetsFrameProvider.getType()' on a null object reference"
                            .to_utf16_vec())))?;
                    // API 34 systemBars also contains SYSTEM_OVERLAYS (bit 9).
                    if provider.source_type() & (1 | 2 | 4 | 512) == 0 { continue; }
                    if Arc::ptr_eq(&state, &original) { state = Self::copy_state(&state); }
                    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove_source(provider.id());
                }
            }
        }
        if !attributes.is_fullscreen() || attributes.fit_insets_types.load(Ordering::Relaxed) != 0 {
            if Arc::ptr_eq(&state, &original) { state = Self::copy_state(&original); }
            let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
            for index in (0..count).rev() {
                let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
                if source.source_type() == 4 {
                    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove_source_at(index);
                }
            }
        }
        let controller = self.state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window_type = attributes.window_type.load(Ordering::Relaxed);
        let count = controller.source_provider_count();
        for index in (0..count).rev() {
            let provider = controller.source_provider_at(index);
            if provider.overrides_frame(window_type) {
                if Arc::ptr_eq(&state, &original) { state = Self::copy_state(&state); }
                let source = provider.source().copy();
                let frame = provider.overridden_frame(window_type)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                source.set_frame(frame.left, frame.top, frame.right, frame.bottom);
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(source);
            }
        }
        if matches!(windowing_mode, 2 | 5) || windowing_mode == 6 && is_always_on_top {
            let types = 4 | if windowing_mode != 2 { 8 } else { 0 };
            let mut result = InsetsState::new();
            result.set_for_types(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner), types);
            state = Arc::new(Mutex::new(result));
        }
        Ok(state)
    }

    /// Original adjustInsetsForWindow. Arc identity here corresponds to Java
    /// object identity: shallow copies preserve sources until a source is changed.
    pub(in crate::window_manager) fn adjust_insets_for_window(&self, target: &WindowStateReference,
        original: Arc<Mutex<InsetsState>>, includes_transient: bool)
        -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        let state = if includes_transient { Arc::clone(&original) }
            else { self.adjust_visibility_for_transient_types(Arc::clone(&original)) };
        let copy = Arc::ptr_eq(&state, &original);
        let state = self.adjust_visibility_for_ime(target, state, copy)?;
        let copy = Arc::ptr_eq(&state, &original);
        self.adjust_insets_for_rounded_corners(target, state, copy)
    }

    fn copy_state(original: &Arc<Mutex<InsetsState>>) -> Arc<Mutex<InsetsState>> {
        let copy = InsetsState::copy_of(&original.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), false);
        Arc::new(Mutex::new(copy))
    }

    pub(in crate::window_manager) fn get_insets_for_window_metrics(&self,
        token: Option<&crate::window_manager::window_token::WindowTokenReference>, output: &mut InsetsState)
        -> Result<(), CallbackFailure> {
        let fixed = token.map(|token| token.fixed_rotation_transform_insets_state()).transpose()?.flatten();
        let state = match fixed { Some(state) => state, None => self.controller()?.raw_state() };
        output.set(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner), true);
        for index in (0..output.source_size()).rev() {
            let source = output.source_at(index);
            if self.is_transient(source.source_type()) {
                unsafe { native_framework::native_insets_source::source_set_visible(source.as_handle(), false) };
            }
        }
        if let Some(token) = token {
            let task = token.as_activity_record().map(|activity| activity.task_for_info()).transpose()
                .map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
            if let Some(task) = task {
                let mode = task.configuration_pair().map_err(crate::window_manager::display_area::ordering_failure)?
                    .0.window.windowing_mode;
                if !matches!(mode, 2 | 5) { output.set_rounded_corner_frame(task.bounds_for_metrics()?); }
            }
            if token.has_size_compat_bounds() { output.scale(1.0 / token.compat_scale_for_window()?)?; }
        }
        Ok(())
    }

    fn adjust_visibility_for_transient_types(&self, original: Arc<Mutex<InsetsState>>)
        -> Arc<Mutex<InsetsState>> {
        let mut state = Arc::clone(&original);
        let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
        for index in (0..count).rev() {
            let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
            let transient = *self.showing_transient_types.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) & source.source_type() != 0;
            if transient && unsafe { native_framework::native_insets_source::source_is_visible(source.as_handle()) } {
                if Arc::ptr_eq(&state, &original) { state = Self::copy_state(&original); }
                let replacement = source.copy();
                unsafe { native_framework::native_insets_source::source_set_visible(replacement.as_handle(), false) };
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(replacement);
            }
        }
        state
    }

    fn adjust_visibility_for_ime(&self, target: &WindowStateReference,
        original: Arc<Mutex<InsetsState>>, copy_state: bool)
        -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        if target.is_im_window() {
            let mut state = Arc::clone(&original);
            let nav_visible = !self.hide_nav_bar_for_keyboard.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .expect("the actual InsetsPolicy constructor completed before publication");
            let count = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
            for index in (0..count).rev() {
                let source = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
                if source.source_type() != 2
                    || unsafe { native_framework::native_insets_source::source_is_visible(source.as_handle()) } == nav_visible {
                    continue;
                }
                if Arc::ptr_eq(&state, &original) && copy_state { state = Self::copy_state(&original); }
                let nav = source.copy();
                unsafe { native_framework::native_insets_source::source_set_visible(nav.as_handle(), nav_visible) };
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(nav);
            }
            return Ok(state);
        }
        if target.token.as_activity_record().map_or(false, |activity| activity.ime_insets_frozen_until_start_input()) {
            let ime = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .peek_source(ID_IME).cloned();
            if let Some(ime) = ime {
                let visible = target.is_requested_visible(8)?;
                let state = if copy_state { Self::copy_state(&original) } else { Arc::clone(&original) };
                let replacement = ime.copy();
                unsafe { native_framework::native_insets_source::source_set_visible(replacement.as_handle(), visible) };
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(replacement);
                return Ok(state);
            }
        }
        Ok(original)
    }

    fn adjust_insets_for_rounded_corners(&self, target: &WindowStateReference,
        original: Arc<Mutex<InsetsState>>, copy_state: bool)
        -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        let task = target.token.as_activity_record()
            .map(|activity| activity.task_for_info()).transpose()
            .map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        if let Some(task) = task {
            let mode = task.configuration_pair().map_err(crate::window_manager::display_area::ordering_failure)?
                .0.window.windowing_mode;
            if !matches!(mode, 2 | 5) {
                let state = if copy_state { Self::copy_state(&original) } else { Arc::clone(&original) };
                let bounds = task.bounds_for_metrics()?;
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_rounded_corner_frame(bounds);
                return Ok(state);
            }
        }
        Ok(original)
    }

    /// Allocate Java field initializers first, then assign ctor dependencies
    /// and read the selected DisplayPolicy Context's live Resources boolean.
    pub(in crate::window_manager) fn new(display: &Arc<DisplayContent>) -> Result<Arc<Self>, AnyError> {
        let policy = Arc::new_cyclic(|weak| Self {
            state_controller: Mutex::new(None),
            display: Mutex::new(None),
            display_policy: Mutex::new(None),
            dummy_control_target: Arc::new(DummyControlTarget { policy: weak.clone() }),
            focused_window: Mutex::new(None),
            status_bar: Mutex::new(BarWindow {
                id: WINDOW_STATUS_BAR, state: WINDOW_STATE_SHOWING,
            }),
            navigation_bar: Mutex::new(BarWindow {
                id: WINDOW_NAVIGATION_BAR, state: WINDOW_STATE_SHOWING,
            }),
            showing_transient_types: Mutex::new(0),
            animating_shown: Mutex::new(false),
            hide_nav_bar_for_keyboard: Mutex::new(None),
            tmp_float9: Mutex::new([0.0; 9]),
        });
        *policy.state_controller.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(display.insets_state_controller_for_policy()
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?);
        *policy.display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::downgrade(display));
        let display_policy = display.display_policy_for_insets()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        *policy.display_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::clone(&display_policy));
        let resources = display_policy.context_for_insets_policy().context_resources()?;
        let hide_nav_bar_for_keyboard =
            resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .boolean(resources::CONFIG_HIDENAVBARFORKEYBOARD)?;
        *policy.hide_nav_bar_for_keyboard.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(hide_nav_bar_for_keyboard);
        Ok(policy)
    }
}
