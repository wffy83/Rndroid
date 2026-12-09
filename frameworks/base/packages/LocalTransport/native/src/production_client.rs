// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production application-side dependencies for Native LocalTransport.
//!
//! Settings data remains owned by SettingsProvider and provider lifecycle remains owned by AMS.
//! This adapter only translates the shared D05 ContentResolver observation into LocalTransport's
//! frozen source contract.  Files-directory data comes from the same bound ActivityThread
//! application Context used by the service; no package path is derived here.

use crate::{
    LocalTransportContextSource, LocalTransportFilesDirectoryFacts,
    LocalTransportFilesDirectoryRequest, LocalTransportSettingsEvent,
    LocalTransportSettingsObservation, LocalTransportSettingsReadRequest,
    LocalTransportSettingsRegistration, LocalTransportSettingsSnapshot,
    LOCAL_TRANSPORT_PARAMETERS_SETTING,
};
use native_activity_thread_runtime::{
    ContextFilesDirectoryFacts, ContextStorageKind, NativeApplicationContext,
};
use native_async_task_executor::Executor;
use native_content_runtime::{
    ContentError, ContentObserverChange, ContentObserverServiceEndpoint, ContentQuery,
    ContentQueryObservationRequest, ContentQueryResult, ContentUri, ContentValue,
    NativeContentObserverTransport, NativeContentResolver, ProviderConnectionEvent,
    ProviderConnectionListener,
};
use std::convert::TryFrom;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const API_LEVEL: i32 = 34;
const PER_USER_RANGE: u32 = 100_000;
const SETTINGS_AUTHORITY: &str = "settings";
const SETTINGS_VALUE_COLUMN: &str = "value";
const LOCAL_TRANSPORT_PARAMETERS_URI: &str =
    "content://settings/secure/backup_local_transport_parameters";

fn content_error(operation: &str, error: ContentError) -> String {
    format!("LocalTransport {operation} failed: {error}")
}

fn validate_settings_request(
    resolver: &NativeContentResolver,
    request: &LocalTransportSettingsReadRequest,
) -> Result<i32, String> {
    let user_id = i32::try_from(request.user_id)
        .map_err(|_| "LocalTransport Settings user does not fit API-34 userId".to_owned())?;
    let attribution = resolver.attribution();
    if request.setting_name != LOCAL_TRANSPORT_PARAMETERS_SETTING
        || request.calling_uid != attribution.calling_uid
        || request.calling_package != attribution.calling_package
        || request.calling_uid / PER_USER_RANGE != request.user_id
    {
        return Err(
            "LocalTransport Settings request does not match its bound resolver identity".to_owned(),
        );
    }
    Ok(user_id)
}

fn settings_query() -> Result<ContentQuery, String> {
    Ok(ContentQuery {
        uri: ContentUri::parse(LOCAL_TRANSPORT_PARAMETERS_URI)
            .map_err(|error| content_error("Settings URI", error))?,
        projection: Some(vec![SETTINGS_VALUE_COLUMN.to_owned()]),
        arguments: None,
    })
}

fn snapshot_from_query(
    result: Option<ContentQueryResult>,
    connection_generation: u64,
    user_id: u32,
) -> Result<LocalTransportSettingsSnapshot, String> {
    if connection_generation == 0 {
        return Err(
            "LocalTransport Settings provider returned a zero connection generation".to_owned(),
        );
    }
    let result = result
        .ok_or_else(|| "SettingsProvider returned no result for a Secure query".to_owned())?;
    if result.columns.len() != 1 || result.columns[0] != SETTINGS_VALUE_COLUMN {
        return Err("SettingsProvider returned an unexpected Secure projection".to_owned());
    }
    let value = match result.rows.as_slice() {
        [] => None,
        [row] => match row.as_slice() {
            [ContentValue::Null] => None,
            [ContentValue::String(value)] => Some(value.clone()),
            _ => {
                return Err(
                    "SettingsProvider returned a non-string LocalTransport parameter".to_owned(),
                )
            }
        },
        _ => {
            return Err(
                "SettingsProvider returned duplicate LocalTransport parameter rows".to_owned(),
            )
        }
    };
    Ok(LocalTransportSettingsSnapshot {
        connection_generation,
        settings_generation: result.generation,
        user_id,
        // A result exists only after SettingsProvider has accepted the resolver attribution and
        // its API-34 readable-settings policy. Permission failures remain errors, never snapshots.
        read_access_granted: true,
        value,
    })
}

struct SettingsObservationState {
    resolver: NativeContentResolver,
    query: ContentQuery,
    user_id: u32,
    observer: Arc<dyn Fn(LocalTransportSettingsEvent) + Send + Sync>,
    main_executor: Arc<dyn Executor>,
    active: AtomicBool,
}

impl SettingsObservationState {
    fn live_snapshot(&self) -> Result<LocalTransportSettingsSnapshot, String> {
        let user_id = i32::try_from(self.user_id)
            .map_err(|_| "LocalTransport Settings user no longer fits userId".to_owned())?;
        let result = self
            .resolver
            .query(&self.query, user_id)
            .map_err(|error| content_error("Settings query", error))?;
        let connection_generation = self
            .resolver
            .connection_generation(SETTINGS_AUTHORITY, user_id)
            .ok_or_else(|| {
                "Settings provider connection disappeared after a successful query".to_owned()
            })?;
        snapshot_from_query(result, connection_generation, self.user_id)
    }

    fn publish_live_snapshot(&self) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        match self.live_snapshot() {
            Ok(snapshot) => (self.observer)(LocalTransportSettingsEvent::Published(snapshot)),
            Err(message) => {
                // The frozen LocalTransport event surface has no generic provider-operation error.
                // Retaining the last value is API-34 ContentObserver behavior; the distinct
                // death callback below only makes same-connection publications stale until a
                // replacement provider supplies a newer complete snapshot.
                log::error!("unable to refresh LocalTransport Settings parameters: {message}");
            }
        }
    }

    fn enqueue_connection_event(self: &Arc<Self>, event: ProviderConnectionEvent) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let state = Arc::clone(self);
        if let Err(error) = self.main_executor.execute(Box::new(move || {
            if !state.active.load(Ordering::Acquire) {
                return;
            }
            match event {
                // Publication may be the acquisition performed by register_then_query itself.
                // Re-querying on the next main-Handler turn preserves register-before-read and
                // also covers a provider restart without retaining a Settings value here.
                ProviderConnectionEvent::Published { .. } => state.publish_live_snapshot(),
                ProviderConnectionEvent::Died {
                    connection_generation,
                } => {
                    (state.observer)(LocalTransportSettingsEvent::ProviderDied {
                        connection_generation,
                    });
                    // The death callback itself is the retry trigger: after AMS has removed the
                    // dying provider, one ordinary resolver query starts/waits for its replacement.
                    // A failed reconnect retains the last parsed parameters, matching
                    // KeyValueSettingObserver after a provider loss; no polling or retry thread
                    // is created here.
                    state.publish_live_snapshot();
                }
            }
        })) {
            log::error!("LocalTransport main Handler rejected provider event: {error}");
        }
    }
}

struct SettingsChangeCallback(Arc<SettingsObservationState>);

impl native_content_runtime::ContentObserverCallback for SettingsChangeCallback {
    fn on_change(&self, change: ContentObserverChange) {
        if change.user_id != i32::try_from(self.0.user_id).unwrap_or(-1) {
            log::error!(
                "ignoring cross-user LocalTransport Settings notification for user {}",
                change.user_id
            );
            return;
        }
        // NativeContentObserverTransport has already placed this callback on the application main
        // Handler. Query in the same turn, as KeyValueSettingObserver does in API 34.
        self.0.publish_live_snapshot();
    }
}

struct SettingsConnectionListener(Arc<SettingsObservationState>);

impl ProviderConnectionListener for SettingsConnectionListener {
    fn on_connection_event(&self, event: ProviderConnectionEvent) {
        // Provider publication/death originates outside the application Looper. Always serialize
        // it behind the initial onCreate read and observer turns on LocalTransport's main Handler.
        self.0.enqueue_connection_event(event);
    }
}

struct ProductionSettingsRegistration {
    state: Arc<SettingsObservationState>,
    observation: Option<native_content_runtime::ContentQueryObservation>,
    source_active: Arc<AtomicBool>,
}

impl ProductionSettingsRegistration {
    fn unregister_inner(&mut self) -> Result<(), String> {
        self.state.active.store(false, Ordering::Release);
        self.source_active.store(false, Ordering::Release);
        let Some(observation) = self.observation.take() else {
            return Ok(());
        };
        // Drop the reconnect hook even when ContentService unregister fails. The observer
        // transport is released before its server unregister transaction by D05.
        let native_content_runtime::ContentQueryObservation {
            initial: _,
            observer,
            connection,
        } = observation;
        drop(connection);
        observer
            .unregister()
            .map_err(|error| content_error("Settings observer unregister", error))
    }
}

impl LocalTransportSettingsRegistration for ProductionSettingsRegistration {
    fn unregister(mut self: Box<Self>) -> Result<(), String> {
        self.unregister_inner()
    }
}

impl Drop for ProductionSettingsRegistration {
    fn drop(&mut self) {
        if let Err(message) = self.unregister_inner() {
            log::error!("{message}");
        }
    }
}

/// Production D05-backed implementation of LocalTransport's frozen Settings source.
pub struct ProductionLocalTransportSettingsSource {
    resolver: NativeContentResolver,
    observer_service: Arc<dyn ContentObserverServiceEndpoint>,
    main_executor: Arc<dyn Executor>,
    /// Stable identity of the application-side ContentObserver Binder transport.
    observer_id: u64,
    active: Arc<AtomicBool>,
}

impl ProductionLocalTransportSettingsSource {
    pub fn new(
        resolver: NativeContentResolver,
        observer_service: Arc<dyn ContentObserverServiceEndpoint>,
        main_executor: Arc<dyn Executor>,
        observer_id: u64,
    ) -> Result<Self, String> {
        if observer_id == 0 {
            return Err("LocalTransport ContentObserver Binder identity is zero".to_owned());
        }
        Ok(Self {
            resolver,
            observer_service,
            main_executor,
            observer_id,
            active: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Returns the exact application-main executor that drives this source's observer callbacks.
    /// Process composition must inject this same `Arc` into LocalTransport's endpoint so Binder
    /// capability death is serialized with the service's existing main-Looper work.
    pub fn main_executor(&self) -> Arc<dyn Executor> {
        Arc::clone(&self.main_executor)
    }
}

impl LocalTransportSettingsSource for ProductionLocalTransportSettingsSource {
    fn register_then_read(
        &self,
        request: &LocalTransportSettingsReadRequest,
        observer: Arc<dyn Fn(LocalTransportSettingsEvent) + Send + Sync>,
    ) -> Result<LocalTransportSettingsObservation, String> {
        let user_id = validate_settings_request(&self.resolver, request)?;
        let query = settings_query()?;
        if self.active.swap(true, Ordering::AcqRel) {
            return Err("LocalTransport Settings observer registered more than once".to_owned());
        }
        let state = Arc::new(SettingsObservationState {
            resolver: self.resolver.clone(),
            query: query.clone(),
            user_id: request.user_id,
            observer,
            main_executor: Arc::clone(&self.main_executor),
            active: AtomicBool::new(true),
        });
        let transport = match NativeContentObserverTransport::new(
            self.observer_id,
            Some(Arc::clone(&self.main_executor)),
            Arc::new(SettingsChangeCallback(Arc::clone(&state))),
        ) {
            Ok(transport) => transport,
            Err(error) => {
                state.active.store(false, Ordering::Release);
                self.active.store(false, Ordering::Release);
                return Err(content_error("ContentObserver construction", error));
            }
        };
        let mut observation =
            match self
                .resolver
                .register_then_query(ContentQueryObservationRequest {
                    service: Arc::clone(&self.observer_service),
                    query: &query,
                    observer: transport,
                    connection_listener: Arc::new(SettingsConnectionListener(Arc::clone(&state))),
                    notify_for_descendants: false,
                    default_user_id: user_id,
                    target_sdk: API_LEVEL,
                }) {
                Ok(observation) => observation,
                Err(error) => {
                    state.active.store(false, Ordering::Release);
                    self.active.store(false, Ordering::Release);
                    return Err(content_error("register-before-query", error));
                }
            };
        let connection_generation = match self
            .resolver
            .connection_generation(SETTINGS_AUTHORITY, user_id)
        {
            Some(generation) => generation,
            None => {
                state.active.store(false, Ordering::Release);
                self.active.store(false, Ordering::Release);
                drop(observation);
                return Err(
                    "Settings provider connection disappeared after initial query".to_owned(),
                );
            }
        };
        // Consume D05's transaction result into LocalTransport's one authoritative observed
        // parameter state; the registration lease must not retain a second Settings value copy.
        let initial_result = observation.initial.take();
        let initial_snapshot =
            match snapshot_from_query(initial_result, connection_generation, request.user_id) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    state.active.store(false, Ordering::Release);
                    self.active.store(false, Ordering::Release);
                    drop(observation);
                    return Err(error);
                }
            };
        Ok(LocalTransportSettingsObservation {
            initial_snapshot,
            registration: Box::new(ProductionSettingsRegistration {
                state,
                observation: Some(observation),
                source_active: Arc::clone(&self.active),
            }),
        })
    }
}

/// Production ActivityThread-backed implementation of LocalTransport's frozen Context source.
#[derive(Clone)]
pub struct ProductionLocalTransportContextSource {
    application_context: NativeApplicationContext,
}

impl ProductionLocalTransportContextSource {
    /// `application_context` must be the clone exposed by the same bound ActivityThread that owns
    /// the LocalTransport service. It may be supplied before bindApplication; reads fail closed
    /// until LoadedApk storage and AppData effects are attached.
    pub fn new(application_context: NativeApplicationContext) -> Self {
        Self {
            application_context,
        }
    }
}

fn map_context_facts(
    request: &LocalTransportFilesDirectoryRequest,
    facts: ContextFilesDirectoryFacts,
) -> Result<LocalTransportFilesDirectoryFacts, String> {
    let receipt = facts.storage_receipt.as_ref().ok_or_else(|| {
        "LocalTransport storage consumer has no bound Storage receipt".to_owned()
    })?;
    if facts.package_name != request.package_name
        || facts.uid != request.uid
        || facts.user_id != request.user_id
        || facts.package_generation == 0
        || receipt.generation == 0
        || facts.storage_kind != ContextStorageKind::CredentialProtected
    {
        return Err(
            "bound ActivityThread Context returned mismatched LocalTransport storage facts"
                .to_owned(),
        );
    }
    Ok(LocalTransportFilesDirectoryFacts {
        package_name: facts.package_name,
        uid: facts.uid,
        user_id: facts.user_id,
        credential_protected: true,
        ce_unlocked: receipt.credential_encrypted_storage_unlocked,
        app_data_prepared: receipt.app_data_prepared,
        path: facts.path,
    })
}

impl LocalTransportContextSource for ProductionLocalTransportContextSource {
    fn credential_protected_files_directory(
        &self,
        request: &LocalTransportFilesDirectoryRequest,
    ) -> Result<LocalTransportFilesDirectoryFacts, native_handler_runtime::CallbackFailure> {
        if request.package_name != crate::PACKAGE_NAME
            || request.uid % PER_USER_RANGE != crate::SYSTEM_UID
            || request.uid / PER_USER_RANGE != request.user_id
        {
            return Err(crate::context_boundary("invalid LocalTransport Context identity"));
        }
        let facts = self
            .application_context
            .credential_protected_files_directory()?;
        map_context_facts(request, facts).map_err(crate::context_boundary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn settings_result_retains_owner_and_connection_generations() {
        let snapshot = snapshot_from_query(
            Some(ContentQueryResult {
                columns: vec![SETTINGS_VALUE_COLUMN.to_owned()],
                rows: vec![vec![ContentValue::String("is_encrypted=true".to_owned())]],
                generation: 91,
            }),
            7,
            10,
        )
        .unwrap();
        assert_eq!(snapshot.connection_generation, 7);
        assert_eq!(snapshot.settings_generation, 91);
        assert_eq!(snapshot.user_id, 10);
        assert_eq!(snapshot.value.as_deref(), Some("is_encrypted=true"));
        assert!(snapshot.read_access_granted);
    }

    #[test]
    fn settings_result_rejects_wrong_shape_and_duplicate_rows() {
        let wrong_column = ContentQueryResult {
            columns: vec!["name".to_owned()],
            rows: vec![vec![ContentValue::String(
                LOCAL_TRANSPORT_PARAMETERS_SETTING.to_owned(),
            )]],
            generation: 1,
        };
        assert!(snapshot_from_query(Some(wrong_column), 1, 0).is_err());
        let duplicates = ContentQueryResult {
            columns: vec![SETTINGS_VALUE_COLUMN.to_owned()],
            rows: vec![vec![ContentValue::Null], vec![ContentValue::Null]],
            generation: 2,
        };
        assert!(snapshot_from_query(Some(duplicates), 1, 0).is_err());
    }

    #[test]
    fn context_mapping_requires_bound_generation_identity_and_ce_kind() {
        let request = LocalTransportFilesDirectoryRequest {
            package_name: "com.android.localtransport".to_owned(),
            uid: 1_001_000,
            user_id: 10,
        };
        let facts = ContextFilesDirectoryFacts {
            package_name: request.package_name.clone(),
            uid: request.uid,
            user_id: request.user_id,
            package_generation: 4,
            storage_kind: ContextStorageKind::CredentialProtected,
            storage_receipt: Some(native_activity_thread_runtime::ContextStorageReceipt {
                generation: 9,
                credential_encrypted_storage_unlocked: true,
                app_data_prepared: true,
            }),
            path: PathBuf::from("/owner/ce/com.android.localtransport/files"),
        };
        let mapped = map_context_facts(&request, facts.clone()).unwrap();
        assert!(mapped.credential_protected);
        assert!(mapped.ce_unlocked);
        assert!(mapped.app_data_prepared);

        let mut stale = facts;
        stale.storage_receipt.as_mut().unwrap().generation = 0;
        assert!(map_context_facts(&request, stale).is_err());
    }
}
