// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedDisplayAreaOrganizer construction and display-bounds state.
//! Register/unregister/reset use the same Frame token-key ArrayMap, actual
//! WindowContainerToken Binder hash and original Core animator HashMap.
use crate::{display_layout::DisplayLayout, handler_executor::{HandlerExecutor, Runnable},
    one_handed_animation_controller::OneHandedAnimationController,
    one_handed_settings_util::OneHandedSettingsUtil,
    one_handed_transition_callback::{OneHandedTransitionCallback, TransitionBounds},
    one_handed_tutorial_handler::OneHandedTutorialHandler};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_array_map_sdk::ArrayMap;
use native_context_sdk::Context;
use native_task_organizer_sdk::WindowContainerToken;
use native_display_area_organizer_sdk::{Callbacks, DisplayAreaOrganizer, Info, InfoLoan};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};

struct Fields {
    ready: bool, last_visual_offset: f32, animation_duration_millis: i32,
    callbacks: Vec<Option<Arc<dyn OneHandedTransitionCallback>>>,
}
/// Same Shell subclass and original superclass Stub; leashes/tokens must remain
/// in the actual Framework ArrayMap object, never an APP mirrored map.
pub struct OneHandedDisplayAreaOrganizer {
    base: OnceCell<DisplayAreaOrganizer>,
    layout: OnceCell<Arc<DisplayLayout>>,
    token_map: OnceCell<ArrayMap<WindowContainerToken,SurfaceControl>>,
    default_bounds: TransitionBounds,
    last_visual_bounds: TransitionBounds,
    fields: Mutex<Fields>,
    _context: InwardApplicationContext,
    _settings: Arc<OneHandedSettingsUtil>,
    _animation: Arc<OneHandedAnimationController>,
    _tutorial: Arc<OneHandedTutorialHandler>,
    _jank_monitor: native_interaction_jank_monitor_sdk::InteractionJankMonitor,
    executor: Arc<HandlerExecutor>,
    _transaction_factory: fn() -> Result<Transaction, CallbackFailure>,
    source: SourceBinding,
}
struct Overrides { owner: Weak<OneHandedDisplayAreaOrganizer> }
impl OneHandedDisplayAreaOrganizer {
    /// Original superclass, own empty DisplayLayout/Rects/ArrayMap, layout set,
    /// real resource/property reads and original Transaction supplier assignment.
    #[allow(clippy::too_many_arguments)] // Original seven arguments plus the existing source lease.
    pub fn new(context: InwardApplicationContext, layout: &DisplayLayout,
        settings: Arc<OneHandedSettingsUtil>, animation: Arc<OneHandedAnimationController>,
        tutorial: Arc<OneHandedTutorialHandler>, jank_monitor: native_interaction_jank_monitor_sdk::InteractionJankMonitor,
        executor: Arc<HandlerExecutor>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let _root = source.rooted().ok_or_else(retired)?;
        let owner = Arc::new(Self { base: OnceCell::new(), layout: OnceCell::new(),
            token_map: OnceCell::new(), default_bounds: Arc::new(Mutex::new([0; 4])),
            last_visual_bounds: Arc::new(Mutex::new([0; 4])), fields: Mutex::new(Fields {
                ready: false, last_visual_offset: 0.0, animation_duration_millis: 0,
                callbacks: Vec::new() }), _context: context, _settings: settings,
            _animation: animation, _tutorial: tutorial, _jank_monitor: jank_monitor,
            executor, _transaction_factory: Transaction::new, source });
        {
            let overrides = Arc::new(Overrides { owner: Arc::downgrade(&owner) });
            let base = DisplayAreaOrganizer::new(Callbacks { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(overrides).cast(), retain, release )) }, root: root_override,
                appeared, vanished, changed }, &owner.source)?;
            assert!(owner.base.set(base).is_ok(), "original final superclass");
            assert!(owner.layout.set(Arc::new(DisplayLayout::new_empty()?)).is_ok(),
                "original own mutable DisplayLayout");
            assert!(owner.token_map.set(ArrayMap::new()?).is_ok(), "original actual token map");
            owner.set_display_layout(layout)?;
            let context = owner._context.rooted()?;
            let view = Context::from_borrowed(context.as_abi());
            let duration = owner._settings.transition_duration(&view)?;
            let duration = native_system_properties_read_sdk::get_int(
                "persist.debug.one_handed_translate_animation_duration", duration)?;
            lock(&owner.fields).animation_duration_millis = duration;
        }
        Ok(owner)
    }
    /// Original set copies into the same mutable layout, then resets both Rects.
    pub fn set_display_layout(&self, layout: &DisplayLayout) -> Result<(), CallbackFailure> {
        self.display_layout().set_from(layout)?;
        self.update_display_bounds();
        Ok(())
    }
    /// Original same mutable layout allocation, not a rebuilt per-read copy.
    pub fn display_layout(&self) -> &Arc<DisplayLayout> {
        self.layout.get().expect("original constructor initialized layout")
    }
    /// Original ready bit, initially false until successful registration/replay.
    pub fn is_ready(&self) -> bool { lock(&self.fields).ready }
    /// Original ArrayList append accepts duplicate/null callback entries.
    pub fn register_transition_callback(&self, callback: Option<Arc<dyn OneHandedTransitionCallback>>) {
        lock(&self.fields).callbacks.push(callback);
    }
    /// Original actual same token-map lease for the paired finite API operations.
    pub fn token_map(&self) -> &ArrayMap<WindowContainerToken,SurfaceControl> {
        self.token_map.get().expect("original constructor initialized token map")
    }
    /// Original live isEmpty read from the same Framework map. The paired SDK
    /// read is a prerequisite of this component, not a cached APP boolean.
    pub fn token_map_is_empty(&self) -> Result<bool,CallbackFailure> { self.token_map().is_empty() }
    /// Superclass registration precedes ascending synchronous appeared replay;
    /// ready/bounds are committed only after every original callback returns.
    pub fn register_organizer(&self, feature: i32) -> Result<(), CallbackFailure> {
        let list = self.base.get().expect("original superclass").register(feature)?;
        let mut index = 0;
        while index < list.len() {
            let info = list.get(index)?;
            self.on_appeared(info.info(), info.leash())?;
            index += 1;
        }
        lock(&self.fields).ready = true;
        self.update_display_bounds();
        Ok(())
    }
    /// Original unregister -> false ready -> reset, with no rollback on error.
    pub fn unregister_organizer(&self) -> Result<(), CallbackFailure> {
        self.base.get().expect("original superclass").unregister()?;
        lock(&self.fields).ready = false;
        self.reset_windows_offset()
    }
    fn reset_windows_offset(&self) -> Result<(), CallbackFailure> {
        let transaction = (self._transaction_factory)()?;
        self.token_map().for_each(Some(&mut |token,leash| {
            self._animation.remove_for_reset(token.as_ref())?;
            transaction.set_position(leash.as_ref(),0.0,0.0)?;
            transaction.set_window_crop_size(leash.as_ref(),-1,-1)?;
            transaction.set_corner_radius(leash.as_ref(),-1.0)
        }))?;
        transaction.apply()?;
        lock(&self.fields).last_visual_offset = 0.0;
        let mut bounds = lock(&self.last_visual_bounds);
        let width = bounds[2].wrapping_sub(bounds[0]);
        let height = bounds[3].wrapping_sub(bounds[1]);
        *bounds = [0, 0, width, height];
        Ok(())
    }
    fn update_display_bounds(&self) {
        let layout = self.display_layout();
        *lock(&self.default_bounds) = [0, 0, layout.width(), layout.height()];
        let values = *lock(&self.default_bounds);
        *lock(&self.last_visual_bounds) = values;
    }
    fn on_appeared(&self, info: Option<Info>, leash: Option<SurfaceControl>)
        -> Result<(), CallbackFailure> {
        let leash = leash.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        leash.set_unreleased_warning_call_site("OneHandedSiaplyAreaOrganizer.onDisplayAreaAppeared")?;
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = info.token();
        // Same Frame ArrayMap and WindowContainerToken's original Binder
        // hash/equality. Java ignores put's replaced value; it does not release
        // the old SurfaceControl as part of this assignment.
        let _ = self.token_map().put(Some(&token),Some(&leash))?;
        Ok(())
    }
    fn on_vanished(&self, info: Option<Info>) -> Result<(), CallbackFailure> {
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = info.token();
        if let Some(leash)=self.token_map().get(Some(&token))? {leash.release()?;}
        // A failed release leaves the original map entry in place. Removal is
        // the next original operation, not a finally/rollback.
        let _ = self.token_map().remove(Some(&token))?;
        Ok(())
    }
    fn on_changed(&self, _info: Option<Info>) -> Result<(), CallbackFailure> {
        // This subclass does not override this callback; the original base
        // DisplayAreaOrganizer.onDisplayAreaInfoChanged default is empty.
        Ok(())
    }
    /// Remaining last-offset field is the SAME original owner state.
    pub fn last_visual_offset(&self) -> f32 { lock(&self.fields).last_visual_offset }
}
#[derive(Clone)]
enum Event { Appeared(Option<Info>, Option<SurfaceControl>), Vanished(Option<Info>), Changed(Option<Info>) }
unsafe fn enqueue(data: *const c_void, event: Event) -> Result<(), CallbackFailure> {
    let owner = (*data.cast::<Overrides>()).owner.upgrade().ok_or_else(retired)?;
    let executor = owner.executor.clone();
    executor.execute(Runnable::new(move || match &event {
        Event::Appeared(info, leash) => owner.on_appeared(info.clone(), leash.clone()),
        Event::Vanished(info) => owner.on_vanished(info.clone()),
        Event::Changed(info) => owner.on_changed(info.clone()),
    }))
}
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Overrides>()); }
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Overrides>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_owner(data: *const c_void) { Arc::increment_strong_count(data.cast::<OneHandedDisplayAreaOrganizer>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_owner(data: *const c_void) { drop(Arc::from_raw(data.cast::<OneHandedDisplayAreaOrganizer>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_override(data: *const c_void, out: *mut Reference) -> *mut c_void {
    finish((|| {
        let owner = (*data.cast::<Overrides>()).owner.upgrade().ok_or_else(retired)?;
        out.write(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain_owner, release_owner) });
        Ok(())
    })())
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaAppeared(android.window.DisplayAreaInfo,android.view.SurfaceControl)
unsafe extern "C" fn appeared(data: *const c_void, info: *const InfoLoan, leash: *const Reference) -> *mut c_void {
    finish(enqueue(data, Event::Appeared(info.as_ref().map(|value| Info::from_borrowed(value)),
        leash.as_ref().map(|value|SurfaceControl::from_reference(value)))))
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaVanished(android.window.DisplayAreaInfo)
unsafe extern "C" fn vanished(data: *const c_void, info: *const InfoLoan) -> *mut c_void {
    finish(enqueue(data, Event::Vanished(info.as_ref().map(|value| Info::from_borrowed(value)))))
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaInfoChanged(android.window.DisplayAreaInfo)
unsafe extern "C" fn changed(data: *const c_void, info: *const InfoLoan) -> *mut c_void {
    finish(enqueue(data, Event::Changed(info.as_ref().map(|value| Info::from_borrowed(value)))))
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
    "NativeBoundary: original OneHanded display-area enclosing source retired")) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
