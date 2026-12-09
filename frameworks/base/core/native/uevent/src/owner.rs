// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UEventObserver.java
//   Copyright (C) 2008 The Android Open Source Project
// frameworks/base/core/jni/android_os_UEventObserver.cpp
//   Copyright (C) 2008 The Android Open Source Project

//! Complete core/java/android/os/UEventObserver.java and its four original native calls.
//! The process-shared original UEventThread is created only by first startObserving; its
//! setup/dispatch failures return to that same Core Thread's uncaught-error endpoint.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_integer_hash_map::{HashMap, Key};
use native_handler_runtime::CallbackFailure;
use native_thread_client::{RustRun, Thread, UncaughtFailure};
use std::{
    cmp::Ordering,
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard, Weak},
};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn oom() -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
fn copy<T: Copy>(source: &[T]) -> Result<Vec<T>> {
    let mut result = Vec::new();
    result.try_reserve_exact(source.len()).map_err(|_| oom())?;
    result.extend_from_slice(source);
    Ok(result)
}
#[derive(Clone)]
enum StringKey {
    Units(Arc<[u16]>),
    Text(&'static str),
}
enum KeyUnits<'a> {
    Units(std::iter::Copied<std::slice::Iter<'a, u16>>),
    Text(std::str::EncodeUtf16<'a>),
}
impl Iterator for KeyUnits<'_> {
    type Item = u16;
    fn next(&mut self) -> Option<u16> {
        match self {
            Self::Units(units) => units.next(),
            Self::Text(text) => text.next(),
        }
    }
}
impl StringKey {
    fn units(&self) -> KeyUnits<'_> {
        match self {
            Self::Units(units) => KeyUnits::Units(units.iter().copied()),
            Self::Text(text) => KeyUnits::Text(text.encode_utf16()),
        }
    }
    fn len(&self) -> usize {
        match self {
            Self::Units(units) => units.len(),
            Self::Text(text) => text.encode_utf16().count(),
        }
    }
}
impl PartialEq for StringKey {
    fn eq(&self, other: &Self) -> bool {
        self.units().eq(other.units())
    }
}
impl Eq for StringKey {}
impl Key for StringKey {
    fn class_hash(&self) -> i32 {
        self.units()
            .fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(u as i32))
    }
    fn compare(&self, other: &Self) -> Ordering {
        self.units().cmp(other.units())
    }
    fn comparable_order(&self, other: &Self) -> Option<Ordering> {
        Some(self.compare(other))
    }
}
/// map / member / original HashMap key/value UTF-16, including duplicate-key replacement /
/// last event holder. Selected observers all see this SAME event allocation.
pub struct UEvent {
    map: HashMap<StringKey, Arc<[u16]>>,
}
impl UEvent {
    /// Original UEvent(String): only NUL-terminated fields are parsed. An equals in a later
    /// field does not make the earlier field valid; empty keys and trailing fragments are ignored.
    pub fn new(message: Option<&[u16]>) -> Result<Self> {
        let message = message.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        // Arc clones are resident immutable key/value retains for this whole map lifetime.
        let event = Self {
            map: unsafe { HashMap::new() },
        };
        let mut offset = 0;
        while offset < message.len() {
            let Some(at) = message[offset..]
                .iter()
                .position(|&u| u == 0)
                .map(|i| offset + i)
            else {
                break;
            };
            let equals = message[offset..]
                .iter()
                .position(|&u| u == b'=' as u16)
                .map(|i| offset + i);
            if let Some(equals) = equals.filter(|&i| i > offset && i < at) {
                let key = StringKey::Units(Arc::from(copy(&message[offset..equals])?));
                let value: Arc<[u16]> = Arc::from(copy(&message[equals + 1..at])?);
                drop(event.map.put(key, value)?);
            }
            offset = at + 1;
        }
        Ok(event)
    }
    /// Original get(String), preserving arbitrary UTF-16 and a legal null lookup key.
    pub fn get_units(&self, key: Option<&[u16]>) -> Option<Arc<[u16]>> {
        key.and_then(|key| self.map.get_key(&StringKey::Units(Arc::from(key))))
    }
    /// Original get(String,String); null defaults remain null.
    pub fn get_units_or(
        &self,
        key: Option<&[u16]>,
        default: Option<Arc<[u16]>>,
    ) -> Option<Arc<[u16]>> {
        self.get_units(key).or(default)
    }
    /// Native consumer view of the original kernel ASCII message. The C++ producer's signed
    /// byte-to-jchar conversion cannot produce surrogate units, so this conversion is exact.
    /// Arbitrary constructor inputs keep get_units as their lossless API surface.
    pub fn get(&self, key: &'static str) -> Option<String> {
        self.map
            .get_key(&StringKey::Text(key))
            .and_then(|value| String::from_utf16(&value).ok())
    }
    /// Original HashMap.toString ordering, UTF-16 keys/values, commas and empty-map braces.
    pub fn to_string_units(&self) -> Result<Vec<u16>> {
        let mut output = vec![b'{' as u16];
        for entry in self.map.iter_entries() {
            let (key, value) = entry?;
            let separator = if output.len() == 1 { 0 } else { 2 };
            output
                .try_reserve(separator + key.len() + 1 + value.len() + 1)
                .map_err(|_| oom())?;
            if separator != 0 {
                output.extend([b',' as u16, b' ' as u16]);
            }
            output.extend(key.units());
            output.push(b'=' as u16);
            output.extend_from_slice(&value);
        }
        output.push(b'}' as u16);
        Ok(output)
    }
}
extern "C" {
    fn native_uevent_setup() -> bool;
    fn native_uevent_wait(output: *mut u16) -> i32;
    fn native_uevent_add_match(pattern: *const u16, length: usize) -> bool;
    fn native_uevent_remove_match(pattern: *const u16, length: usize);
}
trait Selected: Send + Sync {
    fn on_uevent(&self, event: &UEvent) -> Result<()>;
}
trait Binding: Send + Sync {
    fn select(&self) -> Option<Arc<dyn Selected>>;
}
/// owner / inward method binding / same complete source weak upgrade / base retirement.
struct OwnerBinding<T, F> {
    owner: F,
    callback: fn(&T, &UEvent) -> Result<()>,
}
/// owner / selected external loan / same complete original subclass / full dispatch batch.
struct OwnerSelection<T> {
    owner: Arc<T>,
    callback: fn(&T, &UEvent) -> Result<()>,
}
impl<T: Send + Sync> Selected for OwnerSelection<T> {
    fn on_uevent(&self, event: &UEvent) -> Result<()> {
        (self.callback)(&self.owner, event)
    }
}
impl<T: Send + Sync + 'static, F: Fn() -> Option<Arc<T>> + Send + Sync> Binding
    for OwnerBinding<T, F>
{
    fn select(&self) -> Option<Arc<dyn Selected>> {
        (self.owner)().map(|owner| {
            Arc::new(OwnerSelection {
                owner,
                callback: self.callback,
            }) as Arc<dyn Selected>
        })
    }
}
/// binding / inward member / original override projection, no strong observer/outer capture /
/// last legitimate observer holder. Owner getters perform only same-source upgrades.
struct Observer {
    binding: Arc<dyn Binding>,
}
/// pattern / member / same immutable UTF-16 match / remove;
/// observer / weak registration / same base identity / stop or stale visit.
struct Registration {
    pattern: Arc<[u16]>,
    observer: Weak<Observer>,
}
/// observer / external selected loan / same base plus complete original outer / entire dispatch
/// (including already processed entries). Failure leaves the original temporary list retained.
struct Selection {
    _observer: Arc<Observer>,
    callback: Arc<dyn Selected>,
}
/// registrations / member / same ordered many-to-many table, weak observer entries / stop or
/// original add/remove/select stale cleanup. pending / selected external loan / full batch /
/// successful clear, or process-thread lifetime after abrupt dispatch failure.
struct State {
    registrations: Mutex<Vec<Registration>>,
    pending: Mutex<Vec<Arc<Selection>>>,
}
impl State {
    fn send_event(&self, message: &[u16]) -> Result<()> {
        let mut retired = Vec::new();
        let selected = (|| {
            let mut registrations = lock(&self.registrations);
            let mut i = 0;
            while i < registrations.len() {
                let registration = &registrations[i];
                let matches = message
                    .windows(registration.pattern.len())
                    .any(|part| part == registration.pattern.as_ref());
                if !matches && registration.observer.strong_count() != 0 {
                    i += 1;
                    continue;
                }
                if matches {
                    lock(&self.pending).try_reserve(1).map_err(|_| oom())?;
                }
                let observer = registration.observer.upgrade();
                let callback = observer
                    .as_ref()
                    .and_then(|observer| observer.binding.select());
                match (observer, callback) {
                    (Some(observer), Some(callback)) => {
                        let selection = Arc::new(Selection {
                            _observer: observer,
                            callback,
                        });
                        let mut pending = lock(&self.pending);
                        pending.push(selection);
                        i += 1;
                    }
                    (observer, callback) => {
                        let removed = registrations.remove(i);
                        unsafe {
                            native_uevent_remove_match(
                                removed.pattern.as_ptr(),
                                removed.pattern.len(),
                            );
                        }
                        retired.push((observer, callback));
                    }
                }
            }
            Ok::<_, CallbackFailure>(())
        })();
        drop(retired);
        selected?;
        let count = lock(&self.pending).len();
        if count != 0 {
            let event = UEvent::new(Some(message))?;
            for index in 0..count {
                // Original temp-list entry and the full list both remain owned through all
                // callbacks. Reentrant stop/add cannot erase or replace this selected entry.
                let selection = lock(&self.pending)[index].clone();
                selection.callback.on_uevent(&event)?;
            }
            let retired = std::mem::take(&mut *lock(&self.pending));
            drop(retired);
        }
        Ok(())
    }
    fn run_events(&self) -> Result<()> {
        if !unsafe { native_uevent_setup() } {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Unable to open socket for UEventObserver"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )));
        }
        let mut output = [0u16; 1023];
        loop {
            let length = unsafe { native_uevent_wait(output.as_mut_ptr()) };
            if length > 0 {
                self.send_event(&output[..length as usize])?;
            }
        }
    }
}
impl RustRun for State {
    unsafe fn run(&self, _: *const c_void) -> UncaughtFailure {
        match self.run_events() {
            Ok(()) => UncaughtFailure::success(),
            Err(original) => original.into_uncaught(),
        }
    }
}
/// state / member / same match table and pending original snapshot / process lifetime;
/// thread / member / same original named Core Thread / process lifetime, including failed start.
struct UEventThread {
    state: Arc<State>,
    _thread: Thread,
}
static THREAD: Mutex<Option<Arc<UEventThread>>> = Mutex::new(None);
fn get_thread() -> Result<Arc<UEventThread>> {
    let mut slot = lock(&THREAD);
    if let Some(thread) = slot.as_ref() {
        return Ok(thread.clone());
    }
    let state = Arc::new(State {
        registrations: Mutex::new(Vec::new()),
        pending: Mutex::new(Vec::new()),
    });
    let thread = unsafe {
        Thread::from_construction(native_core_oj::native_thread::create_named_rust(
            &"UEventObserver".encode_utf16().collect::<Vec<_>>(),
            0,
            state.clone(),
        ))
    }
    .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
    let thread = Arc::new(UEventThread {
        state,
        _thread: thread,
    });
    // Java publishes sThread before Thread.start. A failed start is not retried by later calls.
    *slot = Some(thread.clone());
    let started = unsafe { thread._thread.start() };
    if started.code != 0 {
        return Err(native_thread_client::start_failure_uncaught(&started)
            .map(|error| unsafe { CallbackFailure::from_uncaught(error) })
            .unwrap_or_else(|| CallbackFailure::new(StartFailure(started))));
    }
    Ok(thread)
}
#[derive(Debug)]
struct StartFailure(native_thread_client::StartResult);
impl std::fmt::Display for StartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Thread.start outcome {} (native {})",
            self.0.code, self.0.native_error
        )
    }
}
impl std::error::Error for StartFailure {}
fn stop(observer: &Observer) {
    let thread = lock(&THREAD).clone();
    if let Some(thread) = thread {
        let mut registrations = lock(&thread.state.registrations);
        let mut i = 0;
        while i < registrations.len() {
            if registrations[i].observer.as_ptr() == observer as *const Observer
                || registrations[i].observer.strong_count() == 0
            {
                let removed = registrations.remove(i);
                unsafe {
                    native_uevent_remove_match(removed.pattern.as_ptr(), removed.pattern.len());
                }
                // Only immutable UTF-16 storage and a Weak control-block loan retire
                // here. No live observer, subclass, callback or foreign payload can drop.
                drop(removed);
            } else {
                i += 1;
            }
        }
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        stop(self);
    }
}
/// Same original observer identity; construction creates no thread. Clones hold this same base.
/// Local lifetime difference: Java's strong registration/inner-outer graph could retain an
/// otherwise abandoned subclass indefinitely. Native owners explicitly own their base and stop
/// it at owner teardown; last legitimate base holder also removes its weak registrations on its
/// releasing thread. libhardware_legacy match removal has no identity/TLS requirement. Selected
/// full-owner loans survive stop and remain held through the original complete dispatch batch.
#[derive(Clone)]
pub struct UEventObserver(Arc<Observer>);
impl UEventObserver {
    /// Original abstract constructor plus concrete override binding. owner must be an inward
    /// weak projection, never a strong self-capture. Its upgrade is at original event selection.
    pub fn new<T: Send + Sync + 'static>(
        owner: impl Fn() -> Option<Arc<T>> + Send + Sync + 'static,
        callback: fn(&T, &UEvent) -> Result<()>,
    ) -> Self {
        Self(Arc::new(Observer {
            binding: Arc::new(OwnerBinding { owner, callback }),
        }))
    }
    /// Native ASCII caller convenience, preserving the same UTF-16 validation/native codec.
    pub fn start_observing(&self, pattern: &str) -> Result<()> {
        self.start_observing_units(Some(&pattern.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original startObserving(String): validate before creating the process's one thread;
    /// append the original table entry before nativeAddMatch. Preserve its original ignored
    /// String8/Vector allocation status. Codec allocation failure occurs after this prefix.
    pub fn start_observing_units(&self, pattern: Option<&[u16]>) -> Result<()> {
        let pattern = pattern.filter(|value| !value.is_empty()).ok_or_else(|| {
            native_throwable_sdk::illegal_argument_message(Some(
                &"match substring must be non-empty"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))
        })?;
        let thread = get_thread()?;
        let mut registrations = lock(&thread.state.registrations);
        let pattern: Arc<[u16]> = Arc::from(copy(pattern)?);
        registrations.try_reserve(1).map_err(|_| oom())?;
        let index = registrations.len();
        registrations.push(Registration {
            pattern,
            observer: Arc::downgrade(&self.0),
        });
        let pattern = &registrations[index].pattern;
        if !unsafe { native_uevent_add_match(pattern.as_ptr(), pattern.len()) } {
            return Err(oom());
        }
        Ok(())
    }
    /// Original removeObserver removes every match, in insertion order; an already selected
    /// callback stays selected. Calling this before any start never initializes a thread.
    pub fn stop_observing(&self) {
        stop(&self.0);
    }
}
