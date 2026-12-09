// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ComponentCallbacksController: one Core list, original monitor and whole old batch.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::{MemoryCallbackParts, MemoryCallbacks};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_array_list;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};
type Result<T> = std::result::Result<T, CallbackFailure>;
type Memory = unsafe extern "C" fn(*const c_void) -> *mut c_void;
type Trim = unsafe extern "C" fn(*const c_void, i32) -> *mut c_void;
type Configuration = unsafe extern "C" fn(*const c_void,
    *const native_configuration_client::Configuration) -> *mut c_void;

/// Original nullable mComponentCallbacks. All list algorithms remain in CoreOj.
pub struct Controller { monitor: Monitor, callbacks: Mutex<Option<Arc<crate::native_array_list::ArrayList>>> }
struct Callback {
    object: SharedReference, low_memory: Memory, trim_memory: Option<Trim>, configuration: Configuration,
}
/// Same registered object and its declaring metadata; not another callback collection.
pub struct CallbackRecord {
    original_identity: u64,
    callback: Callback,
    inward: Option<SourceBinding>,
    application: Option<SourceBinding>,
    root: Mutex<Weak<CallbackLease>>,
    // Independent image survives every APP payload/member/metadata release RETURN.
    _code: SharedReference,
}
struct Sources {
    _application: Option<SharedReference>,
}
/// Actual callback invoke data is separate from its enclosing full source.
pub struct CallbackLease {
    object: SharedReference,
    _sources: Sources,
    // Temporary dispatch leases do not replace the stable published Window
    // anchor. Keep it alive if its last external guard retires during this batch.
    _anchor: Option<Arc<CallbackLease>>,
    record: Arc<CallbackRecord>,
}
/// Original fresh callback array plus ALL its admitted sources until batch/CF RETURN.
pub struct CallbackSnapshot {
    roots: Vec<Arc<CallbackLease>>,
    elements: Vec<Option<Arc<crate::native_array_list::Element>>>,
}
impl CallbackSnapshot {
    /// Borrows the fixed old batch. Reentrant registration never changes this sequence.
    pub fn roots(&self) -> &[Arc<CallbackLease>] { &self.roots }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
impl CallbackRecord {
    /// Pure resident bookkeeping for an already admitted outward root; no APP call.
    pub fn retained_root(&self) -> Option<Arc<CallbackLease>> {
        self.root.lock().unwrap().upgrade()
    }
    /// Admit this same original payload and its current enclosing source.
    /// A failed producer is an escaping failure, never a skipped callback.
    pub fn rooted(self: &Arc<Self>) -> Result<Arc<CallbackLease>> {
        let prior = self.retained_root();
        let object = match &prior {
            Some(prior) => prior.object.clone(),
            None => match &self.inward {
                Some(binding) => binding.rooted_shared().ok_or_else(|| boundary(
                    "registered callback lost its original matched payload root"))?,
                None => self.callback.object.clone(),
            },
        };
        let mut lease = CallbackLease { object, _sources: Sources { _application: None },
            _anchor: prior.clone(),
            record: self.clone() };
        let result = lease.admit_sources();
        result?;
        let lease = Arc::new(lease);
        if prior.is_none() { *self.root.lock().unwrap() = Arc::downgrade(&lease); }
        Ok(lease)
    }
}
impl CallbackLease {
    fn admit_sources(&mut self) -> Result<()> {
        if let Some(application) = &self.record.application {
            self._sources._application = Some(application.rooted_shared().ok_or_else(|| boundary(
                "registered callback lost its original enclosing Application source"))?);
        }
        Ok(())
    }
    /// Compares this matched lease with the registered record, not a capability address.
    pub fn is_record(&self, record: &Arc<CallbackRecord>) -> bool { Arc::ptr_eq(&self.record, record) }
    fn configuration(&self, configuration: &crate::native_configuration::ConfigurationReference) -> Result<()> {
        let view = configuration.sdk_reference();
        result(unsafe { (self.record.callback.configuration)(self.object.as_ptr(), &view) })
    }
    fn memory(&self, level: Option<i32>) -> Result<()> {
        let outcome = match level {
            None => unsafe { (self.record.callback.low_memory)(self.object.as_ptr()) },
            Some(level) => match self.record.callback.trim_memory {
                Some(trim) => unsafe { trim(self.object.as_ptr(), level) }, None => return Ok(()),
            },
        };
        result(outcome)
    }
}
impl Default for Controller {
    fn default() -> Self { Self { monitor: Monitor::new(), callbacks: Mutex::new(None) } }
}
impl Controller {
    /// Same original mLock for mutation, metadata publication and strong batch capture.
    /// No native storage loan may span a foreign operation or final release.
    pub fn with_callback_lock<R>(&self, body: impl FnOnce() -> R) -> R {
        let _monitor = self.monitor.enter(); body()
    }
    fn list(&self) -> Option<Arc<crate::native_array_list::ArrayList>> {
        self.callbacks.lock().unwrap().clone()
    }
    fn list_for_add(&self) -> Arc<crate::native_array_list::ArrayList> {
        if let Some(list) = self.list() { return list; }
        let list = crate::native_array_list::ArrayList::new();
        *self.callbacks.lock().unwrap() = Some(list.clone()); list
    }
    /// Metadata-only counterpart for a native outward-root publication.
    /// This is NOT Android snapshot/toArray/get and never replaces their failure contract.
    pub fn root_snapshot(&self) -> Vec<Arc<CallbackRecord>> {
        let _monitor = self.monitor.enter();
        self.list().map(|list| list.retained_elements().iter()
            .map(|element| record(element)).collect()).unwrap_or_default()
    }
    /// Inspect original registered lifetime records without another list authority.
    /// Only native lifetime bookkeeping may be performed by inspect.
    pub fn with_records<R>(&self, inspect: impl FnOnce(&[Arc<CallbackRecord>]) -> R) -> R {
        let _monitor = self.monitor.enter();
        let records = self.root_snapshot(); inspect(&records)
    }
    /// Original strong ordinary registration, preserving duplicates/add failure prefix.
    /// # Safety
    /// All callback slots and borrowed nullable tails are valid for this synchronous
    /// admission; the original resident payload and its independent code are paired.
    pub unsafe fn register(&self, callback: MemoryCallbacks<'_>) -> Result<()> {
        let record = captured(callback.into_owner_parts(), false);
        let _monitor = self.monitor.enter();
        self.list_for_add().add(Some(element(record)))?; Ok(())
    }
    /// Matched WindowContext member store. Its caller publishes the returned strong
    /// lease into every already issued outward root before retiring the argument.
    /// # Safety
    /// Same descriptor contract as register; inward binding promotes this SAME
    /// callback invoke allocation, never its Application/source envelope.
    pub unsafe fn register_inward(&self, callback: MemoryCallbacks<'_>)
        -> Result<(Arc<CallbackRecord>, Arc<CallbackLease>)> {
        let callback = callback.into_owner_parts();
        let original = SharedReference::from_owned(callback.object.clone());
        let record = captured(callback, true);
        let _monitor = self.monitor.enter();
        // Original list construction precedes add; an add failure leaves it allocated.
        let list = self.list_for_add();
        let mut lease = CallbackLease { object: original,
            _sources: Sources { _application: None },
            _anchor: None, record: record.clone() };
        if let Err(cause) = lease.admit_sources() {
            return Err(cause);
        }
        let lease = Arc::new(lease);
        *record.root.lock().unwrap() = Arc::downgrade(&lease);
        list.add(Some(element(record.clone())))?;
        Ok((record, lease))
    }
    /// First-match ArrayList.remove(Object), retaining the removed record outside storage.
    pub fn take_first(&self, identity: u64) -> Result<Option<Arc<CallbackRecord>>> {
        let _monitor = self.monitor.enter();
        let Some(list) = self.list() else { return Ok(None); };
        if list.size() == 0 { return Ok(None); }
        let index = list.index_of(&mut |value| Ok(value.map_or(false,
            |value| record(value).original_identity == identity)))?;
        if index < 0 { return Ok(None); }
        Ok(list.remove(index)?.map(|element| record(&element)))
    }
    /// Removes the first duplicate without cancelling already captured callbacks.
    pub fn unregister(&self, identity: u64) -> Result<()> { drop(self.take_first(identity)?); Ok(()) }
    /// Clear's retained values are lifetime metadata, not a second Android snapshot.
    pub fn take_all(&self) -> Result<Vec<Arc<CallbackRecord>>> {
        let _monitor = self.monitor.enter();
        let Some(list) = self.list() else { return Ok(Vec::new()); };
        let retained = self.root_snapshot(); list.clear()?; Ok(retained)
    }
    /// Retains the allocated original list and releases callbacks outside its monitor.
    pub fn clear_callbacks(&self) -> Result<()> { drop(self.take_all()?); Ok(()) }
    /// Original fresh toArray batch, admitted completely before the first callback.
    pub fn snapshot(&self) -> Result<Arc<CallbackSnapshot>> {
        let _monitor = self.monitor.enter();
        let elements = match self.list() {
            Some(list) if list.size() != 0 => list.to_array()?,
            _ => Vec::new(),
        };
        let mut snapshot = CallbackSnapshot { roots: Vec::with_capacity(elements.len()), elements };
        for index in 0..snapshot.elements.len() {
            let retained = snapshot.elements[index].as_ref().expect("registered callback is nonnull");
            match record(retained).rooted() {
                Ok(root) => snapshot.roots.push(root),
                Err(cause) => return Err(cause),
            }
        }
        Ok(Arc::new(snapshot))
    }
    /// Delivers the same mutable Configuration, not a recreated value.
    pub fn dispatch_configuration_changed(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<()> {
        let snapshot = self.snapshot()?;
        for callback in snapshot.roots() {
            callback.configuration(configuration)?;
        }
        Ok(())
    }
    /// Original low-memory snapshot order and first escaping failure.
    pub fn dispatch_low_memory(&self) -> Result<()> { self.dispatch_memory(None) }
    /// Original signed trim level, only for actual ComponentCallbacks2.
    pub fn dispatch_trim_memory(&self, level: i32) -> Result<()> { self.dispatch_memory(Some(level)) }
    fn dispatch_memory(&self, level: Option<i32>) -> Result<()> {
        let snapshot = self.snapshot()?;
        for callback in snapshot.roots() {
            callback.memory(level)?;
        }
        Ok(())
    }
}
unsafe fn captured(callback: MemoryCallbackParts<'_>, inward: bool) -> Arc<CallbackRecord> {
    let callback_identity=callback.original_identity;
    let code = SharedReference::from_owned(callback.code_source.clone());
    let binding = if inward { callback.inward_binding.cloned() } else { None };
    let application = callback.source_binding.cloned();
    let object = binding.as_ref().map(|binding| SharedReference::from_owned(binding.reference().clone()));
    let original = callback.object;
    let callback = Callback { object: object.unwrap_or_else(|| SharedReference::from_owned(original.clone())),
        low_memory: callback.low_memory, trim_memory: callback.trim_memory,
        configuration: callback.configuration };
    drop(original);
    Arc::new(CallbackRecord { callback, inward: binding, application,
        original_identity: callback_identity, root: Mutex::new(Weak::new()), _code: code })
}
fn record(element: &crate::native_array_list::Element) -> Arc<CallbackRecord> {
    // Only this controller inserts these Frame-issued metadata elements.
    let data = element.as_reference().as_ptr().cast::<CallbackRecord>();
    unsafe { Arc::increment_strong_count(data); Arc::from_raw(data) }
}
fn element(record: Arc<CallbackRecord>) -> Arc<crate::native_array_list::Element> {
    let identity = record.original_identity;
    let object = unsafe { Reference::from_raw_parts(Arc::into_raw(record).cast(), retain_record, release_record) };
    // The actual transport allocation/destructors are resident Framework; its
    // record independently holds the real APP code, never a no-op substitute.
    unsafe { crate::native_array_list::Element::new_with_original_identity(object,  identity) }
}
// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks)
unsafe extern "C" fn retain_record(data: *const c_void) { Arc::increment_strong_count(data.cast::<CallbackRecord>()); }
// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks)
unsafe extern "C" fn release_record(data: *const c_void) { drop(Arc::from_raw(data.cast::<CallbackRecord>())); }
fn result(error: *mut c_void) -> Result<()> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
