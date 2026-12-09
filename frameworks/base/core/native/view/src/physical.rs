// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Physical lease of one actual View: its inherited View, most-derived allocation
//! and the Context/Window/class pins whose owner releases it on the original MAIN
//! thread. There are no field declarations, subscribers or support graphs here.
use super::ViewBinding;
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

// A physical lease created on a worker may be the last holder of APP data; pair it
// with the actual owner's MAIN release so that final drop still runs there.
enum ReturnEnvelope<T> { Plain(T), Paired(super::ContextSupported<T>) }
impl<T> std::ops::Deref for ReturnEnvelope<T> {
    type Target = T;
    fn deref(&self) -> &T { match self { Self::Plain(value) => value, Self::Paired(value) => value } }
}
fn pair_return<T: Send + Sync + 'static>(value: T,
    window: Option<&super::ContextOwnerPayloadPin>, component: Option<&super::ContextComponentPin>)
    -> ReturnEnvelope<T> {
    match window {
        Some(window) => ReturnEnvelope::Paired(unsafe { window.pair_outward(value) }),
        None => match component {
            Some(component) => ReturnEnvelope::Paired(unsafe { component.pair_outward(value) }),
            None => ReturnEnvelope::Plain(value),
        },
    }
}

struct PhysicalView {
    // The inherited View never changes; only the constructor facet does.
    view: Option<Arc<super::View>>,
    allocation: Mutex<Option<Arc<dyn super::ViewObject>>>,
    window: Option<super::ContextOwnerPayloadPin>,
    payload: Option<super::ContextPayloadPin>,
    release_class: Option<Arc<super::ApplicationClass>>,
    // Opt-in leak report name of this outward lease; retains nothing.
    diag: u64,
}
impl PhysicalView {
    fn view(&self) -> &Arc<super::View> { self.view.as_ref().expect("live physical View pin") }
    fn current_target(&self) -> ViewBinding {
        let allocation = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        ViewBinding { view: self.view().clone(), allocation }
    }
    // Return the entire old target so it retires outside View.allocation too.
    fn refresh_allocation(&self, allocation: &Arc<dyn super::ViewObject>) -> Option<ViewBinding> {
        let mut current = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !Arc::ptr_eq(self.view(), &allocation.inherited_view()) { return None; }
        Some(ViewBinding { view: self.view().clone(), allocation: current.replace(allocation.clone()) })
    }
}
impl Drop for PhysicalView {
    fn drop(&mut self) {
        super::leak_report::unregister_lease(self.diag);
        // Base View, then complete allocation, both before Window/Context/class pins.
        drop(self.view.take());
        drop(self.allocation.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take());
        drop(self.window.take());
        drop(self.payload.take());
        drop(self.release_class.take());
    }
}
type PhysicalEnvelope = ReturnEnvelope<PhysicalView>;

// The View's resident registry names only this erased refresh facet. A trait
// object with explicit Send+Sync bounds ends the View -> lease -> View auto
// trait proof, which otherwise recurses through every View field type.
trait AllocationRefresh: Send + Sync {
    fn refresh_allocation(&self, allocation: &Arc<dyn super::ViewObject>) -> Option<ViewBinding>;
}
impl AllocationRefresh for PhysicalEnvelope {
    fn refresh_allocation(&self, allocation: &Arc<dyn super::ViewObject>) -> Option<ViewBinding> {
        PhysicalView::refresh_allocation(self, allocation)
    }
}

/// Weak list of this View's live physical leases, so constructor facet
/// publication promotes leases taken during superclass construction.
#[derive(Default)]
pub(super) struct PhysicalPins { pins: Vec<Weak<dyn AllocationRefresh>>, cleanup_remaining: usize }

fn physical_view(target: ViewBinding) -> Result<Arc<PhysicalEnvelope>, CallbackFailure> {
    let payload = target.view.context.as_ref().map(|context| context.context_payload_pin()).transpose()?.flatten();
    let window = target.allocation.as_ref().map(|object| object.capture_decor_window()).transpose()
        .map_err(|_| crate::native_view::construction::unpaired("Decor lost its actual Window"))?.flatten();
    let component = payload.as_ref().and_then(super::ContextPayloadPin::component_pin);
    let class = target.view.application_class();
    let view = target.view.clone();
    let diag = super::leak_report::register_lease(&view);
    let data = PhysicalView { view: Some(target.view), allocation: Mutex::new(target.allocation),
        window: window.clone(), payload, release_class: class.clone(), diag };
    let raw = Arc::new(pair_return(data, window.as_ref(), component.as_ref()));
    let mut state = view.physical_pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.cleanup_remaining == 0 {
        state.pins.retain(|pin| pin.strong_count() != 0);
        state.cleanup_remaining = state.pins.len().max(1);
    }
    if state.pins.try_reserve(1).is_err() {
        drop(state); return Err(native_throwable_sdk::out_of_memory_failure());
    }
    let erased: Arc<dyn AllocationRefresh> = raw.clone();
    state.pins.push(Arc::downgrade(&erased)); state.cleanup_remaining -= 1;
    drop(state); Ok(raw)
}

/// Old targets and leases replaced by a facet publication. The caller drops this
/// after releasing View.allocation; targets retire before their lease pins.
#[derive(Default)]
pub(in crate::native_view) struct AllocationRetirement { targets: Vec<ViewBinding>, pins: Vec<Arc<dyn AllocationRefresh>> }
impl Drop for AllocationRetirement {
    fn drop(&mut self) { self.targets.clear(); self.pins.clear(); }
}
pub(super) fn refresh_allocation(view: &super::View, allocation: &Arc<dyn super::ViewObject>) -> AllocationRetirement {
    let mut retired = AllocationRetirement::default();
    let mut index = 0;
    loop {
        let weak = {
            let state = view.physical_pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let weak = state.pins.get(index).cloned(); index += 1; weak
        };
        let Some(weak) = weak else { break; };
        if let Some(raw) = weak.upgrade() {
            retired.targets.extend(raw.refresh_allocation(allocation));
            retired.pins.push(raw);
        }
    }
    retired
}

// Ordinary references and captured values share the original typed physical pin.
#[derive(Clone)]
pub(super) struct PhysicalViewLease(Arc<PhysicalEnvelope>);
impl PhysicalViewLease {
    pub(super) fn new(target: ViewBinding) -> Result<Self, CallbackFailure> { physical_view(target).map(Self) }
    pub(super) fn view(&self) -> &Arc<super::View> { self.0.view() }
    pub(super) fn refresh_allocation(&self, allocation: &Arc<dyn super::ViewObject>)
        -> Option<ViewBinding> { self.0.refresh_allocation(allocation) }
    pub(super) fn current_target(&self) -> ViewBinding { self.0.current_target() }
    pub(super) fn as_source(&self) -> SourceLease { SourceLease::Rust(self.0.clone()) }
    // Only the View SDK issuer uses these opaque transport operations.
    pub(super) fn sdk_pointer(&self) -> *const std::ffi::c_void { Arc::into_raw(self.0.clone()).cast() }
    pub(super) unsafe fn clone_from_sdk(data: *const std::ffi::c_void) -> Self {
        Self::retain_sdk(data); Self(Arc::from_raw(data.cast::<PhysicalEnvelope>()))
    }
    pub(super) unsafe fn retain_sdk(data: *const std::ffi::c_void) {
        Arc::increment_strong_count(data.cast::<PhysicalEnvelope>());
    }
    pub(super) unsafe fn release_sdk(data: *const std::ffi::c_void) {
        drop(Arc::from_raw(data.cast::<PhysicalEnvelope>()));
    }
}
