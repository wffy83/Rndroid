// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubbleDataRepository constructor and the startup sanitize decision.
//! No disk read, overflow load or submitted IO job exists in this entry prefix.
use crate::{bubble_data::BubbleMetadataFlagListener, bubble_persistent_repository::BubblePersistentRepository,
    bubble_volatile_repository::BubbleVolatileRepository, handler_executor::HandlerExecutor};
use native_application_abi::SourceBinding;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

/// Same original repositories and suppression-listener field, not an empty
/// recovery substitute or a second persistence/cache owner.
pub struct BubbleDataRepository {
    volatile: Arc<BubbleVolatileRepository>,
    _persistent: Arc<BubblePersistentRepository>,
    _launcher_apps: native_context_sdk::LauncherApps,
    _main_executor: Arc<HandlerExecutor>,
    // The native spelling erases only the callback class type: it retains the
    // actual supplied callback Arc, not a rebuilt controller/parallel state.
    suppression_listener: Mutex<Option<Arc<dyn BubbleMetadataFlagListener>>>,
    source: SourceBinding,
}
impl BubbleDataRepository {
    /// Original volatile constructor precedes persistent filesDir/File/AtomicFile.
    /// The original initial Job is null; this entry submits no coroutine/task.
    pub fn new(context: &InwardApplicationContext, launcher_apps: native_context_sdk::LauncherApps,
        main_executor: Arc<HandlerExecutor>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let volatile = BubbleVolatileRepository::new(launcher_apps.clone());
        let persistent = BubblePersistentRepository::new(context)?;
        Ok(Arc::new(Self { volatile, _persistent: persistent, _launcher_apps: launcher_apps,
            _main_executor: main_executor, suppression_listener: Mutex::new(None), source }))
    }
    /// Original lateinit field assignment stores this same callback. Initializing
    /// the owner does not invoke it or prematurely acquire an Application root.
    pub fn set_suppression_changed_listener(&self, listener: Arc<dyn BubbleMetadataFlagListener>) {
        let retired = lock(&self.suppression_listener).replace(listener);
        drop(retired);
    }
    /// The actual caller supplies users.map(UserInfo.id) in original list order.
    /// Persist is reached only if the SAME volatile repository reports a change.
    /// The startup empty state is evaluated, never replaced by a constant false.
    pub fn sanitize_bubbles(&self, user_ids: &[i32]) -> Result<(), CallbackFailure> {
        if self.volatile.sanitize_bubbles(user_ids) { self.persist_to_disk()?; }
        Ok(())
    }
    fn persist_to_disk(&self) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: original Bubble repository source retired")))?;
        // This unselected changed-state path is not implemented as an empty
        // write, successful Job, cancellation, or swallowed Java exception.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NativeDiagnostic: Bubble queued persistence/recovery is not migrated")))
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
