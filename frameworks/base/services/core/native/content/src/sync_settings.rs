// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncManager's two original ContentObserver paths. The Settings values and provider holders
//! remain in the shared Settings client; only the original SyncManager fields live here.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentError, ContentObserverServiceEndpoint,
    ContentObserverTransport, ContentUri, NativeContentObserverTransport, NativeContentResolver,
};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The original Context's resolver and the existing process Settings reader. This carrier
/// neither creates a Context nor copies the Global provider holder.
#[derive(Clone)]
pub struct SyncSettingsContext {
    pub resolver: NativeContentResolver,
    pub settings: NativeSettingsIntClient,
    pub observers: Arc<dyn ContentObserverServiceEndpoint>,
    pub user_id: i32,
    pub target_sdk: i32,
}

impl SyncSettingsContext {
    fn register(
        &self,
        name: &str,
        observer: Arc<dyn ContentObserverTransport>,
    ) -> Result<(), CallbackFailure> {
        let uri = ContentUri::parse(format!("content://settings/global/{name}"))
            .map_err(ContentError::into_callback_failure)?;
        // API-34 ignores the original register return, including an ignored remote failure.
        self.resolver
            .register_retained_content_observer(
                &self.observers,
                &uri,
                false,
                observer,
                self.user_id,
                self.target_sdk,
            )
            .map_err(ContentError::into_callback_failure)?;
        Ok(())
    }

    fn unregister(
        &self,
        observer: &Arc<dyn ContentObserverTransport>,
    ) -> Result<(), CallbackFailure> {
        self.resolver
            .unregister_retained_content_observer(&self.observers, observer)
            .map_err(ContentError::into_callback_failure)
    }
}

/// Original volatile mProvisioned and its constructor-local observer. This is constructed
/// after the SyncLoopWakeLock and before the accounts receiver/adapter allowlist.
pub struct SyncProvisionedState {
    context: SyncSettingsContext,
    provisioned: AtomicBool,
    // The anonymous observer captures SyncManager, but SyncManager has no reverse strong
    // field for this constructor-local observer. The resolver/service owns its live transport.
    observer: Mutex<Option<Weak<dyn ContentObserverTransport>>>,
}

impl SyncProvisionedState {
    pub fn new(context: SyncSettingsContext) -> Arc<Self> {
        Arc::new(Self {
            context,
            provisioned: AtomicBool::new(false),
            observer: Mutex::new(None),
        })
    }

    pub fn is_provisioned(&self) -> bool {
        self.provisioned.load(Ordering::SeqCst)
    }

    fn refresh(&self) -> Result<(), CallbackFailure> {
        // Java's volatile compound assignment reads the old field before evaluating the
        // Settings call; it is not an atomic read-modify-write operation.
        let previous = self.is_provisioned();
        let value = self.context.settings.global("device_provisioned", 0)? != 0;
        self.provisioned.store(previous | value, Ordering::SeqCst);
        Ok(())
    }

    fn unregister_observer(&self) -> Result<(), CallbackFailure> {
        // ContentObserver.releaseContentObserver returns null after the first release. Keep
        // that identity transition separate from the remote unregister call and its failure.
        let observer = lock(&self.observer).take();
        if let Some(observer) = observer.and_then(|observer| observer.upgrade()) {
            self.context.unregister(&observer)?;
        }
        Ok(())
    }

    pub fn initialize(
        self: &Arc<Self>,
        sync_handler_monitor: &Monitor,
    ) -> Result<(), CallbackFailure> {
        self.provisioned.store(
            self.context.settings.global("device_provisioned", 0)? != 0,
            Ordering::SeqCst,
        );
        if self.is_provisioned() {
            return Ok(());
        }
        let state = self.clone();
        let observer: Arc<dyn ContentObserverTransport> =
            NativeContentObserverTransport::new_fallible_direct_original(
                allocate_content_observer_id(),
                Arc::new(move |_| {
                    state.refresh()?;
                    if state.is_provisioned() {
                        state.unregister_observer()?;
                    }
                    Ok(())
                }),
            )
            .map_err(ContentError::into_callback_failure)?;
        *lock(&self.observer) = Some(Arc::downgrade(&observer));
        let _guard = sync_handler_monitor.enter();
        self.context
            .register("device_provisioned", observer.clone())?;
        self.refresh()?;
        if self.is_provisioned() {
            self.unregister_observer()?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SyncConstantsValues {
    pub initial_retry_seconds: i32,
    pub retry_increase_factor: f32,
    pub max_retry_seconds: i32,
    pub max_retries_with_standby_exemption: i32,
    pub exemption_whitelist_seconds: i32,
}

impl Default for SyncConstantsValues {
    fn default() -> Self {
        Self {
            initial_retry_seconds: 30,
            retry_increase_factor: 2.0,
            max_retry_seconds: 3_600,
            max_retries_with_standby_exemption: 5,
            exemption_whitelist_seconds: 600,
        }
    }
}

/// Slog.wtf remains an injected logging operation because its original failure must propagate.
pub trait SyncConstantsDiagnostics: Send + Sync {
    fn bad_constants(&self, value: Option<&str>) -> Result<(), CallbackFailure>;
}

pub struct SyncManagerConstants {
    context: SyncSettingsContext,
    background: Handler,
    monitor: Monitor,
    values: Mutex<SyncConstantsValues>,
    diagnostics: Arc<dyn SyncConstantsDiagnostics>,
    observer: Mutex<Option<Arc<dyn ContentObserverTransport>>>,
}

impl SyncManagerConstants {
    pub fn new(
        context: SyncSettingsContext,
        background: Handler,
        diagnostics: Arc<dyn SyncConstantsDiagnostics>,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            background,
            monitor: Monitor::new(),
            values: Mutex::new(SyncConstantsValues::default()),
            diagnostics,
            observer: Mutex::new(None),
        })
    }

    pub fn values(&self) -> SyncConstantsValues {
        let _guard = self.monitor.enter();
        *lock(&self.values)
    }

    /// PHASE_ACTIVITY_MANAGER_READY posts register-then-refresh on BackgroundThread. The
    /// ContentObserver itself has a null Handler and refreshes on its delivery thread.
    pub fn start(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let this = self.clone();
        match HandlerExecutor::new(&self.background).execute_fallible(move || {
            let existing = lock(&this.observer).clone();
            let observer = if let Some(observer) = existing {
                observer
            } else {
                let owner = this.clone();
                let observer: Arc<dyn ContentObserverTransport> =
                    NativeContentObserverTransport::new_fallible_direct_original(
                        allocate_content_observer_id(),
                        Arc::new(move |_| owner.refresh()),
                    )
                    .map_err(ContentError::into_callback_failure)?;
                *lock(&this.observer) = Some(observer.clone());
                observer
            };
            this.context.register("sync_manager_constants", observer)?;
            this.refresh()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn refresh(&self) -> Result<(), CallbackFailure> {
        let _guard = self.monitor.enter();
        let raw = self
            .context
            .settings
            .global_string("sync_manager_constants")?;
        let mut parsed = BTreeMap::new();
        if let Some(raw) = raw.as_deref() {
            // TextUtils.SimpleStringSplitter omits a trailing empty segment, but does not
            // omit an interior empty segment. Java String.trim removes only <= U+0020.
            for pair in raw.split_terminator(',') {
                let Some((key, value)) = pair.split_once('=') else {
                    parsed.clear();
                    self.diagnostics.bad_constants(Some(raw))?;
                    break;
                };
                parsed.insert(
                    key.trim_matches(|c| c <= '\u{20}'),
                    value.trim_matches(|c| c <= '\u{20}'),
                );
            }
        }
        let integer = |name: &str, fallback| {
            parsed
                .get(name)
                .and_then(|value| {
                    native_decimal_parse::i32_from_utf16(&value.to_utf16_vec())
                })
                .unwrap_or(fallback)
        };
        // Preserve assignment order: each setter happens only after the original read/parser
        // catch has returned. A wtf failure therefore leaves all preceding values unchanged.
        *lock(&self.values) = SyncConstantsValues {
            initial_retry_seconds: integer("initial_sync_retry_time_in_seconds", 30),
            max_retry_seconds: integer("max_sync_retry_time_in_seconds", 3_600),
            retry_increase_factor: parsed
                .get("retry_time_increase_factor")
                .and_then(|value| native_float_client::parse(value).ok())
                .unwrap_or(2.0),
            max_retries_with_standby_exemption: integer(
                "max_retries_with_app_standby_exemption",
                5,
            ),
            exemption_whitelist_seconds: integer(
                "exemption_temp_whitelist_duration_in_seconds",
                600,
            ),
        };
        Ok(())
    }
}
