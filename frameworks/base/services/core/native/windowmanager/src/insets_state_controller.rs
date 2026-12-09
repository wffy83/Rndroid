// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original InsetsStateController and source-provider state. IME-specific
//! overrides are selected only for ID_IME, as in getOrCreateSourceProvider.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[path = "display_policy_insets.rs"]
mod frame_provider;
pub(in crate::window_manager) use frame_provider::FrameProvider;
use frame_provider::FrameGeometry;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_content::DisplayContent;
use native_framework::native_insets_source_client::{InsetsSource, ID_IME};
use native_framework::InsetsState;
use native_framework::native_rect::Rect;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_ime_tracker_token::Token;
use native_framework::native_insets_source_control::{ControlList, InsetsSourceControl};
use native_framework::native_graphics_point_client::Point;
use crate::window_manager::root_window_container::RootDisplayChild;
use crate::window_manager::display_area::{PendingTransactionLease, SurfaceAnimationAdapter};
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

// The Java field objects are separate initially-empty collections. Their element
// owners are introduced with getOrCreateSourceProvider and control dispatch;
// retaining these distinct fields does not manufacture provider identities.
#[allow(dead_code)]
pub(in crate::window_manager) struct InsetsStateController {
    last_state: Arc<Mutex<InsetsState>>,
    state: Arc<Mutex<InsetsState>>,
    display_content: Mutex<Option<Weak<DisplayContent>>>,
    providers: Mutex<BTreeMap<i32, Arc<InsetsSourceProvider>>>,
    control_target_providers: Mutex<Vec<ControlTargetProviders>>,
    id_control_targets: Mutex<BTreeMap<i32, Arc<dyn InsetsControlTarget>>>,
    id_fake_control_targets: Mutex<BTreeMap<i32, Arc<dyn InsetsControlTarget>>>,
    pending_control_changed: Mutex<Vec<Arc<dyn InsetsControlTarget>>>,
    dispatch_insets_changed: Arc<DispatchInsetsChanged>,
    empty_ime_control_target: Arc<EmptyImeControlTarget>,
}

// The original mDispatchInsetsChanged callback has no external registration.
struct DispatchInsetsChanged;

impl DispatchInsetsChanged {
    fn accept(&self, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        // The original lambda only uses its window argument, which retains the
        // complete WindowState/Activity allocation through the synchronous return.
        if window.is_ready_to_dispatch_insets_state() { window.notify_insets_changed()?; }
        Ok(())
    }
}

// Likewise this original anonymous InsetsControlTarget retains its identity.
// The later IME control callback must post removeImeSurface through WMS.mH.
#[allow(dead_code)]
struct EmptyImeControlTarget { controller: Weak<InsetsStateController> }

/// Original InsetsControlTarget, restricted to the methods consumed by this controller.
/// Default visibility is the original interface implementation, not a provider policy.
pub(in crate::window_manager) trait InsetsControlTarget: Send + Sync {
    fn identity(&self) -> usize;
    fn window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> { None }
    fn diagnostic_string(&self) -> Vec<u16> {
        match self.window() {
            Some(window) => window.window.diagnostic_string(),
            None => format!("InsetsControlTarget@{:x}", self.identity()).to_utf16_vec(),
        }
    }
    fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn is_requested_visible(&self, types: i32) -> Result<bool, CallbackFailure> { Ok(types & !8 != 0) }
    fn can_show_transient_bars(&self) -> bool { false }
    fn show_bar_insets(&self, _types: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn request_ime_insets(&self, _show: bool, _token: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> { Ok(()) }
}

impl InsetsControlTarget for crate::window_manager::window_state::WindowStateReference {
    fn identity(&self) -> usize { Arc::as_ptr(&self.window) as usize }
    fn window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> { Some(self.clone()) }
    fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> {
        self.window.notify_insets_control_changed()
    }
    fn is_requested_visible(&self, types: i32) -> Result<bool, CallbackFailure> { Ok(self.window.is_requested_visible(types)) }
    fn can_show_transient_bars(&self) -> bool { self.window.can_show_transient_bars() }
    fn show_bar_insets(&self, types: i32) -> Result<(), CallbackFailure> {
        self.window.show_bar_insets(types)
    }
    fn request_ime_insets(&self, show: bool, token: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> {
        self.window.dispatch_insets_visibility(show, 8, true, token)
    }
}

// Controller membership is an inward reference, not an escaping window lease.
// The after-prepare runnable separately roots the same complete Display/WMS.
impl InsetsControlTarget for crate::window_manager::window_state::WindowState {
    fn identity(&self) -> usize { self as *const Self as usize }
    fn window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> { Some(self.outward_reference()) }
    fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> {
        crate::window_manager::window_state::WindowState::notify_insets_control_changed(self)
    }
    fn is_requested_visible(&self, types: i32) -> Result<bool, CallbackFailure> {
        Ok(crate::window_manager::window_state::WindowState::is_requested_visible(self, types))
    }
    fn can_show_transient_bars(&self) -> bool {
        crate::window_manager::window_state::WindowState::can_show_transient_bars(self)
    }
    fn show_bar_insets(&self, types: i32) -> Result<(), CallbackFailure> {
        crate::window_manager::window_state::WindowState::show_bar_insets(self, types)
    }
    fn request_ime_insets(&self, show: bool, token: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> {
        self.dispatch_insets_visibility(show, 8, true, token)
    }
}

impl InsetsControlTarget for EmptyImeControlTarget {
    fn identity(&self) -> usize { self as *const Self as usize }
    fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> {
        let controller = self.controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(controls) = controller.get_controls_for_dispatch(self)? else { return Ok(()); };
        for index in 0..controls.len() {
            let control = unsafe { controls.get(index) }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if control.source_type() == 8 {
                let display = controller.display()?;
                let service = display.service_for_window()?;
                let handler = service.handler_for_display_rotation();
                // This is WMS.mH.post, followed by LocalService's separate IMMS
                // message. Neither the controller nor the Binder caller runs removal.
                let executor = native_framework::native_handler_runtime::HandlerExecutor::new(&handler);
                match executor.execute_fallible(|| {
                    crate::input_method::InputMethodManagerService::get_local_service()
                        .map_or(Ok(()), |ime| ime.post_remove_ime_surface())
                }) {
                    Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
                    Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => return Err(failure),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
        }
        Ok(())
    }
}

struct ControlTargetProviders {
    target: Arc<dyn InsetsControlTarget>,
    // Same ArrayList identity across getControlsForDispatch/reentrant callbacks.
    providers: Arc<Mutex<Vec<Arc<InsetsSourceProvider>>>>,
}

fn same_target(first: Option<&Arc<dyn InsetsControlTarget>>,
    second: Option<&Arc<dyn InsetsControlTarget>>) -> bool {
    match (first, second) {
        (None, None) => true,
        (Some(first), Some(second)) => first.identity() == second.identity(),
        _ => false,
    }
}

// Original ArraySet identity-hash order; collisions append after existing equal
// hashes, while re-adding the same target leaves its existing element untouched.
fn add_target(set: &Mutex<Vec<Arc<dyn InsetsControlTarget>>>, target: Arc<dyn InsetsControlTarget>) {
    let mut set = set.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if set.iter().any(|value| value.identity() == target.identity()) { return; }
    let hash = target.identity() as i32;
    let index = set.iter().position(|value| value.identity() as i32 > hash).unwrap_or(set.len());
    set.insert(index, target);
}

trait InsetsProviderWindowContainer: Send + Sync {
    fn is_window_state(&self) -> bool;
    fn clear_controllable_inset_provider(&self) -> Result<(), CallbackFailure>;
    fn cancel_insets_animation(&self) -> Result<(), CallbackFailure>;
    fn remove_insets_source_provider(&self, id: i32) -> Result<(), CallbackFailure>;
    fn surface_control(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure>;
    fn window(&self) -> Result<crate::window_manager::window_state::WindowStateReference, CallbackFailure>;
}

// The original hierarchy owns the window. This inward edge must not turn
// window -> provider -> window/token/display into an uncollectable Arc cycle.
// Every actual operation promotes the same window's complete outward lease.
struct ProviderWindow(Weak<crate::window_manager::window_state::WindowState>);
impl InsetsProviderWindowContainer for ProviderWindow {
    fn is_window_state(&self) -> bool { true }
    fn clear_controllable_inset_provider(&self) -> Result<(), CallbackFailure> {
        self.window()?.clear_controllable_inset_provider();
        Ok(())
    }
    fn cancel_insets_animation(&self) -> Result<(), CallbackFailure> { self.window()?.cancel_animation() }
    fn remove_insets_source_provider(&self, id: i32) -> Result<(), CallbackFailure> {
        self.window()?.remove_insets_source_provider(id);
        Ok(())
    }
    fn surface_control(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.window()?.surface_control())
    }
    fn window(&self) -> Result<crate::window_manager::window_state::WindowStateReference, CallbackFailure> {
        Ok(self.0.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.outward_reference())
    }
}

/// The InsetsSourceProvider operations used by its window container.
/// The WindowState member retains the provider allocation; this is not a second
/// visibility value or a replacement control target.
pub(in crate::window_manager) trait InsetsVisibilityProvider: Send + Sync {
    fn is_client_visible(&self) -> bool;
    fn source(&self) -> InsetsSource;
    fn control_target(&self) -> Option<Arc<dyn InsetsControlTarget>>;
    fn update_source_frame(&self, frame: Rect) -> Result<(), CallbackFailure>;
    fn create_simulated_source(&self, frames: &crate::window_manager::display_frames::DisplayFrames, frame: Rect)
        -> Result<InsetsSource, CallbackFailure>;
    /// Original setWindowContainer(null, null, null) consumer in removeWindowLw.
    fn clear_window_container(&self) -> Result<(), CallbackFailure>;
}

/// Original source provider, with the IME subclass overrides guarded by ID_IME.
/// source/last_source/fake_control/control: owned members, released with provider.
/// controller/display/same_provider: inward references, promoted for each call.
/// window_container: owned weak window adapter, removed by setWindowContainer.
/// frame_provider/override_frame_providers: owned callback members; no strong
/// back-edge to the backing WindowState or its DisplayPolicy.
/// control targets: same controller registrations, retired on revocation/removal.
#[allow(dead_code)]
pub(in crate::window_manager) struct InsetsSourceProvider {
    same_provider: Weak<InsetsSourceProvider>,
    source: InsetsSource,
    last_source: InsetsSource,
    controller: Weak<InsetsStateController>,
    display: Weak<DisplayContent>,
    window_container: Mutex<Option<Arc<dyn InsetsProviderWindowContainer>>>,
    frame_provider: Mutex<Option<FrameProvider>>,
    override_frame_providers: Mutex<Option<BTreeMap<i32, FrameProvider>>>,
    adapter: Mutex<Option<Arc<ControlAdapter>>>,
    // Same InsetsSourceProvider superclass SparseArray, not a policy-side cache.
    override_frames: Mutex<BTreeMap<i32, Rect>>,
    source_frame: Mutex<Rect>,
    last_source_frame: Mutex<[i32; 4]>,
    insets_hint: Mutex<[i32; 4]>,
    seamless_rotating: AtomicBool,
    fake_control: Arc<InsetsSourceControl>,
    control: Mutex<Option<Arc<InsetsSourceControl>>>,
    control_target: Mutex<Option<Arc<dyn InsetsControlTarget>>>,
    pending_control_target: Mutex<Option<Arc<dyn InsetsControlTarget>>>,
    fake_control_target: Mutex<Option<Arc<dyn InsetsControlTarget>>>,
    leash_ready_for_dispatching: AtomicBool,
    client_visible: AtomicBool,
    // The IME subclass and superclass each have an original mServerVisible.
    // Frozen updates write the former without publishing to the latter/source.
    server_visible: AtomicBool,
    base_server_visible: AtomicBool,
    frozen: AtomicBool,
    is_ime_layout_drawn: AtomicBool,
    pending_ime_show: Mutex<Option<ImeShowRequest>>,
    ime_showing: AtomicBool,
}

#[derive(Clone)]
struct ImeShowRequest {
    target: Arc<dyn InsetsControlTarget>,
    stats: Option<Arc<Token>>,
}

impl InsetsSourceProvider {
    fn is_ime(&self) -> bool {
        unsafe { native_framework::native_insets_source::source_id(self.source.as_handle()) == ID_IME }
    }
    fn controllable(&self) -> bool { self.source.source_type() & (1 | 2 | 8) != 0 }
    fn default_visible(&self) -> bool { self.source.source_type() & !8 != 0 }
    fn window_container(&self) -> Option<Arc<dyn InsetsProviderWindowContainer>> {
        self.window_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn adapter(&self) -> Option<Arc<ControlAdapter>> {
        self.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn same_provider(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.same_provider.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn control_target(&self) -> Option<Arc<dyn InsetsControlTarget>> {
        self.control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn fake_control_target(&self) -> Option<Arc<dyn InsetsControlTarget>> {
        self.fake_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn update_fake_control_target(&self, target: Option<Arc<dyn InsetsControlTarget>>) {
        let retired = {
            let mut field = self.fake_control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if same_target(field.as_ref(), target.as_ref()) { return; }
            std::mem::replace(&mut *field, target)
        };
        drop(retired);
    }
    fn update_control_for_target(&self, mut target: Option<Arc<dyn InsetsControlTarget>>, force: bool)
        -> Result<(), CallbackFailure> {
        if self.is_ime() {
            if let Some(window) = target.as_ref().and_then(|target| target.window()) {
                target = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .ime_host_or_fallback(&window)?;
            }
        }
        if self.seamless_rotating.load(Ordering::Relaxed) { return Ok(()); }
        let container = self.window_container.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(container) = container {
            if container.surface_control()?.is_none() { self.clear_window_container()?; }
        }
        let container = self.window_container.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(container) = container else {
            // The original provider does not accept a target before a backing
            // container exists. The controller must reread mControlTarget, not
            // publish the requested target into its dispatch maps.
            let retired = std::mem::replace(&mut *self.pending_control_target.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), target);
            drop(retired);
            return Ok(());
        };
        if same_target(target.as_ref(), self.control_target().as_ref()) && !force { return Ok(()); }
        if target.is_none() {
            container.cancel_insets_animation()?;
            self.set_client_visible(self.default_visible())?;
            return Ok(());
        }
        let position = self.surface_position(&container.window()?)?;
        let adapter = Arc::new(ControlAdapter { provider: self.same_provider.clone(), position: position.clone(),
            captured_leash: Mutex::new(None), object_hash: AtomicI32::new(0) });
        let previous = self.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(adapter);
        drop(previous);
        let target = target.expect("nonnull branch checked above");
        if self.source.source_type() == 8 {
            self.set_client_visible(target.is_requested_visible(8)?)?;
        }
        let window = self.window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window()?;
        let transaction = window.sync_transaction_for_window()?;
        let adapter = self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.start_insets_control_animation(transaction, adapter,
            !self.client_visible.load(Ordering::Relaxed))?;
        self.leash_ready_for_dispatching.store(false, Ordering::Relaxed);
        let adapter = self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let leash = adapter.captured_leash.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let retired = self.control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(target);
        drop(retired);
        self.update_visibility()?;
        let hint = *self.insets_hint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = unsafe { native_framework::native_insets_source::source_id(self.source.as_handle()) };
        let control = Arc::new(InsetsSourceControl::new(id, self.source.source_type(), leash,
            self.client_visible.load(Ordering::Relaxed), Some(position), Some(hint)));
        let retired = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(control);
        drop(retired);
        Ok(())
    }
    fn get_control(&self, target: &dyn InsetsControlTarget)
        -> Result<Option<Arc<InsetsSourceControl>>, CallbackFailure> {
        let control_target = self.control_target();
        let control = if control_target.as_ref().map_or(false, |value| value.identity() == target.identity()) {
            let control = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match control {
                Some(control) if !self.leash_ready_for_dispatching.load(Ordering::Relaxed) =>
                    Some(Arc::new(InsetsSourceControl::new(control.id(), control.source_type(), None,
                        control.initially_visible(), control.surface_position(), control.insets_hint()))),
                control => control,
            }
        } else if self.fake_control_target().as_ref().map_or(false, |value| value.identity() == target.identity()) {
            Some(self.fake_control.clone())
        } else { None };
        if self.is_ime() { if let Some(control) = &control {
          if target.window().is_some() {
            let window = target.window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = match window.activity_record()? {
                Some(activity) => activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                    .map(|task| task.root_task_for_launch_ticks()).transpose()
                    .map_err(crate::window_manager::display_area::ordering_failure)?,
                None => None,
            };
            // getRootTask and getTaskSnapshot precede hasStartingWindow, even
            // when the latter will be false. A cache hit is never erased.
            let snapshot = match root {
                Some(task) => window.service_for_surface()?.get_task_snapshot(
                    task.task_id_for_launch(), 0, false, false)?,
                None => None,
            };
            let starting = match window.activity_record()? {
                Some(activity) => activity.has_starting_window()?, None => false,
            };
            let skip = if starting {
                snapshot.is_some_and(|snapshot| snapshot.has_ime_surface)
            } else { false };
            control.set_skip_animation_once(skip);
          }
        } }
        Ok(control)
    }
    fn on_surface_transaction_applied(&self) {
        self.leash_ready_for_dispatching.store(true, Ordering::Relaxed);
    }
    fn set_client_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        let was_visible = self.client_visible.load(Ordering::Relaxed);
        if was_visible != visible {
            self.client_visible.store(visible, Ordering::Relaxed);
            self.update_visibility()?;
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.set_layout_needed_for_policy();
            display.service_for_window()?.request_traversal_locked()?;
        }
        // IME override runs even after superclass equality returned. Only a
        // false-to-true change for a non-Activity window reassigns IME layers.
        if self.is_ime() && !was_visible && self.client_visible.load(Ordering::Relaxed) {
            if let Some(window) = self.control_target().and_then(|target| target.window()) {
                if window.activity_record()?.is_none() {
                    self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .assign_window_layers(false)?;
                }
            }
        }
        Ok(())
    }
    fn update_client_visibility(&self, caller: &dyn InsetsControlTarget)
        -> Result<bool, CallbackFailure> {
        let is_target = self.control_target().as_ref()
            .map_or(false, |target| target.identity() == caller.identity());
        if self.is_ime() && !is_target {
            return Ok(false);
        }
        let requested = caller.is_requested_visible(self.source.source_type())?;
        let mut changed = is_target && requested != self.client_visible.load(Ordering::Relaxed);
        if changed { self.set_client_visible(requested)?; }
        if !self.is_ime() { return Ok(changed); }
        if changed && caller.is_requested_visible(self.source.source_type())? {
            self.report_ime_drawn_for_organizer(caller)?;
        }
        changed |= self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .on_ime_insets_client_visibility_update()?;
        Ok(changed)
    }
    pub(in crate::window_manager) fn source(&self) -> InsetsSource { self.source.clone() }
    pub(in crate::window_manager) fn overrides_frame(&self, window_type: i32) -> bool {
        self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&window_type)
    }
    pub(in crate::window_manager) fn overridden_frame(&self, window_type: i32) -> Option<Rect> {
        self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&window_type).copied()
    }
    fn clear_window_container(&self) -> Result<(), CallbackFailure> {
        self.set_window_container(None, None, None)
    }
    pub(in crate::window_manager) fn set_window_container(&self, window: Option<&crate::window_manager::window_state::WindowStateReference>,
        frame_provider: Option<FrameProvider>, overrides: Option<BTreeMap<i32, FrameProvider>>)
        -> Result<(), CallbackFailure> {
        let previous = self.window_container.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(container) = &previous {
            if self.controllable() { container.clear_controllable_inset_provider()?; }
            container.cancel_insets_animation()?;
            let id = unsafe { native_framework::native_insets_source::source_id(self.source.as_handle()) };
            container.remove_insets_source_provider(id)?;
            self.seamless_rotating.store(false, Ordering::Relaxed);
        }
        let next = window.map(|window| Arc::new(ProviderWindow(Arc::downgrade(&window.window)))
            as Arc<dyn InsetsProviderWindowContainer>);
        let retired = std::mem::replace(&mut *self.window_container.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), next);
        drop(retired);
        let retired = std::mem::replace(&mut *self.frame_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), frame_provider);
        drop(retired);
        self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        let retired = std::mem::replace(&mut *self.override_frame_providers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), overrides);
        drop(retired);
        if let Some(window) = window {
            let id = unsafe { native_framework::native_insets_source::source_id(self.source.as_handle()) };
            window.set_insets_provider(id, self.same_provider()?, self.controllable());
            let pending = self.pending_control_target.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(target) = pending.filter(|_| self.controllable()) {
                self.update_control_for_target(Some(target), true)?;
                let retired = self.pending_control_target.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
            }
        } else {
            self.set_server_visible(false)?;
            unsafe {
                native_framework::native_insets_source::source_set_visible_frame(self.source.as_handle(), None);
                native_framework::native_insets_source::source_set_rounded_corner_frame(self.source.as_handle(), false);
            }
            *self.source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Rect::default();
        }
        drop(previous);
        Ok(())
    }
    fn update_visibility(&self) -> Result<(), CallbackFailure> {
        unsafe { native_framework::native_insets_source::source_set_visible(self.source.as_handle(),
            self.base_server_visible.load(Ordering::Relaxed) && self.client_visible.load(Ordering::Relaxed)); }
        if self.is_ime() { self.on_source_changed()?; }
        Ok(())
    }
    fn set_server_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        if !self.is_ime() { return self.set_base_server_visible(visible); }
        self.server_visible.store(visible, Ordering::Relaxed);
        if !self.frozen.load(Ordering::Relaxed) { self.set_base_server_visible(visible)?; }
        Ok(())
    }
    fn set_base_server_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.base_server_visible.store(visible, Ordering::Relaxed);
        self.publish_source_frame();
        self.update_visibility()
    }
    fn publish_source_frame(&self) {
        let frame = if self.base_server_visible.load(Ordering::Relaxed) {
            *self.source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        } else { Rect::default() };
        self.source.set_frame(frame.left, frame.top, frame.right, frame.bottom);
    }
    fn surface_position(&self, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<Arc<Mutex<Point>>, CallbackFailure> {
        let control = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(control) = control {
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(rotation) = display.async_rotation_controller_for_drawing()? {
                if rotation.should_freeze_insets_position(window)? {
                    let point = control.surface_position().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    return Ok(point);
                }
            }
        }
        let point = window.insets_surface_position()?;
        Ok(Arc::new(Mutex::new(Point { x: point.0, y: point.1 })))
    }
    fn set_leash_position(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let control = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(control) = control {
            if let Some(leash) = control.leash() {
                let position = control.surface_position().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let position = *position.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                transaction.set_position(&leash, position.x as f32, position.y as f32)?;
            }
        }
        Ok(())
    }
    fn report_ime_drawn_for_organizer(&self, caller: &dyn InsetsControlTarget) -> Result<(), CallbackFailure> {
        let Some(window) = caller.window() else { return Ok(()); };
        let container = self.window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ime = container.window()?;
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(rotation) = display.async_rotation_controller_for_drawing()? {
            if rotation.is_target_token(Some(&ime.token))? { return Ok(()); }
        }
        let task = match window.activity_record()? {
            Some(activity) => activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?,
            None => None,
        };
        if task.as_ref().map_or(false, |task| task.is_organized_for_input()) {
            return Err(crate::window_manager::display_area::ordering_failure(
                "TaskOrganizerController.reportImeDrawnOnTask positive organizer is not paired"));
        }
        Ok(())
    }
    fn on_source_changed(&self) -> Result<(), CallbackFailure> {
        if self.last_source.equals(&self.source) { return Ok(()); }
        unsafe { native_framework::native_insets_source::source_set(
            self.last_source.as_handle(), self.source.as_handle()); }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.service_for_window()?.post_update_multi_window_stacks(Some(display))
    }
    fn on_post_layout(&self) -> Result<(), CallbackFailure> {
        let container = self.window_container.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(container) = container else { return Ok(()); };
        let window = container.window()?;
        self.set_server_visible(window.insets_server_visible())?;
        let control = self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(control) = control else { return Ok(()); };
        let mut changed = false;
        let position = self.surface_position(&window)?;
        let position = *position.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if control.set_surface_position(position.x, position.y)? && self.control_target().is_some() {
            changed = true;
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if window.insets_frame_data().2 && window.window_animator()?.get_shown()?
                && display.ok_to_display_for_launch(false, false)? {
                let provider = self.same_provider.clone();
                window.apply_with_next_draw(Arc::new(move |transaction| {
                    provider.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .set_leash_position(transaction)
                }))?;
            } else {
                let owner = window.sync_transaction_for_window()?;
                let draw = match display.async_rotation_controller_for_drawing()? {
                    Some(rotation) => rotation.draw_transaction(&window.token)?, None => None,
                };
                let mut transaction = PendingTransactionLease::new(draw.unwrap_or(owner))
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                self.set_leash_position(transaction.transaction())?;
            }
        }
        let frame = unsafe { native_framework::native_insets_source::source_frame(self.source.as_handle()) };
        if self.base_server_visible.load(Ordering::Relaxed)
            && *self.last_source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner) != frame {
            let bounds = window.bounds_for_window()?;
            let hint = self.source.calculate_insets([bounds.left, bounds.top, bounds.right, bounds.bottom], true);
            if control.insets_hint() != Some(hint) {
                changed = true;
                control.set_insets_hint(Some(hint));
                *self.insets_hint.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = hint;
            }
            *self.last_source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = frame;
        }
        if changed {
            let target = self.control_target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .notify_control_changed(target)?;
        }
        Ok(())
    }

    fn check_show_ime_post_layout(&self) -> Result<(), CallbackFailure> {
        let Some(container) = self.window_container() else { return Ok(()); };
        if !container.is_window_state() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"IME insets must be provided by a window.".to_utf16_vec())));
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let request = self.pending_ime_show.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(request) = request else { return Ok(()); };
        if !self.is_ime_layout_drawn.load(Ordering::Relaxed) {
            if Self::ready_ime_target(&display, &request)?.is_none() { return Ok(()); }
            let window = container.window()?;
            if !window.is_drawn() || window.given_insets_pending() { return Ok(()); }
        }
        self.is_ime_layout_drawn.store(true, Ordering::Relaxed);

        let logger = native_framework::native_ime_tracker::for_logging()?;
        logger.on_progress(request.stats.as_deref(), 18)?;
        if let Some(target) = Self::ready_ime_target(&display, &request)? {
            logger.on_progress(request.stats.as_deref(), 19)?;
            self.ime_showing.store(true, Ordering::Relaxed);
            target.request_ime_insets(true, request.stats.clone())?;
            native_framework::native_trace_client::async_trace_end(1 << 5, Some("WMS.showImePostLayout"), 0);
            if target.identity() != request.target.identity() {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "WindowManager", "showInsets(ime) was requested by a different window");
            }
        } else {
            logger.on_failed(request.stats.as_deref(), 19)?;
        }
        let retired = self.pending_ime_show.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        self.is_ime_layout_drawn.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn ready_ime_target(display: &DisplayContent, request: &ImeShowRequest)
        -> Result<Option<Arc<dyn InsetsControlTarget>>, CallbackFailure> {
        let Some(layering) = display.ime_layering_window() else { return Ok(None); };
        let Some(control) = display.ime_control_target_for_visibility() else { return Ok(None); };
        Ok(Self::can_show_for_ime_request(display, &layering, &control, request.target.as_ref())?
            .then_some(control))
    }

    fn can_show_for_ime_request(display: &DisplayContent,
        layering: &crate::window_manager::window_state::WindowStateReference, control: &Arc<dyn InsetsControlTarget>,
        requester: &dyn InsetsControlTarget) -> Result<bool, CallbackFailure> {
        let id = requester.identity();
        if layering.identity() == id && !layering.is_closing_ime_target()? { return Ok(true); }
        let window = requester.window();
        if window.as_ref().is_some_and(|window| layering.is_ime_layering_child_of(&window.window)) {
            return Ok(true);
        }
        if display.ime_fallback_target()?.is_some_and(|target| target.identity() == id)
            || display.ime_input_window().is_some_and(|target| target.identity() == id) {
            return Ok(true);
        }
        if control.identity() != id { return Ok(false); }
        match window { Some(window) => window.is_closing_ime_target().map(|closing| !closing), None => Ok(true) }
    }

    fn schedule_show_ime(&self, target: Arc<dyn InsetsControlTarget>, stats: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> {
        let previous = self.pending_ime_show.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let changed_inside_activity = match previous.as_ref() {
            Some(previous) if previous.target.identity() != target.identity() => {
                match (previous.target.window(), target.window()) {
                    (Some(old), Some(new)) => match (old.activity_record()?, new.activity_record()?) {
                        (Some(old), Some(new)) => Arc::ptr_eq(&old, &new),
                        (None, None) => true,
                        _ => false,
                    },
                    _ => false,
                }
            },
            _ => false,
        };
        native_framework::native_ime_tracker::for_logging()?
            .on_failed(previous.as_ref().and_then(|request| request.stats.as_deref()), 18)?;
        let retired = self.pending_ime_show.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(ImeShowRequest { target, stats });
        drop(retired);
        if changed_inside_activity { return self.check_show_ime_post_layout(); }
        self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .service_for_window()?.request_traversal_locked()
    }

    fn abort_show_ime(&self) -> Result<(), CallbackFailure> {
        let retired = self.pending_ime_show.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        self.is_ime_layout_drawn.store(false, Ordering::Relaxed);
        native_framework::native_ime_tracker::for_logging()?
            .on_cancelled(retired.as_ref().and_then(|request| request.stats.as_deref()), 18)
    }
}

impl InsetsVisibilityProvider for InsetsSourceProvider {
    fn is_client_visible(&self) -> bool { self.client_visible.load(Ordering::Relaxed) }
    fn source(&self) -> InsetsSource { self.source.clone() }
    fn control_target(&self) -> Option<Arc<dyn InsetsControlTarget>> {
        InsetsSourceProvider::control_target(self)
    }
    fn update_source_frame(&self, frame: Rect) -> Result<(), CallbackFailure> {
        let container = self.window_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(container) = container {
            let window = container.window()?;
            *self.source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = frame;
            let callback = self.frame_provider.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(callback) = callback {
                let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let frames = display.display_frames_for_policy()?;
                let mut source_frame = frame;
                let geometry = FrameGeometry::from_frames(&frames.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner));
                let outcome = callback.apply(geometry, &window, &mut source_frame);
                *self.source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = source_frame;
                let flags = outcome?;
                unsafe { native_framework::native_insets_source::source_set_flags(self.source.as_handle(), flags); }
            }
            self.publish_source_frame();
            let count = self.override_frame_providers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or(0, BTreeMap::len);
            for index in (0..count).rev() {
                let (window_type, callback) = self.override_frame_providers.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                    .and_then(|providers| providers.iter().nth(index))
                    .map(|(kind, callback)| (*kind, callback.clone()))
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let existing = self.override_frames.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&window_type);
                let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let frames = display.display_frames_for_policy()?;
                let mut override_frame = frame;
                let geometry = FrameGeometry::from_frames(&frames.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner));
                let outcome = callback.apply(geometry, &window, &mut override_frame);
                // Existing Rect members observe partial writes on failure; a new
                // Rect is inserted only after the original callback returns.
                if existing || outcome.is_ok() {
                    self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(window_type, override_frame);
                }
                outcome?;
            }
            let insets = window.insets_frame_data().1;
            let visible = if insets != Rect::default() {
                let mut visible = frame;
                visible.inset([insets.left, insets.top, insets.right, insets.bottom]);
                Some([visible.left, visible.top, visible.right, visible.bottom])
            } else { None };
            unsafe { native_framework::native_insets_source::source_set_visible_frame(self.source.as_handle(), visible); }
        }
        if self.is_ime() { self.on_source_changed()?; }
        Ok(())
    }
    fn clear_window_container(&self) -> Result<(), CallbackFailure> { self.clear_window_container() }
    fn create_simulated_source(&self, frames: &crate::window_manager::display_frames::DisplayFrames, mut frame: Rect)
        -> Result<InsetsSource, CallbackFailure> {
        let source = self.source.copy();
        let callback = self.frame_provider.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(callback) = callback {
            let window = self.window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window()?;
            callback.apply(FrameGeometry::from_frames(frames), &window, &mut frame)?;
        }
        source.set_frame(frame.left, frame.top, frame.right, frame.bottom);
        unsafe { native_framework::native_insets_source::source_set_visible_frame(source.as_handle(), None); }
        Ok(source)
    }
}

/// InsetsSourceProvider.ControlAdapter is a persistent control leash, not a
/// LocalAnimationAdapter. It never schedules a frame animation or retains the
/// SurfaceAnimator finish callback; revocation uses onAnimationCancelled.
struct ControlAdapter {
    provider: Weak<InsetsSourceProvider>,
    position: Arc<Mutex<Point>>,
    captured_leash: Mutex<Option<Arc<SurfaceControl>>>,
    object_hash: AtomicI32,
}
impl SurfaceAnimationAdapter for ControlAdapter {
    // Original InsetsSourceProvider.ControlAdapter#getShowWallpaper.
    fn show_wallpaper(&self) -> bool { false }
    fn description_for_dump(&self) -> String {
        let identity = native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash);
        format!("com.android.server.wm.InsetsSourceProvider$ControlAdapter@{:x}", identity as u32)
    }
    fn dump(&self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), CallbackFailure> {
        let leash = self.captured_leash.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut text = "ControlAdapter mCapturedLeash=".to_utf16_vec();
        match leash {
            Some(leash) => text.extend(leash.description_utf16()),
            None => text.extend("null".encode_utf16()),
        }
        crate::window_manager::wms_instance::anr_diagnostics::line_prefix(writer, prefix, &text)
    }
    fn start_insets_control(&self, leash: Arc<SurfaceControl>, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        let provider = self.provider.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if provider.source.source_type() == 8 {
            transaction.set_alpha(&leash, 1.0)?;
            transaction.hide(&leash)?;
        }
        let retired = self.captured_leash.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(leash.clone());
        drop(retired);
        let position = *self.position.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        transaction.set_position(&leash, position.x as f32, position.y as f32)?;
        // mCropToProvidingInsets remains false for IME and these system-bar
        // producers. Taskbar's explicit crop operations are separate consumers.
        Ok(())
    }
    fn on_animation_cancelled(&self, _leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        let provider = self.provider.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let current = provider.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !current.as_ref().map_or(false, |current| std::ptr::eq(current.as_ref(), self)) { return Ok(()); }
        let controller = provider.controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(target) = provider.control_target() { controller.notify_control_revoked(&target, &provider); }
        let retired = provider.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        let retired = provider.control_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        let retired = provider.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        provider.set_client_visible(provider.default_visible())
    }
}

impl InsetsStateController {
    /// DisplayContent.setInputMethodWindowLocked evaluates the provider receiver
    /// before DisplayPolicy's frame-provider factory, including null replacement.
    pub(in crate::window_manager) fn set_ime_window_container(self: &Arc<Self>,
        window: Option<&crate::window_manager::window_state::WindowStateReference>,
        policy: impl FnOnce() -> Result<Arc<crate::window_manager::display_policy::DisplayPolicy>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let provider = self.ime_source_provider();
        let policy = policy()?;
        provider.set_window_container(window, Some(FrameProvider::Ime(Arc::downgrade(&policy))), None)
    }
    pub(in crate::window_manager) fn get_controls_for_dispatch(&self, target: &dyn InsetsControlTarget)
        -> Result<Option<Arc<ControlList>>, CallbackFailure> {
        let providers = self.control_target_providers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .find(|entry| entry.target.identity() == target.identity())
            .map(|entry| entry.providers.clone());
        let Some(providers) = providers else { return Ok(None); };
        let size = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let mut controls = Vec::with_capacity(size);
        for index in 0..size {
            let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
            controls.push(provider.get_control(target)?);
        }
        Ok(Some(Arc::new(ControlList::new(controls))))
    }

    pub(in crate::window_manager) fn on_ime_control_target_changed(self: &Arc<Self>, target: Option<Arc<dyn InsetsControlTarget>>)
        -> Result<(), CallbackFailure> {
        let target = target.unwrap_or_else(|| self.empty_ime_control_target.clone());
        self.on_control_target_changed(self.ime_source_provider(), Some(target), false)?;
        self.notify_pending_insets_control_changed()
    }

    pub(in crate::window_manager) fn on_bar_control_target_changed(self: &Arc<Self>,
        status: Option<Arc<dyn InsetsControlTarget>>, fake_status: Option<Arc<dyn InsetsControlTarget>>,
        navigation: Option<Arc<dyn InsetsControlTarget>>, fake_navigation: Option<Arc<dyn InsetsControlTarget>>)
        -> Result<(), CallbackFailure> {
        let count = self.source_provider_count();
        for index in (0..count).rev() {
            let provider = self.source_provider_at(index);
            match provider.source.source_type() {
                1 => {
                    self.on_control_target_changed(provider.clone(), status.clone(), false)?;
                    self.on_control_target_changed(provider, fake_status.clone(), true)?;
                },
                2 => {
                    self.on_control_target_changed(provider.clone(), navigation.clone(), false)?;
                    self.on_control_target_changed(provider, fake_navigation.clone(), true)?;
                },
                _ => (),
            }
        }
        self.notify_pending_insets_control_changed()
    }

    fn on_control_target_changed(&self, provider: Arc<InsetsSourceProvider>,
        mut target: Option<Arc<dyn InsetsControlTarget>>, fake: bool) -> Result<(), CallbackFailure> {
        if !provider.controllable() { return Ok(()); }
        let id = unsafe { native_framework::native_insets_source::source_id(provider.source.as_handle()) };
        let map = if fake { &self.id_fake_control_targets } else { &self.id_control_targets };
        let last = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&id).cloned();
        if same_target(target.as_ref(), last.as_ref()) { return Ok(()); }
        if fake { provider.update_fake_control_target(target.clone()); }
        else {
            provider.update_control_for_target(target, false)?;
            target = provider.control_target();
            if same_target(target.as_ref(), last.as_ref()) { return Ok(()); }
        }
        if let Some(last) = last {
            self.remove_from_control_maps(&last, &provider, fake);
            add_target(&self.pending_control_changed, last);
        }
        if let Some(target) = target {
            self.add_to_control_maps(target.clone(), provider, fake);
            add_target(&self.pending_control_changed, target);
        }
        Ok(())
    }

    fn remove_from_control_maps(&self, target: &Arc<dyn InsetsControlTarget>,
        provider: &Arc<InsetsSourceProvider>, fake: bool) {
        let entry = self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|entry| entry.target.identity() == target.identity())
            .map(|entry| entry.providers.clone());
        let Some(entry) = entry else { return; };
        let (retired, empty) = {
            let mut providers = entry.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let retired = providers.iter().position(|value| Arc::ptr_eq(value, provider))
                .map(|index| providers.remove(index));
            (retired, providers.is_empty())
        };
        drop(retired);
        if empty {
            let retired = {
                let mut map = self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                map.iter().position(|entry| entry.target.identity() == target.identity()).map(|index| map.remove(index))
            };
            drop(retired);
        }
        let id = unsafe { native_framework::native_insets_source::source_id(provider.source.as_handle()) };
        let map = if fake { &self.id_fake_control_targets } else { &self.id_control_targets };
        let retired = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
        drop(retired);
    }

    fn add_to_control_maps(&self, target: Arc<dyn InsetsControlTarget>,
        provider: Arc<InsetsSourceProvider>, fake: bool) {
        let entry = {
            let mut map = self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match map.iter().find(|entry| entry.target.identity() == target.identity()) {
                Some(entry) => entry.providers.clone(),
                None => {
                    let providers = Arc::new(Mutex::new(Vec::new()));
                    let hash = target.identity() as i32;
                    let index = map.iter().position(|entry| entry.target.identity() as i32 > hash).unwrap_or(map.len());
                    map.insert(index, ControlTargetProviders { target: target.clone(), providers: providers.clone() });
                    providers
                },
            }
        };
        let id = unsafe { native_framework::native_insets_source::source_id(provider.source.as_handle()) };
        entry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(provider);
        let map = if fake { &self.id_fake_control_targets } else { &self.id_control_targets };
        let retired = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id, target);
        drop(retired);
    }

    pub(in crate::window_manager) fn notify_control_revoked(&self, target: &Arc<dyn InsetsControlTarget>,
        provider: &Arc<InsetsSourceProvider>) {
        self.remove_from_control_maps(target, provider, false);
    }

    pub(in crate::window_manager) fn notify_control_changed(self: &Arc<Self>, target: Arc<dyn InsetsControlTarget>)
        -> Result<(), CallbackFailure> {
        add_target(&self.pending_control_changed, target);
        self.notify_pending_insets_control_changed()
    }

    fn notify_pending_insets_control_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.pending_control_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Ok(());
        }
        let controller = self.clone();
        let display = self.display()?;
        let service = display.service_for_window()?;
        let animator = service.placement_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        animator.add_after_prepare_surfaces_runnable(Arc::new(move || {
            // The lambda's enclosing ISC/DC/WMS allocation remains live until
            // the original Animator callback returns or its queue entry retires.
            let _display = &display;
            let _service = &service;
            for index in (0..controller.source_provider_count()).rev() {
                controller.source_provider_at(index).on_surface_transaction_applied();
            }
            let new_targets = Mutex::new(Vec::new());
            let count = controller.pending_control_changed.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let target = controller.pending_control_changed.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                target.notify_insets_control_changed()?;
                let receives_controls = controller.control_target_providers.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter().any(|entry| entry.target.identity() == target.identity());
                if receives_controls { add_target(&new_targets, target); }
            }
            let retired = std::mem::take(&mut *controller.pending_control_changed.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner));
            drop(retired);
            let count = new_targets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let target = new_targets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                controller.on_insets_modified(target.as_ref())?;
            }
            Ok(())
        }))
    }

    pub(in crate::window_manager) fn on_insets_modified(&self, caller: &dyn InsetsControlTarget) -> Result<(), CallbackFailure> {
        let mut changed = false;
        for index in (0..self.source_provider_count()).rev() {
            changed |= self.source_provider_at(index).update_client_visibility(caller)?;
        }
        if changed {
            self.notify_insets_changed()?;
            let display = self.display()?;
            display.update_system_gesture_exclusion()?;
            display.update_keep_clear_areas()?;
            display.display_policy_for_window_add()?.update_system_bar_attributes()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn notify_insets_changed(&self) -> Result<(), CallbackFailure> {
        self.display()?.notify_insets_changed(&mut |window| self.dispatch_insets_changed.accept(window))
    }
    /// Original removeSourceProvider: the IME provider survives replacement of
    /// its backing WindowContainer; other IDs leave state before the map.
    pub(in crate::window_manager) fn remove_source_provider(&self, id: i32) {
        if id == ID_IME { return; }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove_source(id);
        let previous = self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
        drop(previous);
    }
    fn display(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        let display = self.display_content.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade);
        display.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original addWindow(false) and hierarchy-mutation(true) share this actual
    /// z-order traversal. Source and changed-window allocations are separate.
    pub(in crate::window_manager) fn update_above_insets_state(&self, notify: bool) -> Result<(), CallbackFailure> {
        let mut above = InsetsState::new();
        {
            let raw = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            above.set_for_types(&raw, 128 | 16 | 32);
        }
        let above = Arc::new(Mutex::new(above));
        let local = Arc::new(Mutex::new(BTreeMap::new()));
        let mut changed = Vec::new();
        self.display()?.update_above_insets_state(&above, Some(local), &mut changed)?;
        if notify {
            for window in changed.iter().rev() { self.dispatch_insets_changed.accept(window)?; }
        }
        Ok(())
    }

    /// The original display-frame path uses an ArrayList, retaining traversal
    /// order rather than ArraySet hash order, and replaces only displayCutout.
    pub(in crate::window_manager) fn on_display_frames_updated(&self, notify: bool) -> Result<(), CallbackFailure> {
        let raw = Arc::clone(&self.state);
        let mut changed = Vec::new();
        self.display()?.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            window.set_above_insets_state_for_types(&raw, 128);
            changed.push(window);
            Ok(false)
        })?;
        if notify {
            for window in changed.iter().rev() { self.dispatch_insets_changed.accept(window)?; }
        }
        Ok(())
    }
    /// Live SparseArray size/valueAt readers under the caller's WMS global monitor.
    pub(in crate::window_manager) fn source_provider_count(&self) -> usize {
        self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }
    pub(in crate::window_manager) fn source_provider_at(&self, index: usize) -> Arc<InsetsSourceProvider> {
        self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().nth(index).cloned().expect("the caller holds WMS globalLock and checked size")
    }
    pub(in crate::window_manager) fn on_post_layout(&self, _no_window_tokens: bool) -> Result<(), CallbackFailure> {
        let providers = self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().cloned().collect::<Vec<_>>();
        for provider in providers.iter().rev() {
            provider.on_post_layout()?;
        }
        let changed = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut last = self.last_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.equals(&state)? { false }
            else { last.set(&state, true); true }
        };
        if changed { self.notify_insets_changed()?; }
        Ok(())
    }

    fn ime_source_provider(self: &Arc<Self>) -> Arc<InsetsSourceProvider> {
        self.get_or_create_source_provider(ID_IME, 8)
    }

    pub(in crate::window_manager) fn set_ime_insets_frozen(self: &Arc<Self>, frozen: bool) -> Result<(), CallbackFailure> {
        let provider = self.ime_source_provider();
        if provider.frozen.swap(frozen, Ordering::Relaxed) && !frozen {
            provider.set_base_server_visible(provider.server_visible.load(Ordering::Relaxed))?;
        }
        Ok(())
    }

    /// Original ID-keyed map. An existing provider keeps its original source and
    /// concrete IME/base behavior even if a caller supplies a different type.
    pub(in crate::window_manager) fn get_or_create_source_provider(self: &Arc<Self>, id: i32, kind: i32)
        -> Arc<InsetsSourceProvider> {
        let provider = self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id).cloned();
        let provider = if let Some(provider) = provider { provider } else {
            let source = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_or_create_source(id, kind).clone();
            let kind = source.source_type();
            let display = self.display_content.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().expect("InsetsStateController constructor assigned DisplayContent");
            let created = Arc::new_cyclic(|weak| InsetsSourceProvider {
                same_provider: weak.clone(),
                source, last_source: InsetsSource::new(id, kind),
                controller: Arc::downgrade(self), display,
                window_container: Mutex::new(None),
                frame_provider: Mutex::new(None), adapter: Mutex::new(None),
                override_frame_providers: Mutex::new(None),
                override_frames: Mutex::new(BTreeMap::new()),
                source_frame: Mutex::new(Rect::default()), seamless_rotating: AtomicBool::new(false),
                last_source_frame: Mutex::new([0; 4]), insets_hint: Mutex::new([0; 4]),
                fake_control: Arc::new(InsetsSourceControl::new(id, kind, None, false,
                    Some(Arc::new(Mutex::new(Point::default()))), Some([0; 4]))),
                control: Mutex::new(None), control_target: Mutex::new(None),
                pending_control_target: Mutex::new(None), fake_control_target: Mutex::new(None),
                leash_ready_for_dispatching: AtomicBool::new(false),
                client_visible: AtomicBool::new(kind & !8 != 0), server_visible: AtomicBool::new(false),
                base_server_visible: AtomicBool::new(false),
                frozen: AtomicBool::new(false), is_ime_layout_drawn: AtomicBool::new(false),
                pending_ime_show: Mutex::new(None),
                ime_showing: AtomicBool::new(false),
            });
            self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, created.clone());
            created
        };
        provider
    }
    pub(in crate::window_manager) fn check_show_ime_post_layout(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.ime_source_provider().check_show_ime_post_layout()
    }

    pub(in crate::window_manager) fn schedule_show_ime_post_layout(self: &Arc<Self>, target: Arc<dyn InsetsControlTarget>,
        stats: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        self.ime_source_provider().schedule_show_ime(target, stats)
    }

    pub(in crate::window_manager) fn abort_show_ime_post_layout(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.ime_source_provider().abort_show_ime()
    }

    pub(in crate::window_manager) fn clear_ime_showing(self: &Arc<Self>) {
        self.ime_source_provider().ime_showing.store(false, Ordering::Relaxed);
    }
    /// Executes the two distinct InsetsState constructors, five collection
    /// constructors and two callback allocations before assigning mDisplayContent.
    pub(in crate::window_manager) fn new(display_content: &Arc<DisplayContent>) -> Arc<Self> {
        let controller = Arc::new_cyclic(|weak| {
            let last_state = Arc::new(Mutex::new(InsetsState::new()));
            let state = Arc::new(Mutex::new(InsetsState::new()));
            let providers = Mutex::new(BTreeMap::new());
            let control_target_providers = Mutex::new(Vec::new());
            let id_control_targets = Mutex::new(BTreeMap::new());
            let id_fake_control_targets = Mutex::new(BTreeMap::new());
            let pending_control_changed = Mutex::new(Vec::new());
            let dispatch_insets_changed = Arc::new(DispatchInsetsChanged);
            let empty_ime_control_target = Arc::new(EmptyImeControlTarget {
                controller: weak.clone(),
            });
            Self { last_state, state, display_content: Mutex::new(None), providers,
                control_target_providers, id_control_targets, id_fake_control_targets,
                pending_control_changed, dispatch_insets_changed, empty_ime_control_target }
        });
        *controller.display_content.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::downgrade(display_content));
        controller
    }

    /// The exact mState instance consumed by the immediately following
    /// DisplayFrames constructor; never mLastState or a newly made copy.
    pub(in crate::window_manager) fn raw_state(&self) -> Arc<Mutex<InsetsState>> { Arc::clone(&self.state) }
    /// Original getImeSourceProvider().isImeShowing at the reached getter.
    pub(in crate::window_manager) fn is_ime_showing(self: &Arc<Self>) -> bool {
        self.ime_source_provider().ime_showing.load(Ordering::Relaxed)
    }
}

impl InsetsStateController{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix_str,print,line};
        line_prefix_str(writer,prefix,"WindowInsetsStateController")?;
        let mut prefix=prefix.to_vec();prefix.extend([32,32]);
        InsetsState::dump_shared_original(&self.state,&prefix,&mut|text|line(writer,text))?;
        line_prefix_str(writer,&prefix,"Control map:")?;
        let count=self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev(){
            let target={let map=self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);map.get(index).map(|entry|entry.target.clone())};
            let target=target.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let mut inner=prefix.clone();inner.extend([32,32]);print(writer,&inner)?;
            print(writer,&target.diagnostic_string())?;line(writer,&[58])?;
            let providers={let map=self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);map.get(index).map(|entry|entry.providers.clone())};
            let providers=providers.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let count=providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev(){
                let provider={providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()};
                let provider=provider.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let mut inner=prefix.clone();inner.extend([32,32,32,32]);print(writer,&inner)?;
                let fake=provider.fake_control_target();if fake.as_ref().map_or(false,|fake|same_target(Some(fake),Some(&target))){crate::window_manager::wms_instance::anr_diagnostics::print_str(writer,"(fake) ")?;}
                match provider.get_control(target.as_ref())?{
                    None=>crate::window_manager::wms_instance::anr_diagnostics::line_str(writer,"null")?,
                    Some(control)=>line(writer,&control.description_utf16())?,
                }
            }
        }
        if self.control_target_providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty(){let mut text=prefix.clone();text.extend("  none".encode_utf16());print(writer,&text)?;}
        line_prefix_str(writer,&prefix,"InsetsSourceProviders:")?;
        let count=self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let mut inner=prefix.clone();inner.extend([32,32]);
        for index in (0..count).rev(){let provider={let providers=self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);providers.values().nth(index).cloned()};
            provider.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.dump_anr(writer,&inner)?;
        }Ok(())
    }
}
impl InsetsSourceProvider{
    fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix_str,print,print_str,line,line_str};
        line_prefix_str(writer,prefix,"InsetsSourceProvider")?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);
        print(writer,&inner)?;print_str(writer,"mSource=")?;
        // SAFETY: this same typed source stays retained through the owner call.
        let text=unsafe{native_framework::native_insets_source::source_dump_line(self.source.as_handle(),&[])};line(writer,&text)?;
        print(writer,&inner)?;print_str(writer,"mSourceFrame=")?;
        let frame=*self.source_frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner);line_str(writer,&frame.to_string_native())?;
        if !self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty(){
            print(writer,&inner)?;print_str(writer,"mOverrideFrames=")?;
            let count=self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();let mut text=String::from("{");
            for index in 0..count{let row=self.override_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().nth(index).map(|(key,value)|(*key,*value));
                let(key,value)=row.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;if index!=0{text.push_str(", ");}text.push_str(&format!("{key}={}",value.to_string_native()));}
            text.push('}');line_str(writer,&text)?;
        }
        let control=self.control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(control)=control {
            print(writer,&inner)?;print_str(writer,"mControl=")?;
            line(writer,&control.dump_line_utf16())?;
        }
        print(writer,&inner)?;print_str(writer,"mIsLeashReadyForDispatching=")?;print_str(writer,&self.leash_ready_for_dispatching.load(Ordering::Relaxed).to_string())?;line(writer,&[])?;
        if self.window_container().is_some(){print(writer,&inner)?;print_str(writer,"mWindowContainer=")?;
            let container=self.window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            line(writer,&container.window()?.window.diagnostic_string())?;}
        if let Some(adapter)=self.adapter() {
            print(writer,&inner)?;print_str(writer,"mAdapter=")?;
            adapter.dump(writer,&[])?;
        }
        for(label,field)in [("mControlTarget=",&self.control_target),("mPendingControlTarget=",&self.pending_control_target),("mFakeControlTarget=",&self.fake_control_target)]{
            let target=field.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(target)=target {print(writer,&inner)?;print_str(writer,label)?;
                line(writer,&target.diagnostic_string())?;
            }
        }
        print(writer,&inner)?;print_str(writer,"mImeShowing=")?;print_str(writer,&self.ime_showing.load(Ordering::Relaxed).to_string())?;
        let request = self.pending_ime_show.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(request) = request {
            print(writer,&inner)?;print_str(writer,"showImePostLayout pending for mImeRequester=")?;
            line(writer,&request.target.diagnostic_string())?;
        }line(writer,&[])
    }
}
