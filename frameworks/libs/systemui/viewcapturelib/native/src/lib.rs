// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native body of the original view_capture static APP library. Its own
//! singleton, HandlerThread, window list and view pool remain here; no state is
//! transferred to Launcher, the framework or SystemUI's process.
mod listeners;
mod looper_executor;
mod view_properties;
mod view_ref;
mod window_listener;
mod settings_aware;
mod capture_handle;
mod dump_callback;
mod capture_scope;

use listeners::Listeners;
use looper_executor::{LooperExecutor, Task};
use view_ref::ViewRef;
use window_listener::WindowListener;
use native_application_abi::SharedReference;
use native_application_client::InwardApplicationContext;
use native_choreographer_client::Choreographer;
use native_handler_runtime::CallbackFailure;
use native_view_client::OwnerBackedge;
use std::sync::{Arc, Mutex, MutexGuard};

pub use capture_handle::CaptureHandle;
pub use settings_aware::{ViewCaptureLease, ViewCaptureStatics};

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poison| poison.into_inner())
}
// Existing log property opt-in; no owning diagnostic state or extra thread.
pub(crate) fn diagnostic(phase: &str, detail: std::fmt::Arguments<'_>) {
    if native_log_output::is_loggable("NativeViewCapture", 2) {
        native_log_output::info_record(native_log_output::MAIN, "NativeViewCapture",
            &format!("phase={phase} {detail}"));
    }
}
pub(crate) fn missing() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original ViewCapture capture/source was retired"))
}
pub(crate) struct ViewCapture {
 source: OwnerBackedge,
    
    pub(crate) context: InwardApplicationContext,
    pub(crate) main: LooperExecutor, pub(crate) background: LooperExecutor,
    pub(crate) choreographer: Choreographer, pub(crate) memory_size: usize,
    listeners: Listeners, enabled: Mutex<bool>, pool: Mutex<Option<Arc<ViewRef>>>,
    // The subclass's original mDumpCallback field is supplied by its own body.
    pub(crate) settings: Mutex<Option<dump_callback::SettingsFields>>,
}
impl ViewCapture {
    pub(crate) fn source(&self) -> OwnerBackedge { self.source.clone() }
    pub(crate) unsafe fn construct_base(
        context: InwardApplicationContext, main: LooperExecutor,
        choreographer: Choreographer, background: LooperExecutor) -> Result<Arc<Self>, CallbackFailure> {
        // Original field initialization: listeners, pool, enabled=true.
        let listeners = Listeners::new()?;
        let pool = ViewRef::new();
        // The original SettingsAwareViewCapture.INSTANCE is the process-life
        // class-static root. Its same mutable mListeners/pool remain shared.
        let same = Arc::new_cyclic(|same| Self { source: OwnerBackedge::new(same), context,
            main, background, choreographer, memory_size: 2000, listeners, enabled: Mutex::new(true),
            pool: Mutex::new(Some(pool)),
            settings: Mutex::new(None) });
        // Base constructor's submission precedes subclass callback/observer
        // construction. Later failure never cancels this accepted Runnable.
        let owner = same.clone(); let source = same.source().rooted_shared()?;
        let accepted = source.clone();
        let task = Task::new(move || owner.init_pool(300, &accepted), source);
        same.background.execute(&task)?;
        Ok(same)
    }
    pub(crate) unsafe fn initialize_settings(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let settings = dump_callback::SettingsFields::new(self)?;
        let old = lock(&self.settings).replace(settings);
        drop(old);
        self.request_settings_update()?;
        self.register_settings_observer()
    }
    pub(crate) fn take_pool_node(&self) -> Arc<ViewRef> {
        // Original MAIN-only pool. No callback, field issuance or fallible
        // publication occurs between its two reference assignments.
        let head = lock(&self.pool).clone();
        let Some(head) = head else { return ViewRef::new(); };
        let old = std::mem::replace(&mut *lock(&self.pool), head.next());
        head.set_next(None);
        drop(old);
        head
    }
    pub(crate) fn add_to_pool(&self, start: &Arc<ViewRef>, end: &Arc<ViewRef>) {
        let head = lock(&self.pool).clone();
        end.set_next(head.as_ref());
        let old = lock(&self.pool).replace(start.clone());
        drop(old);
    }
    fn init_pool(self: &Arc<Self>, size: usize, admitted_source: &SharedReference) -> Result<(), CallbackFailure> {
        let start = ViewRef::new(); let mut end = start.clone();
        for _ in 0..size {
            let next = ViewRef::new();
            end.set_next(Some(&next)); end = next;
        }
        let owner = self.clone(); let source = admitted_source.clone();
        let task = Task::new(move || {
            owner.add_to_pool(&start, &end);
            diagnostic("pool_initialized", format_args!("added_nodes={}", size + 1));
            Ok(())
        }, source);
        self.main.execute(&task)
    }
    pub(crate) unsafe fn enable_or_disable(&self, enabled: bool) -> Result<(), CallbackFailure> {
        *lock(&self.enabled) = enabled;
        self.listeners.for_each(|window| window.detach())?;
        if enabled { self.listeners.for_each(|window| window.attach())?; }
        diagnostic("listeners_updated", format_args!("enabled={enabled}"));
        Ok(())
    }
    pub(crate) unsafe fn start_capture(self: &Arc<Self>, window: &native_window_client::Window)
        -> Result<CaptureHandle, CallbackFailure> {
        let title = window.attributes_title()?;
        let name = if title.is_empty() { window.to_string_units()? } else { title };
        let root = window.decor_view_result()?;
        let listener = WindowListener::new(self, &root, name)?;
        if *lock(&self.enabled) {
            let same = listener.clone(); let source = listener.source().rooted_shared()?;
            let task = Task::new(move || same.attach(), source);
            // MAIN inline attach precedes list insertion, as in the original.
            self.main.execute(&task)?;
        }
        self.listeners.add(&listener)?;
        CaptureHandle::new(self, &listener)
    }
    pub(crate) unsafe fn close(&self, listener: &Arc<WindowListener>) -> Result<(), CallbackFailure> {
        self.listeners.remove(listener)?;
        listener.detach()
    }
}
