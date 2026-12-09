// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/FileObserver.java
// Copyright (C) 2006 The Android Open Source Project

//! Complete android.os.FileObserver.java, with its original four JNI operations.
//! One process ObserverThread owns inotify; registrations are weak and stopWatching does not
//! cancel already selected callbacks. Path strings retain their UTF-16 value (no UTF-8 loss).
//! Callback adapters are inward method views: they must not strongly capture their own watcher.
//! Only retain_for_dispatch upgrades the actual complete subclass/source for a selected event.
//! Nullable filenames currently cross as UTF-16 values; neither actual callback consumer reads
//! Java String object identity. This value surface does not claim that separate identity path.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_file_observer_runtime;

use native_file_path_client::{FilePath, PathError};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use once_cell::sync::OnceCell;
use std::{
    collections::HashMap,
    ffi::{c_char, c_void},
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc, Mutex, Weak,
    },
};
type Result<T> = std::result::Result<T, CallbackFailure>;
/// Data was read.
pub const ACCESS: u32 = 0x0001;
/// Data was written.
pub const MODIFY: u32 = 0x0002;
/// Explicit metadata change.
pub const ATTRIB: u32 = 0x0004;
/// Writable file was closed.
pub const CLOSE_WRITE: u32 = 0x0008;
/// Read-only file was closed.
pub const CLOSE_NOWRITE: u32 = 0x0010;
/// File was opened.
pub const OPEN: u32 = 0x0020;
/// File moved out of a watched directory.
pub const MOVED_FROM: u32 = 0x0040;
/// File moved into a watched directory.
pub const MOVED_TO: u32 = 0x0080;
/// File was created.
pub const CREATE: u32 = 0x0100;
/// File was deleted.
pub const DELETE: u32 = 0x0200;
/// Watched object was deleted.
pub const DELETE_SELF: u32 = 0x0400;
/// Watched object was moved.
pub const MOVE_SELF: u32 = 0x0800;
/// All original public events; other inotify bits remain present on delivered events.
pub const ALL_EVENTS: u32 = 0x0fff;
const LOG_TAG: &str = "FileObserver";
/// Original List<File> read surface. The supplied original list remains live; construction
/// never snapshots it. Implementations release their field loans before returning each value.
/// This adds no collection implementation, table or mutation protocol to FileObserver.
pub trait FileList: Send + Sync {
    /// Original List.size virtual call at startWatching, including its own failures.
    fn size(&self) -> Result<i32>;
    /// Original List.get, retaining the same immutable File pathname value or a null element.
    fn get(&self, index: i32) -> Result<Option<FilePath>>;
}
struct OneFile(Option<FilePath>);
impl FileList for OneFile {
    fn size(&self) -> Result<i32> {
        Ok(1)
    }
    fn get(&self, _: i32) -> Result<Option<FilePath>> {
        Ok(self.0.clone())
    }
}
/// Inward projection of the original abstract onEvent override. It owns no strong back-edge
/// to the containing watcher. This method performs only weak/source upgrades, never business
/// callbacks. The base is selected at the original WeakReference.get point; the full-source
/// projection and any failed temporary leases retire outside mRealObservers' data lock.
pub trait FileObserverCallback: Send + Sync + 'static {
    /// Accept the same complete original observer/source, or its legal retired weak target.
    fn retain_for_dispatch(&self) -> Option<Arc<dyn FileObserverDispatch>>;
}
/// One accepted original observer, retained through onEvent, WTF, JNI-style describe/clear and
/// the final callback return. All methods run on the same original Core FileObserver Thread.
pub trait FileObserverDispatch: Send + Sync {
    /// Actual override with the nullable path from NewStringUTF's mature codec.
    fn on_event(&self, event: u32, path: Option<&[u16]>) -> Result<()>;
    /// Actual virtual Object.toString of this full same observer allocation.
    fn object_to_string_utf16(&self) -> Result<Vec<u16>>;
}
type WeakObserver = Arc<Weak<Observer>>;
#[cfg(target_os = "android")]
type Watchers = crate::native_sparse_array::SparseArray<WeakObserver>;
// The old Host-only development variant has no Frame SparseArray owner. Its existing ordered
// map is not Android evidence; Android always uses the original shared SparseArray above.
#[cfg(not(target_os = "android"))]
type Watchers = std::collections::BTreeMap<i32, WeakObserver>;
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn path_failure(error: PathError) -> CallbackFailure {
    match native_file_path_client::OperationError::from(error).into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn null(message: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.to_utf16_vec()))
}
extern "C" {
    fn native_file_observer_init() -> i32;
    fn native_file_observer_observe(
        fd: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, i32, *const c_char, usize),
    );
    fn native_file_observer_start(
        fd: i32,
        context: *mut c_void,
        count: usize,
        mask: i32,
        wfds: *mut i32,
        get: unsafe extern "C" fn(*mut c_void, usize, *mut *const c_char) -> bool,
        release: unsafe extern "C" fn(*mut c_void),
    ) -> bool;
    fn native_file_observer_stop(fd: i32, wfds: *const i32, count: usize);
    fn native_platform_string_encoded_length(units: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(units: *const u16, length: usize, output: *mut c_char) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}
/// Holding table: observers / member / same SparseArray weak registrations / same process thread.
/// _observers is the original unused compatibility HashMap: no observer is ever inserted in it.
/// The raw inotify fd is the original scalar, including -1; an init failure still starts the
/// Thread, whose observe logs a short read and returns. No retry/error-ready state is fabricated.
struct ObserverState {
    fd: AtomicI32,
    observers: Mutex<Watchers>,
    _observers: HashMap<i32, WeakObserver>,
}
impl ObserverState {
    fn observe(&self) {
        unsafe {
            native_file_observer_observe(
                self.fd.load(Ordering::Relaxed),
                (self as *const Self).cast_mut().cast(),
                on_event,
            );
        }
    }
    fn select(&self, wfd: i32) -> Option<(Arc<Observer>, Arc<dyn FileObserverDispatch>)> {
        let selected = {
            let mut observers = lock(&self.observers);
            #[cfg(target_os = "android")]
            let weak = observers.get(wfd);
            #[cfg(not(target_os = "android"))]
            let weak = observers.get(&wfd).cloned();
            match weak {
                Some(weak) => match weak.upgrade() {
                    Some(observer) => Some((weak, observer)),
                    None => {
                        #[cfg(target_os = "android")]
                        {
                            observers.remove(wfd);
                        }
                        #[cfg(not(target_os = "android"))]
                        {
                            observers.remove(&wfd);
                        }
                        None
                    }
                },
                None => {
                    #[cfg(target_os = "android")]
                    {
                        observers.remove(wfd);
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        observers.remove(&wfd);
                    }
                    None
                }
            }
        };
        let (weak, observer) = selected?;
        if let Some(source) = observer.callback.retain_for_dispatch() {
            return Some((observer, source));
        }
        // A failed projection may release previously acquired complete source/owner leases.
        // It must run outside the map lock. If a new startWatching replaced this wfd meanwhile,
        // do not remove that registration: compare the same immutable WeakReference capsule,
        // not the observer, descriptor number or an Android object identity/hash.
        let retired = {
            let mut observers = lock(&self.observers);
            #[cfg(target_os = "android")]
            let current = observers.get(wfd);
            #[cfg(not(target_os = "android"))]
            let current = observers.get(&wfd).cloned();
            if current
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &weak))
            {
                #[cfg(target_os = "android")]
                {
                    observers.remove(wfd)
                }
                #[cfg(not(target_os = "android"))]
                {
                    observers.remove(&wfd)
                }
            } else {
                None
            }
        };
        drop(retired);
        drop(observer);
        None
    }
}
#[cfg(target_os = "android")]
impl native_thread_client::RustRun for ObserverState {
    unsafe fn run(&self, _: *const c_void) -> native_thread_client::UncaughtFailure {
        self.observe();
        native_thread_client::UncaughtFailure::success()
    }
}
/// Holding table: state / member / original fd and weak maps / process singleton lifetime.
/// _thread / member / same original Core Thread, with no target→Thread back-edge / process lifetime.
struct ObserverThread {
    state: Arc<ObserverState>,
    #[cfg(target_os = "android")]
    _thread: native_thread_client::Thread,
    #[cfg(not(target_os = "android"))]
    _thread: std::thread::JoinHandle<()>,
}
static THREAD: OnceCell<Result<Arc<ObserverThread>>> = OnceCell::new();
impl ObserverThread {
    fn shared() -> Result<Arc<Self>> {
        THREAD.get_or_init(Self::new).clone()
    }
    fn new() -> Result<Arc<Self>> {
        let state = Arc::new(ObserverState {
            fd: AtomicI32::new(-1),
            observers: Mutex::new(Watchers::new()),
            _observers: HashMap::new(),
        });
        #[cfg(target_os = "android")]
        let thread = unsafe {
            native_thread_client::Thread::from_construction(
                native_core_oj::native_thread::create_named_rust(
                    &"FileObserver".to_utf16_vec(),
                    0,
                    state.clone(),
                ),
            )
            .map_err(|error| CallbackFailure::from_uncaught(error.into_uncaught()))?
        };
        // Original Thread constructor is before init(). A negative fd is a normal stored result.
        state
            .fd
            .store(unsafe { native_file_observer_init() }, Ordering::Relaxed);
        #[cfg(target_os = "android")]
        {
            let started = unsafe { thread.start() };
            if started.code != 0 {
                return Err(native_thread_client::start_failure_uncaught(&started)
                    .map(|error| unsafe { CallbackFailure::from_uncaught(error) })
                    .unwrap_or_else(|| CallbackFailure::new(StartFailure(started))));
            }
        }
        #[cfg(not(target_os = "android"))]
        let thread = {
            let state = state.clone();
            std::thread::Builder::new()
                .name("FileObserver".into())
                .spawn(move || state.observe())
                .map_err(CallbackFailure::new)?
        };
        // No watches can exist until this returns; observe cannot call back into this initializer.
        Ok(Arc::new(Self {
            state,
            _thread: thread,
        }))
    }
    fn start(
        &self,
        files: Option<&dyn FileList>,
        mask: u32,
        observer: &Arc<Observer>,
    ) -> Result<Arc<[i32]>> {
        let files=files.ok_or_else(||null("Attempt to invoke interface method 'int java.util.List.size()' on a null object reference"))?;
        let count = files.size()?;
        if count < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &count.to_string().to_utf16_vec(),
            )));
        }
        let mut paths = Vec::new();
        paths
            .try_reserve_exact(count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for i in 0..count {
            let file=files.get(i)?.ok_or_else(||null("Attempt to invoke virtual method 'java.lang.String java.io.File.getAbsolutePath()' on a null object reference"))?;
            paths.push(file.absolute_file().map_err(path_failure)?);
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(count as usize, -1);
        let mut descriptors: Arc<[i32]> = Arc::from(values.into_boxed_slice());
        let mut carrier = Paths {
            paths,
            current: None,
            failure: None,
        };
        let success = unsafe {
            native_file_observer_start(
                self.state.fd.load(Ordering::Relaxed),
                (&mut carrier as *mut Paths).cast(),
                count as usize,
                mask as i32,
                Arc::get_mut(&mut descriptors).unwrap().as_mut_ptr(),
                get_path,
                release_path,
            )
        };
        if !success {
            return Err(carrier
                .failure
                .take()
                .expect("original pathname conversion failure"));
        }
        let weak = Arc::new(Arc::downgrade(observer)); // One original WeakReference, shared by every wfd.
        {
            let mut observers = lock(&self.state.observers);
            for &wfd in descriptors.iter().filter(|&&fd| fd >= 0) {
                #[cfg(target_os = "android")]
                {
                    observers.put(wfd, weak.clone())?;
                }
                #[cfg(not(target_os = "android"))]
                {
                    observers.insert(wfd, weak.clone());
                }
            }
        }
        Ok(descriptors)
    }
    fn stop(&self, descriptors: &[i32]) {
        unsafe {
            native_file_observer_stop(
                self.state.fd.load(Ordering::Relaxed),
                descriptors.as_ptr(),
                descriptors.len(),
            );
        }
    }
}
#[cfg(target_os = "android")]
struct StartFailure(native_thread_client::StartResult);
#[cfg(target_os = "android")]
impl std::fmt::Debug for StartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Thread.start original outcome {} (native {})",
            self.0.code, self.0.native_error
        )
    }
}
#[cfg(target_os = "android")]
impl std::fmt::Display for StartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}
#[cfg(target_os = "android")]
impl std::error::Error for StartFailure {}
/// Original base fields, retained independently of any one temporary Rust handle.
/// Holding table: thread / member / same singleton / observer retirement;
/// files / member / same caller-supplied live List<File> / observer retirement;
/// callback / inward method projection / same concrete virtual override, no strong self / retirement;
/// descriptors / member / same fixed native int[] / normal stopWatching or final retirement.
/// Java finalize ran on FinalizerDaemon. Native's last legitimate base holder stops on its
/// releasing thread; the original inotify removal needs no Binder identity or thread-local
/// policy. Explicit stop is unchanged, and an accepted callback retains this base through
/// its final return. Actual Wallpaper/IntentFirewall controllers must keep their base with
/// the whole subclass and explicitly stop when retiring their watch; no GC/cleanup thread
/// or strong callback-to-watcher cycle is introduced.
struct Observer {
    thread: Arc<ObserverThread>,
    files: Option<Arc<dyn FileList>>,
    callback: Arc<dyn FileObserverCallback>,
    mask: u32,
    descriptors: Mutex<Option<Arc<[i32]>>>,
}
impl Observer {
    fn stop(&self) {
        let descriptors = lock(&self.descriptors).clone();
        if let Some(descriptors) = descriptors {
            self.thread.stop(&descriptors);
            let retired = lock(&self.descriptors).take();
            drop(retired);
        }
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        self.stop();
    }
}
/// Same original FileObserver base. Clones retain this same base allocation; only its last
/// legitimate holder stops watching. Native owners keep this base with their complete subclass.
/// A callback's inward facade is not an independent whole-observer lifetime capability.
#[derive(Clone)]
pub struct FileObserver(Arc<Observer>);
impl FileObserver {
    /// Original FileObserver(String).
    pub fn new_path(path: Option<&[u16]>, callback: Arc<dyn FileObserverCallback>) -> Result<Self> {
        Self::new_path_with_mask(path, ALL_EVENTS, callback)
    }
    /// Original FileObserver(String,int); new File(path) precedes the delegated constructor.
    pub fn new_path_with_mask(
        path: Option<&[u16]>,
        mask: u32,
        callback: Arc<dyn FileObserverCallback>,
    ) -> Result<Self> {
        let _thread = ObserverThread::shared()?;
        Self::new_file_with_mask(
            Some(FilePath::new(path).map_err(path_failure)?),
            mask,
            callback,
        )
    }
    /// Original FileObserver(File).
    pub fn new_file(
        file: Option<FilePath>,
        callback: Arc<dyn FileObserverCallback>,
    ) -> Result<Self> {
        Self::new_file_with_mask(file, ALL_EVENTS, callback)
    }
    /// Original FileObserver(File,int), preserving Arrays.asList's one nullable slot.
    pub fn new_file_with_mask(
        file: Option<FilePath>,
        mask: u32,
        callback: Arc<dyn FileObserverCallback>,
    ) -> Result<Self> {
        let _thread = ObserverThread::shared()?;
        Self::new_files_with_mask(Some(Arc::new(OneFile(file))), mask, callback)
    }
    /// Original FileObserver(List<File>); the supplied list is retained, not copied.
    pub fn new_files(
        files: Option<Arc<dyn FileList>>,
        callback: Arc<dyn FileObserverCallback>,
    ) -> Result<Self> {
        Self::new_files_with_mask(files, ALL_EVENTS, callback)
    }
    /// Original final constructor retains its exact fields without path/nonnull/mask validation.
    pub fn new_files_with_mask(
        files: Option<Arc<dyn FileList>>,
        mask: u32,
        callback: Arc<dyn FileObserverCallback>,
    ) -> Result<Self> {
        let thread = ObserverThread::shared()?;
        Ok(Self(Arc::new(Observer {
            thread,
            files,
            callback,
            mask,
            descriptors: Mutex::new(None),
        })))
    }
    /// Original startWatching is idempotent only while its descriptor field is nonnull.
    pub fn start_watching(&self) -> Result<()> {
        if lock(&self.0.descriptors).is_none() {
            let descriptors = self
                .0
                .thread
                .start(self.0.files.as_deref(), self.0.mask, &self.0)?;
            let retired = lock(&self.0.descriptors).replace(descriptors);
            drop(retired);
        }
        Ok(())
    }
    /// Original stopWatching: native removal before null publication, without erasing weak
    /// map entries or cancelling already selected callback/source holds.
    pub fn stop_watching(&self) {
        self.0.stop();
    }
}
struct Paths {
    paths: Vec<FilePath>,
    current: Option<Vec<u8>>,
    failure: Option<CallbackFailure>,
}
// ABI-INTEROP: android_os_fileobserver_startWatching
unsafe extern "C" fn get_path(context: *mut c_void, index: usize, output: *mut *const c_char) -> bool {
    let carrier = &mut *context.cast::<Paths>();
    let units = carrier.paths[index].as_utf16();
    let encoded = (|| {
        let length = native_platform_string_encoded_length(units.as_ptr(), units.len());
        let length = length
            .checked_add(1)
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut value = Vec::new();
        value
            .try_reserve_exact(length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        value.resize(length, 0);
        native_platform_string_encode(units.as_ptr(), units.len(), value.as_mut_ptr().cast());
        Ok::<_, CallbackFailure>(value)
    })();
    match encoded {
        Ok(value) => {
            *output = value.as_ptr().cast();
            carrier.current = Some(value);
            true
        }
        Err(error) => {
            carrier.failure = Some(error);
            false
        }
    }
}
// ABI-INTEROP: android_os_fileobserver_startWatching
unsafe extern "C" fn release_path(context: *mut c_void) {
    drop((*context.cast::<Paths>()).current.take());
}
// ABI-INTEROP: android_os_fileobserver_observe
unsafe extern "C" fn on_event(
    context: *mut c_void,
    wfd: i32,
    mask: i32,
    path: *const c_char,
    length: usize,
) {
    let decoded = (|| {
        let path = if path.is_null() {
            None
        } else {
            // Same NewStringUTF validation/reporting pass, then allocation and MUTF-8
            // decode. The original C++ owner has bounded the NUL-terminated event span.
            let count = native_string_utf_length(path);
            if count > i32::MAX as usize {
                return Err(native_throwable_sdk::out_of_memory_message(Some(
                    &format!("NewStringUTF input has 2^31 or more characters: {count}")
                        .to_utf16_vec(),
                )));
            }
            let mut units = Vec::new();
            units
                .try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            units.resize(length, 0);
            let count = native_platform_string_decode(path, units.as_mut_ptr());
            units.truncate(count);
            Some(units)
        };
        Ok::<_, CallbackFailure>(path)
    })();
    let path = match decoded {
        Ok(path) => path,
        Err(original) => {
            describe_and_clear(&original);
            return;
        }
    };
    let state = &*context.cast::<ObserverState>();
    if let Some((observer, source)) = state.select(wfd) {
        if let Err(original) = source.on_event(mask as u32, path.as_deref()) {
            if let Err(escaped) = report_failure(source.as_ref(), &original) {
                describe_and_clear(&escaped);
            }
            drop(original);
        }
        // Both same-object base and complete subclass/source stay held through WTF AND the
        // JNI-style secondary describe/clear. No escaped failure can outlive this source.
        drop(source);
        drop(observer);
    }
}
fn describe_and_clear(original: &CallbackFailure) {
    // ExceptionDescribe may itself fail; ExceptionClear retires that secondary failure too.
    let described = native_throwable_sdk::print_callback_failure(original);
    drop(described);
}
fn report_failure(source: &dyn FileObserverDispatch, original: &CallbackFailure) -> Result<()> {
    let mut message = "Unhandled exception in FileObserver ".to_utf16_vec();
    message.extend(source.object_to_string_utf16()?);
    let cause = native_throwable_sdk::retained_cause(original).unwrap_or_else(|| {
        // An existing Native-only callback error has no Java Throwable readout. Keep its same
        // producer lease through the real WTF handler, without inventing a class, trace or
        // successful stack print. Canonical Throwable callbacks always use the branch above.
        crate::native_log_wtf::Cause {
            context: Box::into_raw(Box::new(original.clone())).cast(),
            release: Some(release_opaque_cause),
            describe: None,
            print_stack: None,
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        }
    });
    unsafe { crate::native_log_wtf::wtf_exception_units(0, LOG_TAG, Some(&message), cause) }.map_err(
        |original| {
            #[cfg(target_os = "android")]
            {
                original.into_callback_failure()
            }
            #[cfg(not(target_os = "android"))]
            {
                CallbackFailure::new(original)
            }
        },
    )?;
    Ok(())
}
// API: M:android.os.FileObserver#onEvent(int,String)
unsafe extern "C" fn release_opaque_cause(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}
