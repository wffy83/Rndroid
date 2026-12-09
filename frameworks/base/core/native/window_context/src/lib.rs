// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/WindowContext.java
// Copyright (C) 2020 The Android Open Source Project

//! Original WindowContext over its same allocating ContextImpl/WindowTokenClient.
//! The weak class facets are inward members. Every outward use owns the actual
//! object reference; finalization runs while that last reference is still live,
//! so ContextImpl's H119 can obtain its exact outer root before final retirement.
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference};
pub use native_context_sdk_abi::WindowContextInwardReference;
use crate::native_context_impl::{NativeApplicationContext, WindowOuterContext};
use native_handler_runtime::CallbackFailure;
use crate::native_window_token_client::{ContextObjectRoot, WindowContextController,
    WindowTokenClient, WindowTokenContext, WindowTokenContextKind};
use std::sync::{Arc, Weak, Mutex};
use once_cell::sync::OnceCell;

mod sdk;

/// Constructor-issued whole original WindowContext, not a copied ContextImpl.
/// Its Reference and every queued/escaped clone refer to one Object allocation.
#[derive(Clone)]
pub struct WindowContext { reference: SharedReference }
struct Object {
    base: Arc<NativeApplicationContext>,
    window_type: i32,
    options: Option<crate::native_bundle_object::BundleReference>,
    callbacks: crate::native_component_callbacks_controller::Controller,
    manager: OnceCell<Arc<crate::native_window_manager_impl::WindowManagerImpl>>,
    controller: OnceCell<WindowContextController>,
    facet: Arc<Facet>,
    // Same-object Native Reference bookkeeping, never an Android business lock.
    lifetime: Arc<Mutex<Lifetime>>,
}
struct Facet {
    object: Weak<Object>,
    // Retain the same bookkeeping allocation for this inward facet's lifetime.
    _lifetime: Arc<Mutex<Lifetime>>,
}
// Only this owner interprets these API references. A public guard roots the
// actual registered callbacks; a private member lease keeps the same Context
// allocation without reintroducing WindowContext -> callback -> member cycles.
struct OutwardRoot {
    object: Arc<Object>,
    callbacks: Mutex<Vec<Arc<crate::native_component_callbacks_controller::CallbackLease>>>,
    counted: std::sync::atomic::AtomicBool,
}
struct InwardRoot { object: Arc<Object> }

// Count issued References, not temporary Arc upgrades or already retired roots
// awaiting their lock-free Drop. The facet shares only this retirement metadata;
// it still has no strong edge to Object. All promotion/retirement uses this one
// protocol; neither callbacks nor Object/foreign destruction run under its lock.
struct Lifetime {
    roots: usize,
    internal: usize,
    finalized: bool,
    outward: Vec<Weak<OutwardRoot>>,
}
impl Lifetime {
    fn retain(&mut self) { self.roots += 1; }
    fn retire(&mut self) -> bool {
        self.roots -= 1;
        if self.roots != 0 || self.internal != 0 || self.finalized { return false; }
        self.finalized = true;
        true
    }
}

#[cfg(test)]
mod lifetime_tests {
    use super::Lifetime;
    use std::sync::{Arc, Barrier, Mutex, atomic::{AtomicUsize, Ordering}};

    #[test]
    fn concurrent_last_roots_claim_one_finalizer() {
        let lifetime = Arc::new(Mutex::new(Lifetime { roots: 2, internal: 0, finalized: false, outward: Vec::new() }));
        let ready = Arc::new(Barrier::new(3));
        let claims = Arc::new(AtomicUsize::new(0));
        let mut workers = Vec::new();
        for _ in 0..2 {
            let lifetime = lifetime.clone();
            let ready = ready.clone();
            let claims = claims.clone();
            workers.push(std::thread::spawn(move || {
                ready.wait();
                let finalize = lifetime.lock().unwrap().retire();
                // Object Drop and finalization are deliberately lock-free.
                if finalize { claims.fetch_add(1, Ordering::SeqCst); }
            }));
        }
        ready.wait();
        for worker in workers { worker.join().unwrap(); }
        assert_eq!(claims.load(Ordering::SeqCst), 1);
        let lifetime = lifetime.lock().unwrap();
        assert_eq!(lifetime.roots, 0);
        assert!(lifetime.finalized);
    }

    #[test]
    fn h119_reference_after_claim_does_not_finalize_twice() {
        let mut lifetime = Lifetime { roots: 1, internal: 0, finalized: false, outward: Vec::new() };
        lifetime.retain(); // Weak promotion accepted before last retirement.
        assert!(!lifetime.retire());
        assert!(lifetime.retire());
        assert!(lifetime.finalized); // Ordinary Weak promotion now rejected.
        lifetime.retain(); // Finalizer still owns Object: same H119 outer root.
        lifetime.retain(); // Clone of that already issued outward Reference.
        assert!(!lifetime.retire());
        assert!(!lifetime.retire());
        assert_eq!(lifetime.roots, 0);
    }
}

impl WindowContext {
    /// All five ContextImpl.createWindowContext steps occur in their original
    /// order. The class constructor returns its inward facet and whole root
    /// together; no class object escapes without the same allocation lease.
    pub fn create(context: &NativeApplicationContext, window_type: i32,
        options: Option<crate::native_bundle_object::BundleReference>)
        -> Result<Self, CallbackFailure> {
        context.create_window_context(window_type, options, Self::construct)
    }
    /// Original createWindowContext(Display, int, Bundle), with its original
    /// argument check and the same five construction steps as the other overload.
    pub fn create_on_display(context: &NativeApplicationContext,
        display: Option<native_display_client::Display>, window_type: i32,
        options: Option<crate::native_bundle_object::BundleReference>) -> Result<Self, CallbackFailure> {
        context.create_window_context_on_display(display, window_type, options, Self::construct)
    }
    fn construct(base: NativeApplicationContext, token: Arc<WindowTokenClient>,
        window_type: i32, options: Option<crate::native_bundle_object::BundleReference>)
        -> Result<(Arc<Facet>, Self), CallbackFailure> {
        let lifetime = Arc::new(Mutex::new(Lifetime { roots: 0, internal: 0, finalized: false, outward: Vec::new() }));
        let object = Arc::new_cyclic(|same| Object {
            base: Arc::new(base), window_type, options,
            callbacks: Default::default(), manager: OnceCell::new(),
            controller: OnceCell::new(),
            facet: Arc::new(Facet { object: same.clone(), _lifetime: lifetime.clone() }),
            lifetime,
        });
        let root = Self::from_object(object);
        // createWindowContextWindowManager(this) queries this actual base's
        // mToken; its resident mContext is inward, not a root back into itself.
        let facet = root.object().facet.clone();
        let context: Arc<dyn crate::native_window_manager_impl::WindowManagerContext> = facet.clone();
        root.object().manager.set(crate::native_window_manager_impl::WindowManagerImpl::new(
            &context, root.object().base.window_context_token()))
            .unwrap_or_else(|_| unreachable!("one constructor-issued WindowManager"));
        // Original constructor completes mWindowManager before obtaining the
        // same WindowTokenClient and constructing its controller.
        root.object().controller.set(WindowContextController::new(token))
            .unwrap_or_else(|_| unreachable!("one constructor-issued WindowContextController"));
        Ok((facet, root))
    }
    fn from_object(object: Arc<Object>) -> Self {
        Self::from_rooted_object(object, false).expect("new WindowContext has no retired members")
    }
    // Only genuine new outward admission may acquire original callback sources
    // and fail. Existing Reference clones retain the SAME OutwardRoot Arc.
    fn try_from_object(object: Arc<Object>, finalizer: bool) -> Result<Option<Self>,CallbackFailure> {
        object.callbacks.with_callback_lock(|| {
        let callbacks=Self::acquire_callback_roots(&object)?;
        let Some(guard)=Self::publish_root(object.clone(),callbacks,finalizer) else{return Ok(None);};
        let current=Self::acquire_callback_roots(&object)?;
        Self::reconcile_callback_roots(&guard,current);
        Ok(Some(Self::adopt_root(guard)))
        })
    }
    fn acquire_callback_roots(object:&Arc<Object>)
        ->Result<Vec<Arc<crate::native_component_callbacks_controller::CallbackLease>>,CallbackFailure>{
        // This is existing retained metadata, NOT Core get/toArray/dispatch.
        let records=Arc::new(object.callbacks.root_snapshot());let mut roots=Vec::with_capacity(records.len());
        for record in records.iter(){
            match record.retained_root().map_or_else(||record.rooted(),Ok){
                Ok(root)=>roots.push(root),
                Err(failure)=>return Err(failure)
            }
        }Ok(roots)
    }
    fn admitted_callback_roots(object:&Object)
        ->Vec<Arc<crate::native_component_callbacks_controller::CallbackLease>>{
        object.callbacks.root_snapshot().iter().map(|record|record.retained_root()
            .expect("already-rooted WindowContext retains each registered callback source")).collect()
    }
    // The constructor's list is empty. All other callers already own a whole
    // outward WindowContext, including H119/finalizer. They clone only admitted
    // metadata: no Core operation, MAIN admission or newly fallible Android API.
    fn from_rooted_object(object:Arc<Object>,finalizer:bool)->Option<Self>{
        object.callbacks.with_callback_lock(||{
            let callbacks=Self::admitted_callback_roots(&object);
            let guard=Self::publish_root(object.clone(),callbacks,finalizer)?;
            let current=Self::admitted_callback_roots(&object);
            Self::reconcile_callback_roots(&guard,current);
            Some(Self::adopt_root(guard))
        })
    }
    fn publish_root(object:Arc<Object>,callbacks:Vec<Arc<crate::native_component_callbacks_controller::CallbackLease>>,
        finalizer:bool)->Option<Arc<OutwardRoot>>{
        let guard = Arc::new(OutwardRoot { object, callbacks: Mutex::new(callbacks),
            counted: std::sync::atomic::AtomicBool::new(false) });
        {
            let mut lifetime = guard.object.lifetime.lock().unwrap();
            if lifetime.finalized && !finalizer { return None; }
            lifetime.retain();
            guard.counted.store(true, std::sync::atomic::Ordering::Relaxed);
            lifetime.outward.retain(|reference| reference.strong_count() != 0);
            lifetime.outward.push(Arc::downgrade(&guard));
        }
        // Registering a callback also adds its original strong lease to every
        // already-issued guard. Recheck after publication to cover a registration
        // between the first snapshot and publication of this particular guard.
        Some(guard)
    }
    fn reconcile_callback_roots(guard:&Arc<OutwardRoot>,
        current:Vec<Arc<crate::native_component_callbacks_controller::CallbackLease>>){
        let mut retired = Vec::new();
        guard.object.callbacks.with_records(|records| {
            let mut roots = guard.callbacks.lock().unwrap();
            let mut index = 0;
            while index < roots.len() {
                if records.iter().any(|record| roots[index].is_record(record)) { index += 1; }
                else { retired.push(roots.remove(index)); }
            }
            for root in current {
                let registered = records.iter().find(|record| root.is_record(record));
                if let Some(record) = registered {
                    if !roots.iter().any(|root| root.is_record(record)) { roots.push(root); continue; }
                }
                retired.push(root);
            }
        });
        drop(retired);
    }
    fn adopt_root(guard:Arc<OutwardRoot>)->Self{
        Self { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(guard).cast(), retain, release,
        )) } }
    }
    fn object(&self) -> &Object {
        // Only this allocating owner issues and interprets this representation.
        unsafe { &(*self.reference.as_ptr().cast::<OutwardRoot>()).object }
    }
    /// Same actual object root for an escaping platform/API consumer.
    pub fn reference(&self) -> Reference { self.reference.clone().into_reference() }
    /// Original inherited getBaseContext. It does not substitute Service or APP.
    pub fn base(&self) -> &NativeApplicationContext { &self.object().base }
    /// Engine.getDisplayContext's escaping value retains this original outer
    /// WindowContext through the last foreign view release, not just its base.
    pub fn context_view(&self) -> native_application_abi::Context {
        self.object().base.for_window_context_attach(self.reference.clone())
    }
    /// Same WindowContext's private member projection and outward-root operation.
    /// The API return still owns its ordinary root until the SDK caller explicitly
    /// stores the inward member. No Context/WindowToken/callback state is copied.
    pub fn inward_view(&self) -> WindowContextInwardReference {
        let object = unsafe { (*self.reference.as_ptr().cast::<OutwardRoot>()).object.clone() };
        object.lifetime.lock().unwrap().internal += 1;
        let reference = unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(InwardRoot { object })).cast(), retain_inward, release_inward,
        )) };
        let context = unsafe { &*reference.as_ptr().cast::<InwardRoot>() }.object.base
            .for_window_context_attach(reference.clone());
        WindowContextInwardReference { context, object: reference, promote: promote_inward }
    }
    /// Original registerComponentCallbacks. The callback's public argument roots
    /// it until all current outward guards have acquired the same strong object.
    /// # Safety
    /// Callback's nullable declaration/source tails are borrowed live canonical
    /// metadata for this synchronous admission, with matching object/code slots.
    pub unsafe fn register_component_callbacks(&self, callback: native_application_client::MemoryCallbacks<'_>)->Result<(),CallbackFailure> {
        self.object().register_component_callbacks(callback)
    }
    /// Removes the original registered callback selected by its existing identity.
    /// The same WindowContext remains rooted through controller removal, callback
    /// source retirement, original failure and every foreign release RETURN.
    pub fn unregister_component_callbacks(&self, identity: u64)->Result<(),CallbackFailure> {
        self.object().unregister_component_callbacks(identity)
    }
    /// Original Context.getSystemService(WINDOW_SERVICE) returns this manager,
    /// rather than ContextImpl's independent CachedServiceFetcher manager.
    pub fn window_manager(&self)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure> {
        self.object().manager.get().expect("constructor installed manager").reference(None)
    }
    /// Original explicit release remains repeatable: only successful controller
    /// detach changes its state, and destroy follows it without a new finally.
    pub fn release(&self) -> Result<(), CallbackFailure> { self.object().release() }
    /// Original destroy clears callbacks before scheduling base final cleanup.
    pub fn destroy(&self) -> Result<(), CallbackFailure> { self.object().destroy() }
}
impl Object {
    unsafe fn register_component_callbacks(&self, callback: native_application_client::MemoryCallbacks<'_>)->Result<(),CallbackFailure> {
        self.callbacks.with_callback_lock(|| {
        let (_record, original) = self.callbacks.register_inward(callback)?;
        let outward = {
            let mut lifetime = self.lifetime.lock().unwrap();
            lifetime.outward.retain(|guard| guard.strong_count() != 0);
            lifetime.outward.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        for guard in outward {
            // The public argument remains rooted even if another thread has
            // already unregistered it. Do not reattach a stale member root.
            let mut accepted = Some(original.clone());
            self.callbacks.with_records(|records| {
                if records.iter().any(|record| accepted.as_ref().unwrap().is_record(record)) {
                    guard.callbacks.lock().unwrap().push(accepted.take().unwrap());
                }
            });
            drop(accepted);
        }
        // The original argument/temporary is released outside both storage locks.
        drop(original);Ok(())
        })
    }
    fn unregister_component_callbacks(&self, identity: u64)->Result<(),CallbackFailure> {
        self.callbacks.with_callback_lock(|| {
            if let Some(record) = self.callbacks.take_first(identity)? {
                self.retire_callback_roots(std::slice::from_ref(&record));
                drop(record);
            }Ok(())
        })
    }
    fn retire_callback_roots(&self,
        removed: &[Arc<crate::native_component_callbacks_controller::CallbackRecord>]) {
        let outward = {
            let mut lifetime = self.lifetime.lock().unwrap();
            lifetime.outward.retain(|guard| guard.strong_count() != 0);
            lifetime.outward.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        for guard in outward {
            let mut retired = Vec::new();
            {
                let mut roots = guard.callbacks.lock().unwrap();
                let mut index = 0;
                while index < roots.len() {
                    if removed.iter().any(|record| roots[index].is_record(record)) {
                        retired.push(roots.remove(index));
                    } else { index += 1; }
                }
            }
            drop(retired);
        }
    }
    fn release(&self) -> Result<(), CallbackFailure> {
        self.controller.get().expect("original constructor completed controller").detach_if_needed()?;
        self.destroy()
    }
    fn destroy(&self) -> Result<(), CallbackFailure> {
        self.callbacks.with_callback_lock(|| {
            let removed = self.callbacks.take_all()?;
            self.retire_callback_roots(&removed);
            drop(removed);Ok::<_,CallbackFailure>(())
        })?;
        // The calling whole WindowContext root remains live through this H119
        // enqueue; schedule_context_cleanup acquires that exact outer reference.
        unsafe { self.base.destroy_window_context() }
    }
}
impl Facet {
    fn try_root(&self) -> Result<Option<WindowContext>,CallbackFailure> {
        match self.object.upgrade(){Some(object)=>WindowContext::try_from_object(object,false),None=>Ok(None)}
    }
    fn root(&self) -> Result<WindowContext, CallbackFailure> {
        self.try_root()?.ok_or_else(|| boundary("actual WindowContext was released"))
    }
    fn call<R>(&self, action: impl FnOnce(&Object) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let root = self.root()?;
        action(root.object())
    }
}
// These callbacks implement the original Context.createWindowContext API's
// object lifetime, not an independently exported non-API construction bridge.
// API: M:android.content.Context#createWindowContext(int,android.os.Bundle)
unsafe extern "C" fn retain(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<OutwardRoot>());
}
// API: M:android.content.Context#createWindowContext(int,android.os.Bundle)
unsafe extern "C" fn release(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<OutwardRoot>()));
}
impl Drop for OutwardRoot {
    fn drop(&mut self) {
        if !self.counted.load(std::sync::atomic::Ordering::Relaxed) { return; }
        let finalize = self.object.lifetime.lock().unwrap().retire();
        if finalize { finalize_object(&self.object); }
        // Field order retires the object first, then the actual callback roots.
        // CallbackLease keeps its resident code source through foreign release RETURN.
    }
}
impl Drop for InwardRoot {
    fn drop(&mut self) {
        let finalize = {
            let mut lifetime = self.object.lifetime.lock().unwrap();
            lifetime.internal -= 1;
            if lifetime.internal != 0 || lifetime.roots != 0 || lifetime.finalized { false }
            else { lifetime.finalized = true; true }
        };
        if finalize { finalize_object(&self.object); }
    }
}
fn finalize_object(object: &Arc<Object>) {
        if let Err(original) = object.release() {
            // Original Daemons.doFinalize catch over the SAME Throwable. No
            // substitute exception or extra resident finalizer thread is added.
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&original) {
                // SAFETY: original owns this immutable borrowed readout and its
                // printing/code leases until the synchronous log call returns.
                // The same Object Arc remains live throughout finalization; the
                // logger's scoped print target is not published by its formatter.
                let _ = unsafe { native_system::log_error_with_exception(
                    &"Uncaught exception thrown by finalizer".to_utf16_vec(), readout) };
            } else {
                native_system::log_error_record(
                    &"Native WindowContext finalizer error has no original Throwable readout"
                        .to_utf16_vec());
            }
        }
}
// API: M:android.content.Context#createWindowContext(android.view.Display,int,android.os.Bundle)
unsafe extern "C" fn retain_inward(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<InwardRoot>());
}
// API: M:android.content.Context#createWindowContext(android.view.Display,int,android.os.Bundle)
unsafe extern "C" fn release_inward(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<InwardRoot>()));
}
// API: M:android.content.Context#createWindowContext(android.view.Display,int,android.os.Bundle)
unsafe extern "C" fn promote_inward(data: *const std::ffi::c_void,
    present:*mut bool,output: *mut native_application_abi::Context) -> *mut std::ffi::c_void {
    let object = (*data.cast::<InwardRoot>()).object.clone();
    match WindowContext::try_from_object(object,false){
        Ok(Some(root))=>{output.write(root.context_view());present.write(true);std::ptr::null_mut()},
        Ok(None)=>{present.write(false);std::ptr::null_mut()},
        Err(failure)=>failure.into_owned_handle(),
    }
}
impl WindowOuterContext for Facet {
    fn window_manager_reference(&self)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure> {
        self.root()?.window_manager()
    }
    fn context_reference(self: Arc<Self>) -> Reference {
        // This API is invoked only while the caller ALREADY retains this outer
        // class. The finalizer's ContextImpl.destroy has that last live root as
        // well; H119 may retain it even after ordinary WeakReference promotions
        // have been retired. No unrooted WindowToken callback uses this path.
        let object = self.object.upgrade().expect("caller retains this actual WindowContext");
        // H119 may retain the still-live finalizer object without re-enabling
        // ordinary weak promotion or scheduling another finalization.
        let root = WindowContext::from_rooted_object(object, true)
            .expect("already-rooted callback/finalizer retains its registered objects");
        root.reference.into_reference()
    }
    fn attach_to_display_area(&self) -> Result<(), CallbackFailure> {
        self.call(|object| object.controller.get().expect("original constructor completed controller")
            .attach_to_display_area(object.window_type,
            object.base.get_display_id().map_err(boundary)?, object.options.as_ref()))
    }
}
impl WindowTokenContext for Facet {
    fn acquire_original_object(&self) -> Result<ContextObjectRoot, CallbackFailure> {
        Ok(self.try_root()?.map_or(ContextObjectRoot::Released,
            |root| ContextObjectRoot::Reference(root.reference())))
    }
    fn window_token_context_kind(&self) -> WindowTokenContextKind { WindowTokenContextKind::WindowContext }
    fn is_input_method_service(&self) -> bool { false }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        self.call(|object| object.base.get_display_id().map_err(boundary))
    }
    fn update_display(&self, id: i32) -> Result<(), CallbackFailure> {
        self.call(|object| object.base.update_display(id))
    }
    fn dispatch_configuration_changed(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        self.call(|object| object.callbacks.dispatch_configuration_changed(configuration))
    }
    fn resource_configuration_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.call(|object| object.base.resource_configuration_text())
    }
    fn destroy(&self) -> Result<(), CallbackFailure> { self.call(Object::destroy) }
}
impl crate::native_window_manager_impl::WindowManagerContext for Facet {
    fn with_metrics_configuration(&self,
        read: &mut dyn FnMut(&crate::native_configuration::ConfigurationReference)
            -> crate::native_window_manager_impl::MetricsConfiguration)
        -> Result<crate::native_window_manager_impl::MetricsConfiguration, CallbackFailure> {
        self.call(|object| crate::native_window_manager_impl::WindowManagerContext::with_metrics_configuration(
            object.base.as_ref(), read))
    }
    fn metrics_token(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        self.call(|object| crate::native_window_manager_impl::WindowManagerContext::metrics_token(object.base.as_ref()))
    }
    fn metrics_display_id(&self) -> Result<i32, CallbackFailure> {
        self.call(|object| object.base.get_display_id().map_err(boundary))
    }
    fn object_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        self.root().map(|root| Some(root.reference()))
    }
    fn root_view_context(self: Arc<Self>) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        let root = self.root()?;
        let base = root.object().base.clone().inflation_context();
        Ok(Arc::new(ViewFacet { base, context: self, _root: Some(root) }))
    }
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.call(|object| object.base.get_display_no_verify().map_err(boundary))
    }
    fn user_id(&self) -> i32 {
        self.root().expect("WindowManager's reference retains its actual Context").base().user_id() as i32
    }
    fn window_provider(&self) -> Option<&dyn crate::native_window_manager_impl::WindowProviderTypeCheck> { Some(self) }
}
impl crate::native_window_manager_impl::WindowProviderTypeCheck for Facet {
    fn assert_window_type_matches(&self, window_type: i32) -> Result<(), CallbackFailure> {
        self.call(|object| {
            if (1000..=1999).contains(&window_type) || object.window_type == window_type { return Ok(()); }
            let original = native_throwable_sdk::illegal_argument_message(Some(
                &format!("Window type mismatch. Window Context's window type is {}, while LayoutParams' type is set to {window_type}. Please create another Window Context via createWindowContext(getDisplay(), {window_type}, null) to add window with type:{window_type}", object.window_type)
                    .to_utf16_vec()));
            // WindowProviderService.isWindowProviderService reads this same
            // original Bundle only AFTER constructing the mismatch exception.
            let provider = match &object.options {
                Some(options) => options.get_boolean("android.windowContext.isWindowProviderService", false)?,
                None => false,
            };
            if !provider { return Err(original); }
            crate::native_strictmode_runtime::NativeStrictMode::on_incorrect_context_used(
                "WindowContext's window type must match type in WindowManager.LayoutParams",
                native_binder_failure_sdk::callback_failure_local_exception(original))
        })
    }
}

struct ViewFacet {
    base: Arc<dyn crate::native_view::ViewContext>,
    // The cached inflater's mContext is an inward same-object facet, while an
    // outward View/manager facet carries its ordinary whole WindowContext root.
    context: Arc<Facet>,
    // Last: retained SAME WindowContext for the outward case only.
    _root: Option<WindowContext>,
}
impl ViewFacet {
    fn root(&self) -> Result<WindowContext, CallbackFailure> {
        match self._root.as_ref() { Some(root) => Ok(root.clone()), None => self.context.root() }
    }
}
macro_rules! inherited {
    ($($name:ident -> $result:ty;)*) => {$(
        fn $name(&self) -> Result<$result, CallbackFailure> { self.base.$name() }
    )*};
}
impl crate::native_view_configuration::ConfigurationContext for ViewFacet {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        self.base.assert_configuration_context(method)
    }
    unsafe fn configuration_resources(&self) -> Result<native_system_resources_client::Resources, CallbackFailure> {
        self.base.configuration_resources()
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> { self.base.configuration_display_id() }
}
impl crate::native_view::ViewContext for ViewFacet {
    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        unsafe { self.base.start_activity(intent) }
    }

    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{self.base.sensor_manager(create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{self.base.user_id()}
fn window_manager_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{self.root()?.window_manager().map(|manager|Some(unsafe{manager.sdk_reference()}))}
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.base.display()}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.base.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{self.base.search_manager()}
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{self.base.app_widget_manager()}
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.base.autofill_manager()
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.base.text_classification_settings()
    }
    fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure> {
        self.base.accessibility_manager()
    }
    fn application_context_sdk(&self)
        -> Result<Option<native_application_abi::ApplicationContextResult>,CallbackFailure> {
        self.base.application_context_sdk()
    }
    fn retained_context(&self) -> Result<SharedReference, CallbackFailure> {
        self.root().map(|root| root.reference.clone())
    }
    unsafe fn layout_inflater_reference(&self) -> Result<Reference, CallbackFailure> {
        // WindowContext overrides WINDOW_SERVICE only. Its inherited inflater
        // query reaches this SAME base ContextImpl's CachedServiceFetcher and
        // original outer Context, rather than an Application or Activity cache.
        let root = self.root()?;
        let inward: Arc<dyn crate::native_view::ViewContext> = Arc::new(ViewFacet {
            base: self.base.clone(), context: root.object().facet.clone(), _root: None,
        });
        // Cache -> inflater -> mContext is inward; reference() roots the SAME
        // WindowContext for every real escaping inflater and its release return.
        root.base().layout_inflater_for_outer(inward)?.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self) -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, CallbackFailure> {
        self.base.wallpaper_manager()
    }
    inherited! {
        content_resolver -> native_application_abi::ContentResolver;
        package_name -> Option<Vec<u16>>;
        base_package_name -> Option<Vec<u16>>;
        op_package_name -> Option<Vec<u16>>;
        next_autofill_id -> i32;
        main_thread_handler -> Option<native_handler_runtime::Handler>;
        package_manager -> Option<native_package_manager_reference::PackageManagerReference>;
        application_package_manager -> Option<crate::native_context_impl::NativeContextPackageManager>;
        input_method_manager -> Option<crate::native_input_method_manager_reference::InputMethodManagerReference>;
        input_method_manager_sdk -> Option<native_input_method_manager_client::InputMethodManager>;
        is_configuration_context -> bool;
        application_target_sdk -> i32;
        application_flags -> u32;
        is_restricted -> bool;
        can_load_unsafe_resources -> bool;
        autofill_compatibility_enabled -> bool;
        back_activity_info -> Option<Option<(bool, bool)>>;
        application_predictive_back_enabled -> bool;
        content_capture_options -> Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>;
        accessibility_constructor_context -> Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>;
    }
    fn update_display(&self, id: i32) -> Result<(), CallbackFailure> { self.base.update_display(id) }
    fn default_theme_resource(&self, id: u32) -> Result<u32, CallbackFailure> { self.base.default_theme_resource(id) }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        crate::native_context_theme_wrapper::InflationThemeContext::new(self, resource)
            .map(|context| context as Arc<dyn crate::native_view::ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> { self.base.assert_layout_inflater_context() }
    unsafe fn view_resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> { self.base.view_resources() }
    unsafe fn view_theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> { self.base.view_theme() }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> { self.base.accessibility_enabled() }
}
fn boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}
