// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ProgressReporter.java
//   Copyright (C) 2016 The Android Open Source Project

//! Reached internal.util.ProgressReporter state and its original local IProgressListener.
//! Remote listener wire payloads and segments are not implemented by this current-user path.

#[cfg(not(native_framework_libcore))]
extern crate self as native_progress_reporter;
#[cfg(not(native_framework_libcore))]
extern crate native_remote_callback_list;

use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, StatusCode};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_remote_callback_list::RemoteCallbackList;
use std::sync::{Arc, Mutex};

/// The current path's live Bundle projection: nullable Intent.EXTRA_TITLE CharSequence.
/// Every progress callback retains the same mutable extras identity, not a copied snapshot.
#[derive(Default)]
pub struct ProgressExtras {
    title: Mutex<Option<Vec<u16>>>,
}

impl ProgressExtras {
    /// Reads the current nullable title without changing the retained extras.
    pub fn title(&self) -> Option<Vec<u16>> {
        self.title.lock().expect("ProgressReporter extras lock").clone()
    }
}

/// Original local Stub callbacks. Results preserve Binder's actual Throwable classification.
pub trait ProgressCallbacks: Send + Sync + 'static {
    /// onStarted(id, null).
    fn on_started(&self, id: i32) -> binder::Result<()>;
    /// onProgress(id, progress, the same Bundle).
    fn on_progress(&self, id: i32, progress: i32, extras: &Arc<ProgressExtras>) -> binder::Result<()>;
    /// onFinished(id, null).
    fn on_finished(&self, id: i32) -> binder::Result<()>;
}

/// Binder listener interface used by ProgressReporter.
pub trait IProgressListener: Interface {}
declare_binder_interface! {
    IProgressListener["android.os.IProgressListener"] {
        native: BnProgressListener(on_transact),
        proxy: BpProgressListener,
    }
}
impl IProgressListener for Binder<BnProgressListener> {}
impl IProgressListener for BpProgressListener {}

fn on_transact(_: &dyn IProgressListener, code: TransactionCode,
    _: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    // This batch's UserProgressListener is a local Stub. Never acknowledge an unpaired
    // external Bundle transaction as if its callback had run.
    if (1..=3).contains(&code) { Err(StatusCode::INVALID_OPERATION) }
    else { Err(StatusCode::UNKNOWN_TRANSACTION) }
}

struct Stub { _callbacks: Arc<dyn ProgressCallbacks> }
impl Interface for Stub {}
impl IProgressListener for Stub {}

/// One original local Stub identity, retained both by its Binder and registration cookie.
pub struct ProgressListener {
    binder: SpIBinder,
    callbacks: Arc<dyn ProgressCallbacks>,
}

impl ProgressListener {
    /// Creates the original listener at the UserState constructor, without a Handler or IPC.
    pub fn new(callbacks: Arc<dyn ProgressCallbacks>) -> Self {
        let binder = BnProgressListener::new_binder(Stub { _callbacks: callbacks.clone() },
            BinderFeatures::default()).as_binder();
        Self { binder, callbacks }
    }

    /// UserController's direct completion when no user unlock will be scheduled.
    pub fn notify_finished(&self, id: i32) -> Result<(), CallbackFailure> {
        catch_remote(self.callbacks.on_finished(id))
    }
}

struct Cookie(Arc<dyn ProgressCallbacks>);
enum Stage { Init, Started, Finished }
struct State { stage: Stage, progress: i32 }

/// Original per-UserState reporter. No process-global progress cache or executor is introduced.
pub struct ProgressReporter {
    id: i32,
    monitor: Monitor,
    state: Mutex<State>,
    extras: Arc<ProgressExtras>,
    listeners: Arc<RemoteCallbackList>,
}

#[derive(Clone, Copy)]
enum Event { Started, Progress(i32), Finished }

impl ProgressReporter {
    /// Original ProgressReporter(id) field initialization.
    pub fn new(id: i32) -> Self {
        Self { id, monitor: Monitor::new(), state: Mutex::new(State { stage: Stage::Init, progress: 0 }),
            extras: Arc::new(ProgressExtras::default()), listeners: RemoteCallbackList::new() }
    }

    /// Original nullable addListener; a finished list refuses registration but still notifies
    /// the supplied local listener immediately, as the Java switch does after register.
    pub fn add_listener(&self, listener: Option<&ProgressListener>) -> Result<(), CallbackFailure> {
        let Some(listener) = listener else { return Ok(()); };
        let _monitor = self.monitor.enter();
        self.listeners.register_with_cookie(listener.binder.clone(),
            Some(Arc::new(Cookie(listener.callbacks.clone())))).map_err(status_failure)?;
        let (started, finished, progress) = {
            let state = self.state.lock().expect("ProgressReporter state lock");
            (matches!(state.stage, Stage::Started), matches!(state.stage, Stage::Finished), state.progress)
        };
        let result = if started {
            listener.callbacks.on_started(self.id).and_then(|_| {
                listener.callbacks.on_progress(self.id, progress, &self.extras)
            })
        } else if finished { listener.callbacks.on_finished(self.id) } else { Ok(()) };
        catch_remote(result)
    }

    /// Changes STATE_STARTED before notifying onStarted and the current zero progress.
    pub fn start(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let progress = {
            let mut state = self.state.lock().expect("ProgressReporter state lock");
            state.stage = Stage::Started;
            state.progress
        };
        self.notify(Event::Started)?;
        self.notify(Event::Progress(progress))
    }

    /// Original setProgress(progress,100,title) for the active full-range user unlock segment.
    pub fn set_progress(&self, progress: i32, title: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        {
            let mut state = self.state.lock().expect("ProgressReporter state lock");
            if !matches!(state.stage, Stage::Started) { return Err(not_started()); }
            state.progress = progress.clamp(0, 100);
        }
        if let Some(title) = title {
            *self.extras.title.lock().expect("ProgressReporter extras lock") = Some(title);
        }
        self.notify(Event::Progress(progress.clamp(0, 100)))
    }

    /// Sets STATE_FINISHED, notifies, then kills the original callback list. An unchecked
    /// callback failure exits before kill, retaining exactly the original partial state.
    pub fn finish(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.state.lock().expect("ProgressReporter state lock").stage = Stage::Finished;
        self.notify(Event::Finished)?;
        self.listeners.kill().map_err(status_failure)
    }

    fn notify(&self, event: Event) -> Result<(), CallbackFailure> {
        let snapshot = self.listeners.begin_broadcast_explicit().map_err(native_failure)?;
        for index in (0..snapshot.callbacks().len()).rev() {
            let callbacks = &snapshot.cookie(index).and_then(|cookie| cookie.downcast_ref::<Cookie>())
                .expect("original local progress listener cookie").0;
            catch_remote(match event {
                Event::Started => callbacks.on_started(self.id),
                Event::Progress(progress) => callbacks.on_progress(self.id, progress, &self.extras),
                Event::Finished => callbacks.on_finished(self.id),
            })?;
        }
        snapshot.finish().map_err(native_failure)
    }
}

fn catch_remote(result: binder::Result<()>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(status) if native_binder_death::is_remote_aidl_exception_status(&status) => Ok(()),
        Err(status) => Err(status_failure(status)),
    }
}

fn status_failure(status: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(status)
}

fn native_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

fn not_started() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        java_error: false, thread_death: false, runtime_exception: true,
        unknown_host: false, dead_system: false,
    };
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let description = native_throwable_text_abi::Description::utf8(
        "java.lang.IllegalStateException", Some("Must be started to change progress"));
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, native_stack_trace_capture()),
        (&READOUT as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    status_failure(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
        Some("Must be started to change progress")).with_local_exception(original))
}
