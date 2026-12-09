// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Sole process-shared SharedPreferencesImpl state and algorithm owner.

#![deny(missing_docs)]
#![deny(warnings)]

#[cfg(native_framework_libcore)]
use crate::native_count_down_latch::CountDownLatch;
#[cfg(not(native_framework_libcore))]
use native_count_down_latch_client::CountDownLatch;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_application_abi::{SharedReference, fields::{PayloadCapture, PayloadCaptureStatus, PhysicalPayloadPin}};
mod exception;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use xml::common::XmlVersion;
use xml::reader::{EventReader, XmlEvent as ReaderEvent};
use xml::writer::{EmitterConfig, EventWriter, XmlEvent as WriterEvent};

const MODE_PRIVATE: u32 = 0;
const MODE_MULTI_PROCESS: u32 = 4;
const FILE_MODE: u32 = 0o660;
const DIRECTORY_MODE: u32 = 0o771;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Debug)]
enum Value {
    String(String),
    Long(i64),
    StringSet(Arc<StringSet>),
    Null,
    // XmlUtils.readMapXml accepts types not exposed by this narrow getter API. Keep their
    // validated value tree so a putString commit never deletes an unrelated persisted key.
    Other(XmlNode),
}

impl Value {
    fn java_type(&self) -> &'static str {
        match self {
            Self::String(_) => "java.lang.String",
            Self::Long(_) => "java.lang.Long",
            Self::StringSet(_) => "java.util.HashSet",
            Self::Null => unreachable!("null does not fail a reference cast"),
            Self::Other(node) => match node.tag.as_str() {
                "int" => "java.lang.Integer", "float" => "java.lang.Float",
                "double" => "java.lang.Double", "boolean" => "java.lang.Boolean",
                "map" => "java.util.HashMap", "list" => "java.util.ArrayList",
                "set" => "java.util.HashSet", "byte-array" => "byte[]",
                "string-array" => "java.lang.String[]", "int-array" => "int[]",
                "long-array" => "long[]", "double-array" => "double[]",
                "boolean-array" => "boolean[]",
                _ => unreachable!("only validated XmlUtils values enter the map"),
            },
        }
    }
}

#[derive(Clone, Debug)]
struct XmlNode {
    tag: String,
    attributes: Vec<(String, String)>,
    text: String,
    children: Vec<XmlNode>,
}

#[derive(Debug)]
enum SetValues {
    Strings(Arc<native_core_oj::native_hash_set::string_set::StringSet>),
    // XmlUtils may restore a raw set with other element types. Keep its exact
    // validated tree rather than treating it as a missing/wrong top-level Set.
    // Such raw elements are not implemented by the selected String collection
    // projection; it must fail explicitly instead of dropping/coercing them.
    Other(XmlNode),
}
/// Same original HashSet object stored in SharedPreferencesImpl.mMap. Every
/// getStringSet retains THIS allocation; a getter does not make a private copy.
#[derive(Debug)]
pub struct StringSet { values: Mutex<SetValues> }
impl StringSet {
    fn from_strings(values: Vec<Option<Vec<u16>>>) -> Result<Arc<Self>,CallbackFailure> {
        use native_core_oj::native_hash_set::string_set::StringSet as OriginalSet;
        let values=OriginalSet::from_xml_values(values)?;
        Ok(Arc::new(Self { values: Mutex::new(SetValues::Strings(values)) }))
    }
    fn from_collection(collection:&native_array_set_sdk::StringCollection)->Result<Arc<Self>,CallbackFailure>{
        use native_core_oj::native_hash_set::string_set::StringSet as OriginalSet;
        let values=OriginalSet::for_collection_size(collection.size()?);
        let iterator=collection.iterator()?;
        while iterator.has_next()?{
            values.add(iterator.next()?)?;
        }
        Ok(Arc::new(Self{values:Mutex::new(SetValues::Strings(values))}))
    }
    /// Original Collection element-array read, while the same Set stays live.
    /// No foreign receiver is invoked under this object's native storage lock.
    pub fn copied_strings(&self) -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
        match &*lock(&self.values) {
            SetValues::Strings(values) => Ok(values.copied_values()),
            SetValues::Other(_) => Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "NativeBoundary: restored raw SharedPreferences Set has non-String elements; original collection operations are unpaired"))),
        }
    }
    fn equal(&self, other: &Self) -> Result<bool,native_core_oj::native_integer_hash_map::cursor::CursorError<std::convert::Infallible>> {
        if std::ptr::eq(self, other) { return Ok(true); }
        match (&*lock(&self.values), &*lock(&other.values)) {
            (SetValues::Strings(left), SetValues::Strings(right)) => left.same_elements(right),
            _ => Ok(false),
        }
    }
    /// SAME Core HashSet identity, not the SharedPreferences value holder.
    pub fn original_reference(&self)->Result<native_application_abi::Reference,CallbackFailure>{
        match &*lock(&self.values){
            SetValues::Strings(value)=>Ok(native_core_oj::native_hash_set::sdk_owner::string_reference(value)),
            SetValues::Other(_)=>Err(CallbackFailure::new(exception::Boundary(
                "restored raw Set element API is not paired with the selected String collection"))),
        }
    }
}

struct MemoryState {
    loaded: bool,
    values: HashMap<String, Value>,
    memory_generation: u64,
    disk_writes_in_flight: i32,
    listeners: HashMap<usize, Weak<RegisteredListener>>,
    stat_timestamp: Option<(i64, i64)>,
    stat_size: i64,
    throwable: Option<CallbackFailure>,
}

struct DiskState {
    generation: u64,
}

/// One original SharedPreferencesImpl instance, allocated and operated only by this shared owner.
pub struct SharedPreferences {
    file: PathBuf,
    backup: PathBuf,
    mode: u32,
    memory: Mutex<MemoryState>,
    monitor: native_monitor_client::Monitor,
    disk: Mutex<DiskState>,
}


/// Original register adapter's pure physical provider. It is implemented in
/// the Frame API facade, so the preferences engine has no View/Activity API.
pub trait PreferenceCaptureSource: Send + Sync {
    /// Same declared target only, without complete source, Android callbacks,
    /// APP object borrowing or Throwable construction under MemoryState.
    fn capture(&self) -> PayloadCapture;
}
/// Resident weak-key adapter; source remains alive through its APP releases.
pub struct RegisteredListener {
    callback: native_shared_preferences_abi::PreferenceChangeListener,
    capture: Arc<dyn PreferenceCaptureSource>,
    _source: SharedReference,
    main_handler: native_handler_runtime::Handler,
}
struct PromotedKey {
    actual: SharedReference,
    // Optional same APP-owned capture, e.g. IconObserver's LauncherAppState.
    _app_owner: Option<SharedReference>,
}
#[derive(Clone, Copy)]
enum CaptureProblem { Target(PayloadCaptureStatus), MissingAppOwner, InvalidReply, MissingPin }
struct KeyReceiver { key: Option<PromotedKey> }
// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
unsafe extern "C" fn receive_preference_key(context: *mut c_void, actual: SharedReference,
    app_owner: *const SharedReference) {
    let slot = &mut *context.cast::<KeyReceiver>();
    // The checked registration protocol calls this exactly once on true. The
    // borrowed APP owner is physically retained before its issuer returns.
    debug_assert!(slot.key.is_none());
    slot.key = Some(PromotedKey { actual, _app_owner: app_owner.as_ref().cloned() });
}
impl RegisteredListener {
    fn capture_key(self: &Arc<Self>) -> PendingListener {
        // Capture the immutable required target BEFORE promoting its weak APP
        // key. A successful pin spans the entire key-promotion/receiver window,
        // so the key cannot be accepted first while its target retires in-between.
        // Even failure/partial pins stay intact until outside MemoryState.
        let capture = self.capture.capture();
        let mut slot = KeyReceiver { key: None };
        let alive = unsafe { (self.callback.promote)(self.callback.object.as_ptr(),
            (&mut slot as *mut KeyReceiver).cast(), receive_preference_key) };
        let problem = if alive != slot.key.is_some() {
            Some(CaptureProblem::InvalidReply)
        } else if alive {
            // Only a real live key has a required-source obligation. A dead key
            // is still false, regardless of provisional target capture status.
            if capture.status != PayloadCaptureStatus::Captured {
                Some(CaptureProblem::Target(capture.status))
            } else if !capture.pin.is_present() {
                Some(CaptureProblem::MissingPin)
            } else if self.callback.capture.requires_app_owner
                && slot.key.as_ref().expect("same live key")._app_owner.is_none() {
                Some(CaptureProblem::MissingAppOwner)
            } else { None }
        } else { None };
        PendingListener { key: slot.key, capture: Some(capture), problem, listener: self.clone() }
    }
}
// Every provisional target/partial pin leaves MemoryState, even a false key.
struct PendingListener {
    key: Option<PromotedKey>, capture: Option<PayloadCapture>, problem: Option<CaptureProblem>,
    listener: Arc<RegisteredListener>,
}
impl PendingListener {
    fn complete(mut self) -> Result<Option<Arc<AcceptedListener>>, CallbackFailure> {
        if let Some(problem) = self.problem {
            return Err(capture_failure(problem));
        }
        if self.key.is_none() { return Ok(None); }
        let pin = std::mem::replace(&mut self.capture.as_mut().expect("live valid key captured its target").pin,
            PhysicalPayloadPin::absent());
        let mut source = std::mem::MaybeUninit::uninit();
        let failure = unsafe { pin.complete_into(source.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Some(Arc::new(AcceptedListener { key: self.key.take().expect("same accepted key"),
            _source: unsafe { SharedReference::from_owned(source.assume_init()) }, listener: self.listener.clone() })))
    }
}
fn capture_failure(problem: CaptureProblem) -> CallbackFailure {
    if matches!(problem, CaptureProblem::Target(PayloadCaptureStatus::OutOfMemory)) {
        return native_throwable_sdk::out_of_memory_failure();
    }
    let message = match problem {
        CaptureProblem::Target(PayloadCaptureStatus::TargetRetired) => "accepted preferences key lost its required target",
        CaptureProblem::Target(PayloadCaptureStatus::RequiredContextRetired) => "accepted preferences key lost its required Context",
        CaptureProblem::Target(PayloadCaptureStatus::Unpaired) => "accepted preferences key has no paired physical source",
        CaptureProblem::Target(_) => "accepted preferences key has invalid physical issuer",
        CaptureProblem::MissingAppOwner => "accepted preferences key lost its same APP owner",
        CaptureProblem::InvalidReply => "invalid preferences key capture reply",
        CaptureProblem::MissingPin => "preferences capture returned success without physical pins",
    };
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
// Actual key/APP targets retire before complete support, then the registration's
// code source. Accepted keys survive unregister and queued notify unchanged.
struct AcceptedListener { key: PromotedKey, _source: SharedReference, listener: Arc<RegisteredListener> }
impl AcceptedListener {
    fn notify(self: &Arc<Self>, preferences: &Arc<SharedPreferences>, key: &str) -> Result<(), CallbackFailure> {
        let handle = into_owned_handle(preferences.clone());
        let error = unsafe { (self.listener.callback.on_change)(self.key.actual.as_ptr(),
            handle, key.as_ptr(), key.len(), true) };
        unsafe { release_owned_handle(handle); }
        if error.is_null() { Ok(()) } else { Err(unsafe {
            CallbackFailure::from_owned_handle(error)
        }) }
    }
}
struct KeySnapshot {
    pending: Vec<Option<PendingListener>>, registrations: Vec<Arc<RegisteredListener>>,
    problem: Option<CaptureProblem>,
}
impl KeySnapshot {
    fn capture(memory: &MemoryState) -> Self {
        let mut snapshot = Self { pending: Vec::new(), registrations: Vec::new(), problem: None };
        // All fallible allocation precedes upgrades. A failure stops the same
        // snapshot before any editor/map mutation; factory/drop happen outside.
        if snapshot.pending.try_reserve_exact(memory.listeners.len()).is_err()
            || snapshot.registrations.try_reserve_exact(memory.listeners.len()).is_err() {
            snapshot.problem = Some(CaptureProblem::Target(PayloadCaptureStatus::OutOfMemory));
            return snapshot;
        }
        for weak in memory.listeners.values() {
            if let Some(listener) = weak.upgrade() { snapshot.registrations.push(listener); }
        }
        for listener in &snapshot.registrations {
            let captured = listener.capture_key();
            let problem = captured.problem;
            snapshot.pending.push(Some(captured));
            if problem.is_some() { snapshot.problem = problem; break; }
        }
        snapshot
    }
    fn has_keys(&self) -> bool { self.pending.iter().flatten().any(|value| value.key.is_some()) }
}
struct PendingMemoryCommit {
    // Original accepted values retire before the key/source/code snapshot.
    snapshot: HashMap<String, Value>, keys: Vec<String>,
    keys_snapshot: KeySnapshot, accepted: Vec<Arc<AcceptedListener>>,
    preferences: Arc<SharedPreferences>, generation: u64,
}
impl PendingMemoryCommit {
    fn complete(mut self) -> Result<Arc<MemoryCommitResult>, CallbackFailure> {
        if self.accepted.try_reserve_exact(self.keys_snapshot.pending.len()).is_err() {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        for index in 0..self.keys_snapshot.pending.len() {
            let pending = self.keys_snapshot.pending[index].take().expect("original single key snapshot slot");
            match pending.complete() {
                Ok(Some(accepted)) => self.accepted.push(accepted),
                Ok(None) => {},
                Err(error) => return Err(error),
            }
        }
        Ok(Arc::new(MemoryCommitResult { preferences: self.preferences, generation: self.generation,
            snapshot: self.snapshot, keys: self.keys, listeners: self.accepted,
            written: CountDownLatch::one(),
            committed: std::sync::atomic::AtomicBool::new(false) }))
    }
}
#[derive(Clone)]
enum Modified { Remove, Value(Value) }
/// The original Editor's separate modified-map lock, over the same preferences.
pub struct Editor {
    preferences: Arc<SharedPreferences>,
    monitor: native_monitor_client::Monitor,
    modified: Mutex<HashMap<String, Modified>>,
}
impl Editor {
    /// Original remove stores the Editor sentinel; the preferences map is not yet mutated.
    pub fn remove(&self, key: String) {
        let _monitor = self.monitor.enter();
        lock(&self.modified).insert(key, Modified::Remove);
    }
    /// Original putBoolean changes only this Editor's map.
    pub fn put_boolean(&self, key: String, value: bool) {
        let _monitor = self.monitor.enter();
        let node = XmlNode {
            tag: "boolean".into(), attributes: vec![("name".into(), key.clone()), ("value".into(), value.to_string())],
            text: String::new(), children: Vec::new(),
        };
        lock(&self.modified).insert(key, Modified::Value(Value::Other(node)));
    }
    /// Original putLong changes only this same Editor's modified map.
    pub fn put_long(&self, key: String, value: i64) {
        let _monitor = self.monitor.enter();
        lock(&self.modified).insert(key, Modified::Value(Value::Long(value)));
    }
    /// Original putInt changes only this same Editor's modified map.
    pub fn put_int(&self, key: String, value: i32) {
        let _monitor = self.monitor.enter();
        let node = XmlNode {
            tag: "int".into(), attributes: vec![("name".into(), key.clone()), ("value".into(), value.to_string())],
            text: String::new(), children: Vec::new(),
        };
        lock(&self.modified).insert(key, Modified::Value(Value::Other(node)));
    }
    /// Original Editor.putString modifies this Editor only, before apply/commit.
    pub fn put_string(&self, key: String, value: String) {
        let _monitor = self.monitor.enter();
        lock(&self.modified).insert(key, Modified::Value(Value::String(value)));
    }
    /// Original Editor.putStringSet: enter the SAME mEditorLock before
    /// constructing its new HashSet, then put that independent copy. Later
    /// caller-set mutations cannot change this Editor's accepted modification.
    pub fn put_string_set(&self, key: String, value: Option<&native_array_set_sdk::StringCollection>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let value = match value {
            None => Modified::Remove,
            Some(value) => Modified::Value(Value::StringSet(StringSet::from_collection(value)?)),
        };
        let retired = lock(&self.modified).insert(key, value);
        drop(retired);
        Ok(())
    }
    fn commit_to_memory(&self) -> Result<Arc<MemoryCommitResult>, CallbackFailure> {
        let captured = {
            let _monitor = self.preferences.monitor.enter();
            let mut memory = lock(&self.preferences.memory);
            // Original AOSP commitToMemory increments this before creating
            // the strong key HashSet. A capture failure preserves that prefix.
            memory.disk_writes_in_flight = memory.disk_writes_in_flight.wrapping_add(1);
            let keys_snapshot = KeySnapshot::capture(&memory);
            if keys_snapshot.problem.is_some() {
                Err(keys_snapshot)
            } else {
            let has_listeners = keys_snapshot.has_keys();
            let _editor_monitor = self.monitor.enter();
            let mut modified = lock(&self.modified);
            let mut keys = Vec::new();
            let mut changed = false;
            for (key, modification) in modified.iter() {
                let value = match modification {
                    Modified::Remove => {
                        if memory.values.remove(key).is_none() { continue; }
                        None
                    }
                    Modified::Value(value) => {
                        let equal = match (memory.values.get(key), value) {
                            (Some(Value::String(old)), Value::String(new)) => old == new,
                            (Some(Value::Long(old)), Value::Long(new)) => old == new,
                            (Some(Value::StringSet(old)), Value::StringSet(new)) => match old.equal(new){
                                Ok(equal)=>equal,
                                Err(problem)=>{
                                    // Shed both short data loans, retaining the original
                                    // preferences/editor monitors through Throwable construction.
                                    drop(modified);drop(memory);
                                    return Err(native_core_oj::native_hash_set::sdk_owner::string_iteration_failure(problem));
                                },
                            },
                            (Some(Value::Other(old)), Value::Other(new))
                                if old.tag == "int" && new.tag == "int" =>
                                    old.attribute("value").expect("validated Integer").parse::<i32>().expect("validated Integer")
                                        == new.attribute("value").expect("new Integer").parse::<i32>().expect("new Integer"),
                            (Some(Value::Other(old)), Value::Other(new))
                                if old.tag == "boolean" && new.tag == "boolean" =>
                                    old.attribute("value") == new.attribute("value"),
                            _ => false,
                        };
                        if equal { continue; }
                        Some(value.clone())
                    }
                };
                if let Some(value) = value { memory.values.insert(key.clone(), value); }
                changed = true;
                if has_listeners { keys.push(key.clone()); }
            }
            modified.clear();
            if changed { memory.memory_generation = memory.memory_generation.wrapping_add(1); }
            Ok((memory.memory_generation, memory.values.clone(), keys, keys_snapshot))
            }
        };
        let (generation, snapshot, keys, keys_snapshot) = match captured {
            Ok(captured) => captured,
            Err(keys_snapshot) => {
                let problem = keys_snapshot.problem.expect("capture failure stops original snapshot");
                return Err(capture_failure(problem));
            },
        };
        // Same original transaction has finished. Complete before delivering
        // its MCR; failure preserves the already committed memory/editor prefix.
        PendingMemoryCommit { snapshot, keys, keys_snapshot, accepted: Vec::new(),
            preferences: self.preferences.clone(), generation }.complete()
    }

    /// Original commit: publish memory, enqueue/write disk, await interruptibly,
    /// then notify even on false disk result. An interrupted await returns false
    /// before notification, leaving the already accepted disk work unchanged.
    pub fn commit(&self) -> Result<bool, CallbackFailure> {
        let result = self.commit_to_memory()?;
        result.enqueue_disk_write(true, None)?;
        if result.written.await_interruptibly().is_err() { return Ok(false); }
        result.notify_listeners()?;
        Ok(result.committed.load(std::sync::atomic::Ordering::SeqCst))
    }

    /// Original apply: add the same finisher before queueing on QueuedWork,
    /// notify after normal enqueue without awaiting disk. No new thread is made.
    pub fn apply(&self) -> Result<(), CallbackFailure> {
        let result = self.commit_to_memory()?;
        let waiting = result.clone();
        let finisher = crate::native_queued_work::Work::new(move || {
            // The original awaitCommit catches only InterruptedException.
            let _ = waiting.written.await_interruptibly();
            Ok(())
        });
        crate::native_queued_work::add_finisher(&finisher);
        let completed = result.clone();
        let post_write = Arc::new(move || {
            let _ = completed.written.await_interruptibly();
            crate::native_queued_work::remove_finisher(&finisher);
            Ok(())
        });
        result.enqueue_disk_write(false, Some(post_write))?;
        result.notify_listeners()
    }
}

struct MemoryCommitResult {
    preferences: Arc<SharedPreferences>,
    generation: u64,
    snapshot: HashMap<String, Value>,
    keys: Vec<String>,
    listeners: Vec<Arc<AcceptedListener>>,
    written: CountDownLatch,
    committed: std::sync::atomic::AtomicBool,
}
impl MemoryCommitResult {
    fn enqueue_disk_write(self: &Arc<Self>, synchronous: bool,
        post_write: Option<Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>>) -> Result<(), CallbackFailure> {
        let result = self.clone();
        let write = move || -> Result<(), CallbackFailure> {
            {
                let mut disk = lock(&result.preferences.disk);
                let file_exists = result.preferences.file.exists();
                let mut needs_write = !file_exists;
                if file_exists && disk.generation < result.generation {
                    needs_write = synchronous || {
                        let _monitor = result.preferences.monitor.enter();
                        lock(&result.preferences.memory).memory_generation == result.generation
                    };
                }
                let success = !needs_write || result.preferences.write_snapshot(&result.snapshot)?;
                if needs_write && success { disk.generation = result.generation; }
                result.committed.store(success, std::sync::atomic::Ordering::SeqCst);
                result.written.count_down();
            }
            {
                let _monitor = result.preferences.monitor.enter();
                let mut memory = lock(&result.preferences.memory);
                memory.disk_writes_in_flight = memory.disk_writes_in_flight.wrapping_sub(1);
            }
            if let Some(post_write) = &post_write {
                post_write()?;
            }
            Ok(())
        };
        let was_empty = {
            let _monitor = self.preferences.monitor.enter();
            lock(&self.preferences.memory).disk_writes_in_flight == 1
        };
        let outcome = if synchronous && was_empty { write() }
        else { crate::native_queued_work::queue(crate::native_queued_work::Work::new(write), !synchronous) };
        outcome
    }
    fn invoke_listeners(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        for key in self.keys.iter().rev() {
            for listener in &self.listeners { listener.notify(&self.preferences, key)?; }
        }
        Ok(())
    }
    fn notify_listeners(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.keys.is_empty() || self.listeners.is_empty() { return Ok(()); }
        let outcome = if native_handler_runtime::Looper::is_current_main_thread() { self.invoke_listeners() }
        else {
            let result = self.clone();
            let handler = self.listeners[0].listener.main_handler.clone();
            match native_handler_runtime::HandlerExecutor::new(&handler)
                .execute_fallible(move || result.invoke_listeners()) {
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                Err(native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        };
        outcome
    }
}

#[cfg(native_framework_libcore)]
struct LoadFromDisk(Arc<SharedPreferences>);

#[cfg(native_framework_libcore)]
impl native_thread_client::RustRun for LoadFromDisk {
    unsafe fn run(&self, _: *const c_void) -> native_thread_client::UncaughtFailure {
        self.0.load_from_disk();
        native_thread_client::UncaughtFailure::success()
    }
}

impl SharedPreferences {
    /// Creates this original instance and starts its named disk-loader Thread.
    pub fn create(file: PathBuf, mode: u32) -> Result<Arc<Self>, CallbackFailure> {
        if (mode != MODE_PRIVATE && mode != MODE_MULTI_PROCESS) || !file.is_absolute() {
            return Err(CallbackFailure::new(exception::Boundary("unsupported preferences mode/path")));
        }
        let backup = PathBuf::from(format!("{}.bak", file.display()));
        let preferences = Arc::new(Self {
            file,
            backup,
            mode,
            memory: Mutex::new(MemoryState {
                loaded: false,
                values: HashMap::new(),
                memory_generation: 0,
                disk_writes_in_flight: 0,
                listeners: HashMap::new(),
                stat_timestamp: None,
                stat_size: 0,
                throwable: None,
            }),
            monitor: native_monitor_client::Monitor::new(),
            disk: Mutex::new(DiskState { generation: 0 }),
        });
        preferences.start_load_from_disk()?;
        Ok(preferences)
    }

    fn start_load_from_disk(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            lock(&self.memory).loaded = false;
        }
        let name = "SharedPreferencesImpl-load".to_utf16_vec();
        #[cfg(native_framework_libcore)]
        let thread = unsafe {
            let body = Arc::new(LoadFromDisk(self.clone()));
            native_thread_client::Thread::from_construction(
                crate::native_thread::create_named_rust(&name, 0, body))
        };
        #[cfg(not(native_framework_libcore))]
        let thread = {
            let load_owner = self.clone();
            let body = unsafe { native_thread_pool_executor_client::thread_runnable_body(Box::new(move |_| {
                load_owner.load_from_disk();
                native_thread_pool_executor_client::Completion::normal(
                    native_thread_pool_executor_client::Value::null())
            })) };
            let thread = unsafe { native_thread_client::Thread::create_named(&name, 0, Some(body)) };
            if thread.is_err() {
                unsafe { (body.release)(body.context); }
            }
            thread
        };
        let thread = thread.map_err(|error| error.uncaught().map(|original| unsafe {
            CallbackFailure::from_uncaught(original)
        }).unwrap_or_else(|| CallbackFailure::new(exception::Boundary(
            "Thread constructor original exception source unavailable"))))?;
        let started = unsafe { thread.start() };
        if started.code != 0 {
            return Err(native_thread_client::start_failure_uncaught(&started).map(|original| unsafe {
                CallbackFailure::from_uncaught(original)
            }).unwrap_or_else(|| CallbackFailure::new(exception::Boundary(
                "Thread.start original exception source unavailable"))));
        }
        Ok(())
    }

    /// Original cache-hit MODE_MULTI_PROCESS reload. Own writes suppress the
    /// external stat check; caller-policy errors propagate without starting a
    /// loader. The same original mLock spans check and startLoadFromDisk.
    pub fn start_reload_if_changed_unexpectedly(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if lock(&self.memory).disk_writes_in_flight > 0 { return Ok(()); }
        exception::read_from_disk()?;
        let changed = match exception::stat(&self.file) {
            Err(exception::StatFailure::Errno) => true,
            Err(exception::StatFailure::Throwable(error)) => return Err(error),
            Ok(stat) => {
                let memory = lock(&self.memory);
                memory.stat_timestamp != Some((stat.mtime_seconds, stat.mtime_nanoseconds))
                    || memory.stat_size != stat.size
            }
        };
        if changed { self.start_load_from_disk()?; }
        Ok(())
    }

    fn load_from_disk(&self) {
        let initial = self.monitor.enter();
        if lock(&self.memory).loaded { return; }
        // API-34 restores the backup before observing or parsing the main file. Failures of these
        // File operations are best-effort, matching File.delete/renameTo boolean results.
        if self.backup.exists() {
            let _ = fs::remove_file(&self.file);
            let _ = fs::rename(&self.backup, &self.file);
        }
        drop(initial);

        // Original Os.stat precedes opening/parsing the main file. Its snapshot
        // is committed only with a successfully read map, not an empty fallback.
        let (stat, mut thrown) = match exception::stat(&self.file) {
            Ok(stat) => (Some(stat), None),
            Err(exception::StatFailure::Errno) => (None, None),
            Err(exception::StatFailure::Throwable(error)) => (None, Some(error)),
        };
        let mut read_map = false;
        let values = match stat.as_ref().map(|_| File::open(&self.file)) {
            None => HashMap::new(),
            Some(Ok(file)) => match read_string_map(BufReader::with_capacity(16 * 1024, file)) {
                Ok(values) => { read_map = true; values },
                Err(ReadMapFailure::Original(original))=>{thrown=Some(original);HashMap::new()},
                Err(ReadMapFailure::Xml(error)) => {
                    log::warn!(
                        target: "SharedPreferencesImpl",
                        "Cannot read {}: {error}",
                        self.file.display()
                    );
                    HashMap::new()
                }
            },
            Some(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Some(Err(error)) => {
                log::warn!(
                    target: "SharedPreferencesImpl",
                    "Cannot read {}: {error}",
                    self.file.display()
                );
                HashMap::new()
            }
        };
        let monitor = self.monitor.enter();
        let retired_throwable = {
            let mut memory = lock(&self.memory);
            memory.loaded = true;
            let retired = std::mem::replace(&mut memory.throwable, thrown);
            // Original non-Errno Throwable does not clear the old map: an
            // already-created Editor may still commit its accepted modifications.
            if memory.throwable.is_none() {
                memory.values = values;
                if read_map {
                    let stat = stat.expect("successfully opened map has its original stat");
                    memory.stat_timestamp = Some((stat.mtime_seconds, stat.mtime_nanoseconds));
                    memory.stat_size = stat.size;
                }
            }
            retired
        };
        // Never retain the Rust memory borrow across producer destruction or
        // original waiter notification. The same reentrant mLock remains held.
        drop(retired_throwable);
        monitor.notify_all();
    }

    fn await_loaded(&self) -> Result<native_monitor_client::Guard<'_>, CallbackFailure> {
        let monitor = self.monitor.enter();
        if !lock(&self.memory).loaded { exception::read_from_disk()?; }
        while !lock(&self.memory).loaded {
            match monitor.wait(0, 0) {
                Ok(()) | Err(native_monitor_client::WaitError::Interrupted) => {}
                Err(native_monitor_client::WaitError::InvalidTimeout) => {
                    return Err(CallbackFailure::new(exception::Boundary("zero monitor wait rejected")));
                }
            }
        }
        let original = lock(&self.memory).throwable.clone();
        if let Some(original) = original {
            return Err(exception::illegal_state_cause(&original));
        }
        Ok(monitor)
    }

    /// Reads the original nullable String after awaitLoaded.
    pub fn get_string(&self, key: &str) -> Result<Option<String>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        let value = lock(&self.memory).values.get(key).cloned();
        match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok(Some(value)),
            Some(value) => Err(exception::class_cast(value.java_type(), "java.lang.String")),
        }
    }
    /// Original getStringSet after awaitLoaded, returning the SAME mMap Set
    /// reference. Null/absent uses the caller's default outside this owner.
    pub fn get_string_set(&self, key: &str) -> Result<Option<Arc<StringSet>>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        let value = lock(&self.memory).values.get(key).cloned();
        match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::StringSet(value)) => Ok(Some(value)),
            Some(value) => Err(exception::class_cast(value.java_type(), "java.util.Set")),
        }
    }

    /// Reads original map membership after awaitLoaded.
    pub fn contains(&self, key: &str) -> Result<bool, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        Ok(lock(&self.memory).values.contains_key(key))
    }

    /// Reads the original nullable Long after awaitLoaded.
    pub fn get_long(&self, key: &str) -> Result<Option<i64>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        let value = lock(&self.memory).values.get(key).cloned();
        match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Long(value)) => Ok(Some(value)),
            Some(value) => Err(exception::class_cast(value.java_type(), "java.lang.Long")),
        }
    }

    /// Original nullable Boolean cast after awaitLoaded; absence uses the caller's default.
    pub fn get_boolean(&self, key: &str) -> Result<Option<bool>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        let value = lock(&self.memory).values.get(key).cloned();
        match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Other(node)) if node.tag == "boolean" =>
                Ok(Some(node.attribute("value").expect("validated Boolean") == "true")),
            Some(value) => Err(exception::class_cast(value.java_type(), "java.lang.Boolean")),
        }
    }

    /// Original nullable Integer cast; another numeric type is not coerced.
    pub fn get_int(&self, key: &str) -> Result<Option<i32>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        let value = lock(&self.memory).values.get(key).cloned();
        match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Other(node)) if node.tag == "int" => Ok(Some(
                node.attribute("value").expect("validated Integer").parse().expect("validated Integer"))),
            Some(value) => Err(exception::class_cast(value.java_type(), "java.lang.Integer")),
        }
    }

    /// Original nullable Float cast, including stored Java NaN/infinities.
    pub fn get_float(&self, key: &str) -> Result<Option<f32>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        let value = lock(&self.memory).values.get(key).cloned();
        match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Other(node)) if node.tag == "float" => Ok(Some(parse_java_float(
                node.attribute("value").expect("validated Float")).expect("validated Float"))),
            Some(value) => Err(exception::class_cast(value.java_type(), "java.lang.Float")),
        }
    }

    /// Commits the original String mutation synchronously.
    pub fn put_string_commit(self: &Arc<Self>, key: String, value: String) -> Result<bool, CallbackFailure> {
        let editor = self.edit()?;
        editor.put_string(key, value);
        editor.commit()
    }

    /// Original edit waits for load before creating a new modified map.
    pub fn edit(self: &Arc<Self>) -> Result<Arc<Editor>, CallbackFailure> {
        let _monitor = self.await_loaded()?;
        Ok(Arc::new(Editor { preferences: self.clone(), monitor: native_monitor_client::Monitor::new(),
            modified: Mutex::new(HashMap::new()) }))
    }
    /// Original listener map keeps only weak keys; the registering object owns
    /// the returned resident adapter. main_handler is this process's same AT H.
    pub fn register_listener(&self, callback: native_shared_preferences_abi::PreferenceChangeListener,
        source: SharedReference, main_handler: native_handler_runtime::Handler,
        capture: Arc<dyn PreferenceCaptureSource>) -> Arc<RegisteredListener> {
        let _monitor = self.monitor.enter();
        let mut memory = lock(&self.memory);
        if let Some(existing) = memory.listeners.get(&callback.identity).and_then(Weak::upgrade) {
            return existing;
        }
        let listener = Arc::new(RegisteredListener { callback, capture, _source: source, main_handler });
        memory.listeners.insert(listener.callback.identity, Arc::downgrade(&listener));
        listener
    }
    /// Original unregister removes only the map entry, not earlier promoted snapshots.
    pub fn unregister_listener(&self, identity: usize) {
        let _monitor = self.monitor.enter();
        lock(&self.memory).listeners.remove(&identity);
    }

    fn write_snapshot(&self, values: &HashMap<String, Value>) -> Result<bool, CallbackFailure> {
        if self.file.exists() {
            if !self.backup.exists() {
                if let Err(error) = fs::rename(&self.file, &self.backup) {
                    log::error!(
                        target: "SharedPreferencesImpl",
                        "Couldn't rename {} to {}: {error}",
                        self.file.display(),
                        self.backup.display()
                    );
                    return Ok(false);
                }
            } else {
                let _ = fs::remove_file(&self.file);
            }
        }

        let result = self.create_output().and_then(|file| {
            let mut writer = BufWriter::new(file);
            write_string_map(&mut writer, values)?;
            writer.flush()?;
            // FileUtils.sync and setFilePermissionsFromMode both expose status that
            // SharedPreferencesImpl deliberately ignores after serialization succeeds.
            let _ = writer.get_ref().sync_all();
            let permissions = FILE_MODE | if self.mode & 1 != 0 { 0o004 } else { 0 }
                | if self.mode & 2 != 0 { 0o002 } else { 0 };
            let _ = fs::set_permissions(&self.file, fs::Permissions::from_mode(permissions));
            Ok(())
        });
        match result {
            Ok(()) => {
                match exception::stat(&self.file) {
                    Ok(stat) => {
                        let _monitor = self.monitor.enter();
                        let mut memory = lock(&self.memory);
                        memory.stat_timestamp = Some((stat.mtime_seconds, stat.mtime_nanoseconds));
                        memory.stat_size = stat.size;
                    }
                    Err(exception::StatFailure::Errno) => {},
                    Err(exception::StatFailure::Throwable(error)) => return Err(error),
                }
                let _ = fs::remove_file(&self.backup);
                Ok(true)
            }
            Err(error) => {
                log::warn!(
                    target: "SharedPreferencesImpl",
                    "writeToFile {} failed: {error}",
                    self.file.display()
                );
                let _ = fs::remove_file(&self.file);
                Ok(false)
            }
        }
    }

    fn create_output(&self) -> std::io::Result<File> {
        match OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(FILE_MODE)
            .open(&self.file)
        {
            Ok(file) => Ok(file),
            Err(first_error) => {
                let Some(parent) = self.file.parent() else { return Err(first_error) };
                match fs::create_dir(parent) {
                    Ok(()) => {
                        fs::set_permissions(parent, fs::Permissions::from_mode(DIRECTORY_MODE))?
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(_) => return Err(first_error),
                }
                OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(FILE_MODE)
                    .open(&self.file)
            }
        }
    }
}

#[derive(Debug)]
enum ReadMapFailure{Xml(String),Original(CallbackFailure)}
impl From<String> for ReadMapFailure{fn from(value:String)->Self{Self::Xml(value)}}
impl From<&str> for ReadMapFailure{fn from(value:&str)->Self{Self::Xml(value.to_owned())}}
fn read_string_map(reader: impl std::io::Read) -> Result<HashMap<String, Value>, ReadMapFailure> {
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root = None;
    for event in EventReader::new(reader) {
        match event.map_err(|error| error.to_string())? {
            ReaderEvent::StartElement { name, attributes, .. } => stack.push(XmlNode {
                tag: name.local_name,
                attributes: attributes.into_iter().map(|attribute|
                    (attribute.name.local_name, attribute.value)).collect(),
                text: String::new(), children: Vec::new(),
            }),
            ReaderEvent::Characters(text) | ReaderEvent::CData(text)
            | ReaderEvent::Whitespace(text) => {
                if let Some(node) = stack.last_mut() { node.text.push_str(&text); }
                else if !text.trim().is_empty() {
                    return Err("text outside SharedPreferences map".into());
                }
            }
            ReaderEvent::EndElement { name } => {
                let node = stack.pop().ok_or("unexpected SharedPreferences end tag")?;
                if node.tag != name.local_name {
                    return Err("mismatched SharedPreferences end tag".into());
                }
                if let Some(parent) = stack.last_mut() { parent.children.push(node); }
                else if root.replace(node).is_some() {
                    return Err("multiple SharedPreferences root values".into());
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() { return Err("unfinished SharedPreferences value".into()); }
    let root = root.ok_or("SharedPreferences map has no root")?;
    if root.tag != "map" || !root.text.trim().is_empty() {
        return Err("SharedPreferences root is not a map".into());
    }
    let mut values = HashMap::new();
    for child in root.children {
        let key = child.attribute("name")
            .ok_or_else(|| format!("SharedPreferences {} is missing name", child.tag))?
            .to_owned();
        let value = parse_value(child)?;
        values.insert(key, value);
    }
    Ok(values)
}

impl XmlNode {
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

fn parse_value(node: XmlNode) -> Result<Value, ReadMapFailure> {
    validate_value(&node)?;
    match node.tag.as_str() {
        "string" => Ok(Value::String(node.text)),
        "long" => Ok(Value::Long(node.attribute("value").expect("validated long")
            .parse().expect("validated long number"))),
        "null" => Ok(Value::Null),
        "set" => {
            if node.children.iter().all(|child| matches!(child.tag.as_str(), "string" | "null")) {
                let values = node.children.into_iter().map(|child| if child.tag == "null" { None }
                    else { Some(child.text.to_utf16_vec()) }).collect();
                Ok(Value::StringSet(StringSet::from_strings(values).map_err(ReadMapFailure::Original)?))
            } else { Ok(Value::StringSet(Arc::new(StringSet { values: Mutex::new(SetValues::Other(node)) }))) }
        },
        _ => Ok(Value::Other(node)),
    }
}

fn validate_value(node: &XmlNode) -> Result<(), String> {
    let scalar = |kind: &str| -> Result<&str, String> {
        if !node.children.is_empty() || !node.text.trim().is_empty() {
            return Err(format!("unexpected content in SharedPreferences {kind}"));
        }
        node.attribute("value").ok_or_else(||
            format!("SharedPreferences {kind} is missing value"))
    };
    match node.tag.as_str() {
        "string" => {
            if !node.children.is_empty() { return Err("nested tag in SharedPreferences string".to_owned()); }
        }
        "null" => {
            if !node.children.is_empty() || !node.text.trim().is_empty() {
                return Err("content in SharedPreferences null".to_owned());
            }
        }
        "int" => { scalar("int")?.parse::<i32>().map_err(|error| error.to_string())?; }
        "long" => { scalar("long")?.parse::<i64>().map_err(|error| error.to_string())?; }
        "float" => { parse_java_float(scalar("float")?)?; }
        "double" => { parse_java_double(scalar("double")?)?; }
        "boolean" => {
            if !matches!(scalar("boolean")?, "true" | "false") {
                return Err("malformed SharedPreferences boolean".to_owned());
            }
        }
        "map" | "list" | "set" => {
            if !node.text.trim().is_empty() {
                return Err(format!("text in SharedPreferences {}", node.tag));
            }
            for child in &node.children {
                if node.tag == "map" && child.attribute("name").is_none() {
                    return Err("SharedPreferences nested map value lacks name".to_owned());
                }
                validate_value(child)?;
            }
        }
        "byte-array" => {
            let count = array_count(node)?;
            let value = node.text.trim();
            if !node.children.is_empty() || value.len() != count.saturating_mul(2)
                || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("malformed SharedPreferences byte-array".to_owned());
            }
        }
        "int-array" | "long-array" | "double-array" | "string-array"
        | "boolean-array" => {
            let count = array_count(node)?;
            if !node.text.trim().is_empty() || node.children.len() != count {
                return Err(format!("malformed SharedPreferences {} length", node.tag));
            }
            for item in &node.children {
                if item.tag != "item" || !item.children.is_empty() || !item.text.trim().is_empty() {
                    return Err(format!("malformed SharedPreferences {} item", node.tag));
                }
                let value = item.attribute("value");
                match node.tag.as_str() {
                    "int-array" => { value.ok_or("int-array item lacks value")?.parse::<i32>()
                        .map_err(|error| error.to_string())?; }
                    "long-array" => { value.ok_or("long-array item lacks value")?.parse::<i64>()
                        .map_err(|error| error.to_string())?; }
                    "double-array" => { parse_java_double(value.ok_or("double-array item lacks value")?)?; }
                    "boolean-array" if !matches!(value, Some("true" | "false")) => {
                        return Err("boolean-array item has malformed value".to_owned());
                    }
                    _ => {}
                }
            }
        }
        other => return Err(format!("Unknown tag: {other}")),
    }
    Ok(())
}

fn array_count(node: &XmlNode) -> Result<usize, String> {
    node.attribute("num").ok_or_else(|| format!("{} lacks num", node.tag))?
        .parse::<usize>().map_err(|error| error.to_string())
}

fn parse_java_float(value: &str) -> Result<f32, String> {
    match value {
        "Infinity" | "+Infinity" => Ok(f32::INFINITY),
        "-Infinity" => Ok(f32::NEG_INFINITY),
        _ => value.parse::<f32>().map_err(|error| error.to_string()),
    }
}
fn parse_java_double(value: &str) -> Result<f64, String> {
    match value {
        "Infinity" | "+Infinity" => Ok(f64::INFINITY),
        "-Infinity" => Ok(f64::NEG_INFINITY),
        _ => value.parse::<f64>().map_err(|error| error.to_string()),
    }
}

fn write_string_map(
    writer: &mut impl Write,
    values: &HashMap<String, Value>,
) -> std::io::Result<()> {
    let mut emitter = EmitterConfig::new()
        .perform_indent(true)
        .write_document_declaration(false)
        .create_writer(writer);
    emitter
        .write(WriterEvent::StartDocument {
            version: XmlVersion::Version10,
            encoding: Some("utf-8"),
            standalone: Some(true),
        })
        .map_err(xml_write_error)?;
    emitter
        .write(WriterEvent::start_element("map"))
        .map_err(xml_write_error)?;
    let mut entries = values.iter().collect::<Vec<_>>();
    entries.sort_by(|left, right| left.0.cmp(right.0));
    for (key, value) in entries {
        match value {
            Value::String(value) => {
                emitter.write(WriterEvent::start_element("string").attr("name", key.as_str()))
                    .map_err(xml_write_error)?;
                emitter.write(WriterEvent::characters(value)).map_err(xml_write_error)?;
                emitter.write(WriterEvent::end_element()).map_err(xml_write_error)?;
            }
            Value::Long(value) => {
                let value = value.to_string();
                emitter.write(WriterEvent::start_element("long").attr("name", key.as_str())
                    .attr("value", value.as_str())).map_err(xml_write_error)?;
                emitter.write(WriterEvent::end_element()).map_err(xml_write_error)?;
            }
            Value::StringSet(set) => {
                let values = lock(&set.values);
                match &*values {
                    SetValues::Other(node) => write_xml_node(&mut emitter, node)?,
                    SetValues::Strings(values) => {
                        emitter.write(WriterEvent::start_element("set").attr("name", key.as_str()))
                            .map_err(xml_write_error)?;
                        for value in values.copied_values() {
                            match value {
                                None => emitter.write(WriterEvent::start_element("null")).map_err(xml_write_error)?,
                                Some(value) => {
                                    let text = String::from_utf16(&value).map_err(|error|
                                        std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                                    emitter.write(WriterEvent::start_element("string")).map_err(xml_write_error)?;
                                    emitter.write(WriterEvent::characters(&text)).map_err(xml_write_error)?;
                                },
                            }
                            emitter.write(WriterEvent::end_element()).map_err(xml_write_error)?;
                        }
                        emitter.write(WriterEvent::end_element()).map_err(xml_write_error)?;
                    },
                }
            },
            Value::Null => {
                emitter.write(WriterEvent::start_element("null").attr("name", key.as_str()))
                    .map_err(xml_write_error)?;
                emitter.write(WriterEvent::end_element()).map_err(xml_write_error)?;
            }
            Value::Other(node) => write_xml_node(&mut emitter, node)?,
        }
    }
    emitter
        .write(WriterEvent::end_element())
        .map_err(xml_write_error)
}

fn write_xml_node<W: Write>(writer: &mut EventWriter<W>, node: &XmlNode)
    -> std::io::Result<()> {
    // `validate_value` ran before this node entered the in-memory map. Unknown XML types are
    // never silently carried through a successful SharedPreferences commit.
    let mut start = WriterEvent::start_element(node.tag.as_str());
    for (key, value) in &node.attributes {
        start = start.attr(key.as_str(), value.as_str());
    }
    writer.write(start).map_err(xml_write_error)?;
    if !node.text.is_empty() {
        writer.write(WriterEvent::characters(&node.text)).map_err(xml_write_error)?;
    }
    for child in &node.children { write_xml_node(writer, child)?; }
    writer.write(WriterEvent::end_element()).map_err(xml_write_error)
}

fn xml_write_error(error: xml::writer::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, error)
}

#[cfg(test)]
mod xml_tests {
    use super::{read_string_map, write_string_map, Value};

    #[test]
    fn unrelated_xmlutils_values_survive_string_commit() {
        let original = br#"<map><int name="count" value="7"/><boolean name="enabled" value="true"/>
            <float name="ratio" value="1.25"/><long name="elapsed" value="123"/>
            <set name="choices"><string>first</string><string>second</string></set>
            <string-array name="labels" num="2"><item value="a"/><item value="b"/></string-array>
            <null name="unset"/></map>"#;
        let mut values = read_string_map(&original[..]).expect("read original XmlUtils map");
        values.insert("new".into(), Value::String("value".into()));
        let mut persisted = Vec::new();
        write_string_map(&mut persisted, &values).expect("persist unrelated values");
        let round_trip = read_string_map(&persisted[..]).expect("reload persisted map");
        assert_eq!(round_trip.len(), 8);
        assert!(matches!(round_trip.get("count"), Some(Value::Other(node)) if node.tag == "int"));
        assert!(matches!(round_trip.get("enabled"), Some(Value::Other(node)) if node.tag == "boolean"));
        assert!(matches!(round_trip.get("ratio"), Some(Value::Other(node)) if node.tag == "float"));
        assert!(matches!(round_trip.get("elapsed"), Some(Value::Long(123))));
        assert!(matches!(round_trip.get("choices"), Some(Value::StringSet(set)) if set.copied_strings().unwrap().len() == 2));
        assert!(matches!(round_trip.get("labels"), Some(Value::Other(node)) if node.children.len() == 2));
        assert!(matches!(round_trip.get("unset"), Some(Value::Null)));
    }

    #[test]
    fn unknown_xmlutils_value_is_not_accepted_as_opaque_data() {
        assert!(read_string_map(br#"<map><unknown name="key"/></map>"#.as_slice()).is_err());
    }
}

/// Converts this owner's real instance lease into the existing SDK opaque handle.
pub fn into_owned_handle(preferences: Arc<SharedPreferences>) -> *mut c_void {
    Box::into_raw(Box::new(preferences)).cast()
}

/// Borrows this owner's instance without transferring or cloning its lease.
/// # Safety
/// A nonnull handle must be live, allocated by this owner, and retained during this borrow.
pub unsafe fn borrow_owned_handle<'a>(handle: *mut c_void) -> Option<&'a SharedPreferences> {
    handle.cast::<Arc<SharedPreferences>>().as_ref().map(Arc::as_ref)
}

/// Retains the same original owner object for an Editor or escaping notification.
/// # Safety
/// handle is a live owned handle created by this owner.
pub unsafe fn retained_owner(handle: *mut c_void) -> Option<Arc<SharedPreferences>> {
    handle.cast::<Arc<SharedPreferences>>().as_ref().cloned()
}

/// Creates one additional owned SDK lease to the same instance.
/// # Safety
/// A nonnull handle must be live and originate from this owner.
pub unsafe fn clone_owned_handle(handle: *mut c_void) -> *mut c_void {
    match handle.cast::<Arc<SharedPreferences>>().as_ref() {
        Some(preferences) => into_owned_handle(Arc::clone(preferences)),
        None => std::ptr::null_mut(),
    }
}

/// Releases one SDK lease in its original allocating owner.
/// # Safety
/// A nonnull handle must be owned, allocated here, and released once with no active borrow.
pub unsafe fn release_owned_handle(handle: *mut c_void) {
    if !handle.is_null() { drop(Box::from_raw(handle.cast::<Arc<SharedPreferences>>())); }
}
