// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DataLoaderManager's exact HandlerThread and connection state machine.

use super::system_server::{
    DataLoaderComponentName, DataLoaderDiagnostics, DataLoaderPackageCaller,
    DataLoaderPackageResolver, DataLoaderServiceBindRequest, DataLoaderServiceBindingCallbacks,
    DataLoaderServiceBindingEffects,
};
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong,
};
use native_framework::native_binder_process::BinderTransactionContext;
use native_data_loader_aidl::aidl::android::content::pm::DataLoaderParamsParcel::DataLoaderParamsParcel;
use native_data_loader_aidl::aidl::android::content::pm::FileSystemControlParcel::FileSystemControlParcel;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoader::{BnDataLoader, IDataLoader};
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderStatusListener::{
    BnDataLoaderStatusListener, IDataLoaderStatusListener,
};
use native_data_loader_aidl::aidl::android::content::pm::InstallationFileParcel::InstallationFileParcel;
use native_framework::native_handler_runtime::{
    HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_DEFAULT,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

pub(crate) const DATA_LOADER_MANAGER_THREAD_NAME: &str = "DataLoaderManager";
const DATA_LOADER_DESTROYED: i32 = 0;
const DATA_LOADER_BINDING: i32 = 1;
const DATA_LOADER_BOUND: i32 = 2;
const DATA_LOADER_CREATED: i32 = 3;
const DATA_LOADER_STARTED: i32 = 4;
const DATA_LOADER_STOPPED: i32 = 5;
const DATA_LOADER_IMAGE_READY: i32 = 6;
const DATA_LOADER_IMAGE_NOT_READY: i32 = 7;
const DATA_LOADER_UNAVAILABLE: i32 = 8;
const DATA_LOADER_UNRECOVERABLE: i32 = 9;

pub(crate) struct NativeDataLoaderRuntime {
    inner: Arc<RuntimeInner>,
    handler: TypedHandler<RuntimeEvent>,
    thread: Mutex<Option<HandlerThread>>,
}

/// Immutable inputs owned by one pending DataLoader bind generation.
///
/// The runtime allocates `connection_id` only after accepting this complete request, so Package
/// revalidation identity, callback ownership and delayed Handler work cannot be assembled from
/// fields belonging to different Binder calls.
pub(crate) struct PendingDataLoaderBinding {
    pub(crate) id: i32,
    pub(crate) requested_component: DataLoaderComponentName,
    pub(crate) resolved_component: DataLoaderComponentName,
    pub(crate) caller: DataLoaderPackageCaller,
    pub(crate) package_resolver: Arc<dyn DataLoaderPackageResolver>,
    pub(crate) delay_millis: u64,
    pub(crate) listener: Strong<dyn IDataLoaderStatusListener>,
}

struct RuntimeInner {
    connections: Mutex<RuntimeConnections>,
    bindings: RwLock<Option<Arc<dyn DataLoaderServiceBindingEffects>>>,
    diagnostics: Arc<dyn DataLoaderDiagnostics>,
    next_connection_id: AtomicU64,
    handler: Mutex<Option<TypedHandler<RuntimeEvent>>>,
}

#[derive(Default)]
struct RuntimeConnections {
    stopped: bool,
    cancelling: BTreeSet<i32>,
    active: BTreeMap<i32, Arc<DataLoaderConnection>>,
    all: BTreeMap<u64, Arc<DataLoaderConnection>>,
}

struct DataLoaderConnection {
    id: i32,
    connection_id: u64,
    requested_component: DataLoaderComponentName,
    component: DataLoaderComponentName,
    owner: DataLoaderPackageCaller,
    package_resolver: Arc<dyn DataLoaderPackageResolver>,
    route: Arc<StatusRoute>,
    scoped_loader: Strong<dyn IDataLoader>,
    scoped_listener: Strong<dyn IDataLoaderStatusListener>,
    inner: Weak<RuntimeInner>,
    state: Mutex<ConnectionState>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BindingPhase {
    Scheduled,
    Binding,
    AwaitingConnection,
    Connected,
    Terminal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LoaderPhase {
    Bound,
    Creating,
    Created,
    Starting,
    Started,
    Stopping,
    Stopped,
    Preparing,
    Terminal,
}

struct ConnectionState {
    binding: BindingPhase,
    loader_phase: LoaderPhase,
    cleaned: bool,
    loader: Option<Strong<dyn IDataLoader>>,
    endpoint: Option<SpIBinder>,
    loader_death: Option<DeathRecipient>,
    listener_endpoint: Option<SpIBinder>,
    listener_death: Option<DeathRecipient>,
}

impl Default for ConnectionState {
    fn default() -> Self {
        Self {
            binding: BindingPhase::Scheduled,
            loader_phase: LoaderPhase::Bound,
            cleaned: false,
            loader: None,
            endpoint: None,
            loader_death: None,
            listener_endpoint: None,
            listener_death: None,
        }
    }
}

struct StatusRoute {
    id: i32,
    owner_uid: i32,
    user_id: i32,
    downstream: Strong<dyn IDataLoaderStatusListener>,
    service_uid: Mutex<Option<i32>>,
    connection: Mutex<Weak<DataLoaderConnection>>,
}

struct ScopedDataLoaderEndpoint {
    id: i32,
    connection: Weak<DataLoaderConnection>,
}

struct ScopedDataLoaderStatusListener {
    route: Arc<StatusRoute>,
}

enum RuntimeEvent {
    Bind {
        connection: Arc<DataLoaderConnection>,
    },
    Connected {
        connection: Arc<DataLoaderConnection>,
        component: DataLoaderComponentName,
        endpoint: SpIBinder,
    },
    Disconnected {
        connection: Arc<DataLoaderConnection>,
        component: DataLoaderComponentName,
    },
    BindingDied {
        connection: Arc<DataLoaderConnection>,
        component: DataLoaderComponentName,
    },
    NullBinding {
        connection: Arc<DataLoaderConnection>,
        component: DataLoaderComponentName,
    },
    LoaderBinderDied {
        connection: Arc<DataLoaderConnection>,
    },
    ListenerBinderDied {
        connection: Arc<DataLoaderConnection>,
    },
    ServiceReportedTerminal {
        connection: Arc<DataLoaderConnection>,
        request_loader_destroy: bool,
    },
}

struct RuntimeDispatcher {
    inner: Weak<RuntimeInner>,
}

impl TypedEventDispatcher<RuntimeEvent> for RuntimeDispatcher {
    fn dispatch(&self, event: RuntimeEvent) {
        if let Some(inner) = self.inner.upgrade() {
            inner.dispatch(event);
        }
    }
}

impl NativeDataLoaderRuntime {
    pub(crate) fn new(diagnostics: Arc<dyn DataLoaderDiagnostics>) -> Result<Self, String> {
        let thread = HandlerThread::start(DATA_LOADER_MANAGER_THREAD_NAME, THREAD_PRIORITY_DEFAULT)
            .map_err(|error| format!("starting DataLoaderManager HandlerThread: {error}"))?;
        let inner = Arc::new(RuntimeInner {
            connections: Mutex::new(RuntimeConnections::default()),
            bindings: RwLock::new(None),
            diagnostics,
            next_connection_id: AtomicU64::new(1),
            handler: Mutex::new(None),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<RuntimeEvent>> = Arc::new(RuntimeDispatcher {
            inner: Arc::downgrade(&inner),
        });
        // API 34 uses `new Handler(mThread.getLooper())`, not a shared process Handler.
        let handler = thread.create_handler(false, false).typed(dispatcher);
        *lock_unpoisoned(&inner.handler) = Some(handler.clone());
        Ok(Self {
            inner,
            handler,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub(crate) fn attach_bindings(
        &self,
        bindings: Arc<dyn DataLoaderServiceBindingEffects>,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .bindings
            .write()
            .map_err(|_| "DataLoaderManager D03 injection lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "DataLoaderManager D03 binding edge was injected more than once".to_owned(),
            );
        }
        *slot = Some(bindings);
        Ok(())
    }

    pub(crate) fn has_bindings(&self) -> bool {
        self.inner
            .bindings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    pub(crate) fn active_id_matches(
        &self,
        id: i32,
        caller: DataLoaderPackageCaller,
    ) -> Option<bool> {
        lock_unpoisoned(&self.inner.connections)
            .active
            .get(&id)
            .map(|connection| connection.owner_matches(caller))
    }

    pub(crate) fn has_foreign_connection(&self, id: i32, caller: DataLoaderPackageCaller) -> bool {
        lock_unpoisoned(&self.inner.connections)
            .all
            .values()
            .any(|connection| connection.id == id && !connection.owner_matches(caller))
    }

    pub(crate) fn request_binding(&self, request: PendingDataLoaderBinding) -> Result<(), String> {
        let PendingDataLoaderBinding {
            id,
            requested_component,
            resolved_component: component,
            caller,
            package_resolver,
            delay_millis,
            listener,
        } = request;
        let connection_id = self
            .inner
            .next_connection_id
            .fetch_add(1, Ordering::Relaxed);
        let route = Arc::new(StatusRoute {
            id,
            owner_uid: caller.uid,
            user_id: caller.user_id,
            downstream: listener,
            service_uid: Mutex::new(None),
            connection: Mutex::new(Weak::new()),
        });
        let connection = Arc::new_cyclic(|weak| {
            let scoped_loader = BnDataLoader::new_binder(
                ScopedDataLoaderEndpoint {
                    id,
                    connection: weak.clone(),
                },
                BinderFeatures::default(),
            );
            let scoped_listener = BnDataLoaderStatusListener::new_binder(
                ScopedDataLoaderStatusListener {
                    route: Arc::clone(&route),
                },
                BinderFeatures::default(),
            );
            DataLoaderConnection {
                id,
                connection_id,
                requested_component: requested_component.clone(),
                component: component.clone(),
                owner: caller,
                package_resolver: package_resolver.clone(),
                route: Arc::clone(&route),
                scoped_loader,
                scoped_listener,
                inner: Arc::downgrade(&self.inner),
                state: Mutex::new(ConnectionState::default()),
            }
        });
        *lock_unpoisoned(&route.connection) = Arc::downgrade(&connection);
        {
            let mut connections = lock_unpoisoned(&self.inner.connections);
            if connections.stopped {
                return Err("DataLoaderManager is shutting down".to_owned());
            }
            if connections.cancelling.contains(&id) {
                return Err(format!("DataLoader ID {id} is being cancelled"));
            }
            if connections
                .all
                .values()
                .any(|candidate| candidate.id == id && !candidate.owner_matches(caller))
            {
                return Err(format!("DataLoader ID {id} is owned by another caller"));
            }
            connections.all.insert(connection_id, connection.clone());
        }
        if let Err(error) = connection.attach_listener_death() {
            connection.terminate(false);
            return Err(error);
        }
        // The Java connection constructor calls this synchronously before postDelayed.
        if let Err(error) = connection.report_status(DATA_LOADER_BINDING) {
            connection.terminate(false);
            return Err(format!("reporting DataLoader binding: {error:?}"));
        }
        let options = MessageOptions {
            object_equality_key: Some(connection_id),
            ..MessageOptions::default()
        };
        if let Err(error) = self.handler.send_delayed(
            RuntimeEvent::Bind {
                connection: connection.clone(),
            },
            delay_millis,
            options,
        ) {
            connection.terminate(false);
            return Err(format!("posting DataLoader bind: {error}"));
        }
        // A listener callback may synchronously cancel while DATA_LOADER_BINDING is delivered,
        // before the delayed message exists. Recheck after enqueue to close that cancellation
        // window; a later cancellation removes the same equality-keyed message itself.
        if connection.is_cleaned() {
            self.inner.cancel_queued_bind(connection_id);
            return Err("DataLoader binding was cancelled during its callback".to_owned());
        }
        Ok(())
    }

    pub(crate) fn loader(
        &self,
        id: i32,
        caller: DataLoaderPackageCaller,
    ) -> Result<Option<Strong<dyn IDataLoader>>, String> {
        let connection = lock_unpoisoned(&self.inner.connections)
            .active
            .get(&id)
            .cloned();
        let Some(connection) = connection else { return Ok(None) };
        if !connection.caller_allowed(caller) {
            return Err(format!("DataLoader ID {id} is owned by another caller"));
        }
        Ok(connection.scoped_loader_if_connected())
    }

    pub(crate) fn destroy_and_unbind(
        &self,
        id: i32,
        caller: DataLoaderPackageCaller,
    ) -> Result<(), String> {
        let connections = {
            let mut connections = lock_unpoisoned(&self.inner.connections);
            if connections
                .all
                .values()
                .any(|connection| connection.id == id && !connection.caller_allowed(caller))
            {
                return Err(format!("DataLoader ID {id} is owned by another caller"));
            }
            connections.cancelling.insert(id);
            connections
                .all
                .values()
                .filter(|connection| connection.id == id)
                .cloned()
                .collect::<Vec<_>>()
        };
        // Cancellation owns the complete ID generation set: queued binds, retries and active.
        // No PackageInstaller session state is copied into DataLoaderManager.
        for connection in connections {
            connection.terminate(true);
        }
        lock_unpoisoned(&self.inner.connections)
            .cancelling
            .remove(&id);
        Ok(())
    }

    pub(crate) fn diagnostic_error(&self, message: &str) {
        self.inner.diagnostics.error(message);
    }

    pub(crate) fn shutdown(&self) -> Result<(), String> {
        self.cleanup_connections();
        let thread = {
            let mut slot = self
                .thread
                .lock()
                .map_err(|_| "DataLoaderManager HandlerThread lock is poisoned".to_owned())?;
            let Some(thread) = slot.as_ref() else { return Ok(()) };
            if thread.is_current_thread() {
                return Err("DataLoaderManager HandlerThread cannot join itself".to_owned());
            }
            slot.take()
                .expect("DataLoaderManager HandlerThread was present")
        };
        thread
            .quit(true)
            .map_err(|error| format!("quitting DataLoaderManager HandlerThread: {error}"))?;
        thread
            .join()
            .map_err(|_| "joining DataLoaderManager HandlerThread panicked".to_owned())?
            .map_err(|error| format!("DataLoaderManager HandlerThread exited: {error}"))
    }

    fn cleanup_connections(&self) {
        let all = {
            let mut connections = lock_unpoisoned(&self.inner.connections);
            connections.stopped = true;
            connections.all.values().cloned().collect::<Vec<_>>()
        };
        for connection in all {
            connection.terminate(true);
        }
        *lock_unpoisoned(&self.inner.handler) = None;
        self.inner
            .bindings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }

    pub(crate) fn handler_thread_name(&self) -> &'static str {
        DATA_LOADER_MANAGER_THREAD_NAME
    }
}

impl RuntimeInner {
    fn dispatch(self: &Arc<Self>, event: RuntimeEvent) {
        match event {
            RuntimeEvent::Bind { connection } => self.bind(connection),
            RuntimeEvent::Connected {
                connection,
                component,
                endpoint,
            } => connection.connected(component, endpoint),
            RuntimeEvent::Disconnected {
                connection,
                component,
            } => {
                if !connection.accepts_component(&component) {
                    return;
                }
                self.diagnostics.info(&format!(
                    "DataLoader {} disconnected from {}, but will try to recover",
                    connection.id,
                    component.flatten()
                ));
                connection.unexpected_loss();
            }
            RuntimeEvent::BindingDied {
                connection,
                component,
            } => {
                if !connection.accepts_component(&component) {
                    return;
                }
                self.diagnostics.info(&format!(
                    "DataLoader {} binding to {} died",
                    connection.id,
                    component.flatten()
                ));
                connection.unexpected_loss();
            }
            RuntimeEvent::NullBinding {
                connection,
                component,
            } => {
                if !connection.accepts_component(&component) {
                    return;
                }
                self.diagnostics.info(&format!(
                    "DataLoader {} failed to start at {}",
                    connection.id,
                    component.flatten()
                ));
                connection.unexpected_loss();
            }
            RuntimeEvent::LoaderBinderDied { connection } => {
                self.diagnostics
                    .info(&format!("DataLoader {} died", connection.id));
                connection.unexpected_loss();
            }
            RuntimeEvent::ListenerBinderDied { connection } => {
                self.diagnostics.info(&format!(
                    "DataLoader {} listener died; cancelling its binding",
                    connection.id
                ));
                connection.terminate(true);
            }
            RuntimeEvent::ServiceReportedTerminal {
                connection,
                request_loader_destroy,
            } => {
                connection.terminate(request_loader_destroy);
            }
        }
    }

    fn bind(self: &Arc<Self>, connection: Arc<DataLoaderConnection>) {
        if lock_unpoisoned(&self.connections).stopped || !connection.begin_bind() {
            return;
        }
        // The synchronous query only decides whether bindToDataLoader may accept the request.
        // Re-enter Package after the delay so disable/uninstall, direct-boot, instant-app and
        // visibility changes cannot turn that earlier result into an authorization token. D03's
        // system-identity ActiveServices call below then performs its own fresh exported,
        // permission, user and Package resolution checks before recording the connection.
        if let Err(error) = connection.revalidate_component() {
            self.diagnostics.error(&format!(
                "DataLoader {} bind-time Package validation failed: {error}",
                connection.id
            ));
            connection.terminate(false);
            return;
        }
        let bindings = self
            .bindings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let Some(bindings) = bindings else {
            self.diagnostics
                .error("DataLoader D03 binding edge is not attached");
            connection.terminate(false);
            return;
        };
        let callbacks: Arc<dyn DataLoaderServiceBindingCallbacks> = connection.clone();
        let request = DataLoaderServiceBindRequest {
            connection_id: connection.connection_id,
            component: connection.component.clone(),
            user_id: connection.owner.user_id,
            auto_create: true,
        };
        let result = bindings.bind_data_loader_service(request, callbacks);
        match result {
            Ok(true) if connection.finish_bind() => {}
            Ok(true) => {
                // Cancellation raced the synchronous bind. The bind now exists, so compensate.
                let _ = bindings.unbind_data_loader_service(connection.connection_id);
                connection.terminate(false);
            }
            Ok(false) => {
                self.diagnostics.error(&format!(
                    "Failed to bind to {} for ID={}",
                    connection.component.flatten(),
                    connection.id
                ));
                connection.terminate(false);
                // API 34 calls unbindService even when bindServiceAsUser returns false.
                let _ = bindings.unbind_data_loader_service(connection.connection_id);
            }
            Err(error) => {
                self.diagnostics.error(&format!(
                    "Failed to bind to {} for ID={}: {error}",
                    connection.component.flatten(),
                    connection.id
                ));
                connection.terminate(false);
                let _ = bindings.unbind_data_loader_service(connection.connection_id);
            }
        }
    }

    fn post(&self, event: RuntimeEvent) {
        let handler = lock_unpoisoned(&self.handler).clone();
        if let Some(handler) = handler {
            if let Err(error) = handler.send(event, MessageOptions::default()) {
                self.diagnostics
                    .error(&format!("DataLoader callback rejected by Handler: {error}"));
            }
        }
    }

    fn remove_connection(&self, connection: &Arc<DataLoaderConnection>) -> bool {
        let mut connections = lock_unpoisoned(&self.connections);
        let current = connections
            .active
            .get(&connection.id)
            .map(|current| Arc::ptr_eq(current, connection))
            .unwrap_or(false);
        if current {
            connections.active.remove(&connection.id);
        }
        if connections
            .all
            .get(&connection.connection_id)
            .map(|candidate| Arc::ptr_eq(candidate, connection))
            .unwrap_or(false)
        {
            connections.all.remove(&connection.connection_id);
        }
        current
    }

    fn cancel_queued_bind(&self, connection_id: u64) {
        if let Some(handler) = lock_unpoisoned(&self.handler).as_ref() {
            let _ = handler
                .handler()
                .remove_callbacks_and_equal_messages(Some(connection_id));
        }
    }
}

impl DataLoaderConnection {
    fn revalidate_component(&self) -> Result<(), String> {
        revalidate_component(
            self.package_resolver.as_ref(),
            &self.requested_component,
            &self.component,
            self.owner,
        )
    }

    fn owner_matches(&self, caller: DataLoaderPackageCaller) -> bool {
        self.owner.uid == caller.uid && self.owner.user_id == caller.user_id
    }

    fn caller_allowed(&self, caller: DataLoaderPackageCaller) -> bool {
        caller.user_id == self.owner.user_id && self.route.caller_uid_allowed(caller.uid)
    }

    fn accepts_component(self: &Arc<Self>, component: &DataLoaderComponentName) -> bool {
        if &self.component == component {
            return true;
        }
        if let Some(inner) = self.inner.upgrade() {
            inner.diagnostics.error(&format!(
                "DataLoader {} callback component mismatch: expected {}, received {}",
                self.id,
                self.component.flatten(),
                component.flatten()
            ));
        }
        self.unexpected_loss();
        false
    }

    fn attach_listener_death(self: &Arc<Self>) -> Result<(), String> {
        let mut endpoint = self.route.downstream.as_binder();
        if !endpoint.is_remote() {
            return Ok(());
        }
        let weak = Arc::downgrade(self);
        let mut recipient = DeathRecipient::new(move || {
            if let Some(connection) = weak.upgrade() {
                if let Some(inner) = connection.inner.upgrade() {
                    inner.post(RuntimeEvent::ListenerBinderDied { connection });
                }
            }
        });
        endpoint
            .link_to_death(&mut recipient)
            .map_err(|error| format!("linking DataLoader listener death: {error:?}"))?;
        let mut state = lock_unpoisoned(&self.state);
        if state.cleaned {
            drop(state);
            let _ = endpoint.unlink_to_death(&mut recipient);
            return Err("DataLoader connection was cancelled while linking listener".to_owned());
        }
        state.listener_endpoint = Some(endpoint);
        state.listener_death = Some(recipient);
        Ok(())
    }

    fn begin_bind(&self) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        if state.cleaned || state.binding != BindingPhase::Scheduled {
            return false;
        }
        state.binding = BindingPhase::Binding;
        true
    }

    fn is_cleaned(&self) -> bool {
        lock_unpoisoned(&self.state).cleaned
    }

    fn finish_bind(&self) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        if state.cleaned || state.binding != BindingPhase::Binding {
            return false;
        }
        state.binding = BindingPhase::AwaitingConnection;
        true
    }

    fn connected(self: &Arc<Self>, component: DataLoaderComponentName, endpoint: SpIBinder) {
        if !self.accepts_component(&component) {
            return;
        }
        let loader = match endpoint.clone().into_interface::<dyn IDataLoader>() {
            Ok(loader) => loader,
            Err(error) => {
                if let Some(inner) = self.inner.upgrade() {
                    inner.diagnostics.info(&format!(
                        "DataLoader {} returned an invalid endpoint from {}: {error:?}",
                        self.id,
                        component.flatten()
                    ));
                }
                // Descriptor/cast failure is the Native equivalent of asInterface returning null:
                // terminate this generation and run the normal onNullBinding unbind/report path.
                self.unexpected_loss();
                return;
            }
        };
        let Some(inner) = self.inner.upgrade() else { return };
        let mut linked_endpoint = endpoint;
        let weak = Arc::downgrade(self);
        let mut recipient = DeathRecipient::new(move || {
            if let Some(connection) = weak.upgrade() {
                if let Some(inner) = connection.inner.upgrade() {
                    inner.post(RuntimeEvent::LoaderBinderDied { connection });
                }
            }
        });
        let mut state = lock_unpoisoned(&self.state);
        if state.cleaned
            || !matches!(
                state.binding,
                BindingPhase::AwaitingConnection | BindingPhase::Connected
            )
        {
            drop(state);
            self.unbind_effect();
            return;
        }
        {
            let mut connections = lock_unpoisoned(&inner.connections);
            if connections.stopped {
                drop(connections);
                drop(state);
                self.terminate(false);
                return;
            }
            if let Some(bound) = connections.active.get(&self.id) {
                if !Arc::ptr_eq(bound, self) {
                    drop(connections);
                    drop(state);
                    self.terminate(false);
                    return;
                }
            } else {
                connections.active.insert(self.id, Arc::clone(self));
            }
        }
        // ServiceConnection may reconnect the identical generation. Replace its old Binder death
        // registration without changing the ID arbitration or creating a second connection.
        let old_endpoint = state.endpoint.take();
        let old_death = state.loader_death.take();
        state.loader = Some(loader);
        state.endpoint = Some(linked_endpoint.clone());
        state.binding = BindingPhase::Connected;
        state.loader_phase = LoaderPhase::Bound;
        if linked_endpoint.is_remote() {
            if let Err(error) = linked_endpoint.link_to_death(&mut recipient) {
                drop(state);
                inner.diagnostics.error(&format!(
                    "Failed to link to DataLoader's death: {}: {error}",
                    self.id
                ));
                let removed = self.terminate(false);
                if let (Some(mut endpoint), Some(mut death)) = (old_endpoint, old_death) {
                    let _ = endpoint.unlink_to_death(&mut death);
                }
                if removed {
                    let _ = self.report_status(DATA_LOADER_DESTROYED);
                }
                return;
            }
            state.loader_death = Some(recipient);
        }
        drop(state);
        if let (Some(mut endpoint), Some(mut death)) = (old_endpoint, old_death) {
            let _ = endpoint.unlink_to_death(&mut death);
        }
        if self.report_status(DATA_LOADER_BOUND).is_err() {
            self.terminate(true);
        }
    }

    fn scoped_loader_if_connected(&self) -> Option<Strong<dyn IDataLoader>> {
        let state = lock_unpoisoned(&self.state);
        (!state.cleaned && state.binding == BindingPhase::Connected)
            .then(|| self.scoped_loader.clone())
    }

    fn remote_for_command(
        &self,
        allowed: &[LoaderPhase],
        next: LoaderPhase,
    ) -> binder::Result<(Strong<dyn IDataLoader>, LoaderPhase)> {
        let mut state = lock_unpoisoned(&self.state);
        if state.cleaned || state.binding != BindingPhase::Connected {
            return Err(illegal_state("DataLoader connection is no longer bound"));
        }
        if !allowed.contains(&state.loader_phase) {
            return Err(illegal_state(format!(
                "DataLoader {} command is invalid in {:?}",
                self.id, state.loader_phase
            )));
        }
        let Some(loader) = state.loader.clone() else {
            return Err(illegal_state("DataLoader endpoint is unavailable"));
        };
        let previous = state.loader_phase;
        state.loader_phase = next;
        Ok((loader, previous))
    }

    fn rollback_command(&self, in_flight: LoaderPhase, previous: LoaderPhase) {
        let mut state = lock_unpoisoned(&self.state);
        if !state.cleaned && state.loader_phase == in_flight {
            state.loader_phase = previous;
        }
    }

    fn observe_service_status(self: &Arc<Self>, status: i32) {
        {
            let mut state = lock_unpoisoned(&self.state);
            if !state.cleaned {
                state.loader_phase = match status {
                    DATA_LOADER_CREATED => LoaderPhase::Created,
                    DATA_LOADER_STARTED => LoaderPhase::Started,
                    DATA_LOADER_STOPPED => LoaderPhase::Stopped,
                    DATA_LOADER_IMAGE_READY | DATA_LOADER_IMAGE_NOT_READY => LoaderPhase::Started,
                    DATA_LOADER_DESTROYED | DATA_LOADER_UNAVAILABLE | DATA_LOADER_UNRECOVERABLE => {
                        LoaderPhase::Terminal
                    }
                    _ => state.loader_phase,
                };
            }
        }
        if matches!(
            status,
            DATA_LOADER_DESTROYED | DATA_LOADER_UNAVAILABLE | DATA_LOADER_UNRECOVERABLE
        ) {
            // User-provided status arrives on a Binder callback thread. Cleanup is serialized on
            // DataLoaderManager's Handler so no nested destroy/unbind is made into the reporting
            // service; Incremental's API-34 FSM makes the same deadlock-avoidance handoff.
            if let Some(inner) = self.inner.upgrade() {
                inner.post(RuntimeEvent::ServiceReportedTerminal {
                    connection: Arc::clone(self),
                    request_loader_destroy: status != DATA_LOADER_DESTROYED,
                });
            }
        }
    }

    fn unexpected_loss(self: &Arc<Self>) {
        let removed = self.terminate(false);
        if removed {
            let _ = self.report_status(DATA_LOADER_DESTROYED);
        }
    }

    /// Makes one connection generation terminal and releases every capability outside locks.
    /// Returns whether this generation occupied the active ID and therefore owns DESTROYED.
    fn terminate(self: &Arc<Self>, request_loader_destroy: bool) -> bool {
        struct Cleanup {
            loader: Option<Strong<dyn IDataLoader>>,
            endpoint: Option<SpIBinder>,
            loader_death: Option<DeathRecipient>,
            listener_endpoint: Option<SpIBinder>,
            listener_death: Option<DeathRecipient>,
            needs_unbind: bool,
        }

        let cleanup = {
            let mut state = lock_unpoisoned(&self.state);
            if state.cleaned {
                return false;
            }
            let needs_unbind = matches!(
                state.binding,
                BindingPhase::AwaitingConnection | BindingPhase::Connected
            );
            state.cleaned = true;
            state.binding = BindingPhase::Terminal;
            state.loader_phase = LoaderPhase::Terminal;
            Cleanup {
                loader: request_loader_destroy
                    .then(|| state.loader.take())
                    .flatten(),
                endpoint: state.endpoint.take(),
                loader_death: state.loader_death.take(),
                listener_endpoint: state.listener_endpoint.take(),
                listener_death: state.listener_death.take(),
                needs_unbind,
            }
        };
        let removed = self
            .inner
            .upgrade()
            .map(|inner| {
                inner.cancel_queued_bind(self.connection_id);
                inner.remove_connection(self)
            })
            .unwrap_or(false);
        if let Some(loader) = cleanup.loader {
            let _ = loader.r#destroy(self.id);
        }
        if cleanup.needs_unbind {
            self.unbind_effect();
        }
        if let (Some(mut endpoint), Some(mut death)) = (cleanup.endpoint, cleanup.loader_death) {
            let _ = endpoint.unlink_to_death(&mut death);
        }
        if let (Some(mut endpoint), Some(mut death)) =
            (cleanup.listener_endpoint, cleanup.listener_death)
        {
            let _ = endpoint.unlink_to_death(&mut death);
        }
        removed
    }

    fn unbind_effect(&self) {
        let bindings = self.inner.upgrade().and_then(|inner| {
            inner
                .bindings
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        });
        if let Some(bindings) = bindings {
            let _ = bindings.unbind_data_loader_service(self.connection_id);
        }
    }

    fn report_status(&self, status: i32) -> binder::Result<()> {
        self.route.downstream.r#onStatusChanged(self.id, status)
    }
}

fn revalidate_component(
    package_resolver: &dyn DataLoaderPackageResolver,
    requested: &DataLoaderComponentName,
    expected: &DataLoaderComponentName,
    owner: DataLoaderPackageCaller,
) -> Result<(), String> {
    let current = package_resolver
        .resolve_data_loader_service(requested, owner)?
        .ok_or_else(|| {
            format!(
                "{} is no longer a visible enabled ACTION_LOAD_DATA service for user {}",
                requested.flatten(),
                owner.user_id
            )
        })?;
    if &current != expected {
        return Err(format!(
            "{} changed resolution from {} to {}",
            requested.flatten(),
            expected.flatten(),
            current.flatten()
        ));
    }
    Ok(())
}

impl DataLoaderServiceBindingCallbacks for DataLoaderConnection {
    fn on_service_connected(
        self: Arc<Self>,
        component: DataLoaderComponentName,
        endpoint: SpIBinder,
    ) {
        if let Some(inner) = self.inner.upgrade() {
            inner.post(RuntimeEvent::Connected {
                connection: self.clone(),
                component,
                endpoint,
            });
        }
    }

    fn on_service_disconnected(self: Arc<Self>, component: DataLoaderComponentName) {
        if let Some(inner) = self.inner.upgrade() {
            inner.post(RuntimeEvent::Disconnected {
                connection: self.clone(),
                component,
            });
        }
    }

    fn on_binding_died(self: Arc<Self>, component: DataLoaderComponentName) {
        if let Some(inner) = self.inner.upgrade() {
            inner.post(RuntimeEvent::BindingDied {
                connection: self.clone(),
                component,
            });
        }
    }

    fn on_null_binding(self: Arc<Self>, component: DataLoaderComponentName) {
        if let Some(inner) = self.inner.upgrade() {
            inner.post(RuntimeEvent::NullBinding {
                connection: self.clone(),
                component,
            });
        }
    }
}

impl Interface for ScopedDataLoaderEndpoint {}

impl ScopedDataLoaderEndpoint {
    fn connection(&self, id: i32) -> binder::Result<Arc<DataLoaderConnection>> {
        if id != self.id {
            return Err(security(format!(
                "DataLoader session mismatch: expected {}, received {id}",
                self.id
            )));
        }
        let transaction = BinderTransactionContext::capture();
        let uid = i32::try_from(transaction.calling_uid())
            .map_err(|_| security("DataLoader caller UID exceeds Android signed range"))?;
        let connection = self
            .connection
            .upgrade()
            .ok_or_else(|| illegal_state("DataLoader connection has been released"))?;
        if !connection.route.caller_uid_allowed(uid) {
            return Err(security(format!(
                "DataLoader {} is not callable by UID {uid}",
                self.id
            )));
        }
        Ok(connection)
    }
}

impl IDataLoader for ScopedDataLoaderEndpoint {
    fn r#create(
        &self,
        data_loader_id: i32,
        params: &DataLoaderParamsParcel,
        control: &FileSystemControlParcel,
        listener: &Strong<dyn IDataLoaderStatusListener>,
    ) -> binder::Result<()> {
        let connection = self.connection(data_loader_id)?;
        if listener.as_binder() != connection.route.downstream.as_binder() {
            return Err(security(
                "DataLoader create listener does not belong to this session",
            ));
        }
        let (loader, previous) =
            connection.remote_for_command(&[LoaderPhase::Bound], LoaderPhase::Creating)?;
        let result = loader.r#create(data_loader_id, params, control, &connection.scoped_listener);
        if result.is_err() {
            connection.rollback_command(LoaderPhase::Creating, previous);
        }
        result
    }

    fn r#start(&self, data_loader_id: i32) -> binder::Result<()> {
        let connection = self.connection(data_loader_id)?;
        let (loader, previous) = connection.remote_for_command(
            &[LoaderPhase::Created, LoaderPhase::Stopped],
            LoaderPhase::Starting,
        )?;
        let result = loader.r#start(data_loader_id);
        if result.is_err() {
            connection.rollback_command(LoaderPhase::Starting, previous);
        }
        result
    }

    fn r#stop(&self, data_loader_id: i32) -> binder::Result<()> {
        let connection = self.connection(data_loader_id)?;
        let (loader, previous) = connection.remote_for_command(
            &[
                LoaderPhase::Created,
                LoaderPhase::Starting,
                LoaderPhase::Started,
                LoaderPhase::Stopped,
            ],
            LoaderPhase::Stopping,
        )?;
        let result = loader.r#stop(data_loader_id);
        if result.is_err() {
            connection.rollback_command(LoaderPhase::Stopping, previous);
        }
        result
    }

    fn r#destroy(&self, data_loader_id: i32) -> binder::Result<()> {
        let connection = self.connection(data_loader_id)?;
        connection.terminate(true);
        Ok(())
    }

    fn r#prepareImage(
        &self,
        data_loader_id: i32,
        added_files: &[InstallationFileParcel],
        removed_files: &[String],
    ) -> binder::Result<()> {
        let connection = self.connection(data_loader_id)?;
        let (loader, previous) =
            connection.remote_for_command(&[LoaderPhase::Started], LoaderPhase::Preparing)?;
        // Values are never cached or reconstructed here: capabilities and file results remain
        // owned by PackageInstaller/Incremental and the application DataLoader endpoint.
        let result = loader.r#prepareImage(data_loader_id, added_files, removed_files);
        if result.is_err() {
            connection.rollback_command(LoaderPhase::Preparing, previous);
        }
        result
    }
}

impl Interface for ScopedDataLoaderStatusListener {}

impl IDataLoaderStatusListener for ScopedDataLoaderStatusListener {
    fn r#onStatusChanged(&self, data_loader_id: i32, status: i32) -> binder::Result<()> {
        if data_loader_id != self.route.id {
            return Err(security(format!(
                "DataLoader status session mismatch: expected {}, received {data_loader_id}",
                self.route.id
            )));
        }
        let transaction = BinderTransactionContext::capture();
        let uid = i32::try_from(transaction.calling_uid())
            .map_err(|_| security("DataLoader service UID exceeds Android signed range"))?;
        self.route.record_service_uid(uid)?;
        if let Some(connection) = lock_unpoisoned(&self.route.connection).upgrade() {
            connection.observe_service_status(status);
        }
        // A successful oneway enqueue is not fabricated into a create/start/prepare result.
        self.route
            .downstream
            .r#onStatusChanged(data_loader_id, status)
    }
}

impl StatusRoute {
    fn caller_uid_allowed(&self, uid: i32) -> bool {
        uid == self.owner_uid || *lock_unpoisoned(&self.service_uid) == Some(uid)
    }

    fn record_service_uid(&self, uid: i32) -> binder::Result<()> {
        let user_id = uid.div_euclid(100_000);
        if user_id != self.user_id {
            return Err(security(format!(
                "DataLoader status came from user {user_id}, expected {}",
                self.user_id
            )));
        }
        let mut service_uid = lock_unpoisoned(&self.service_uid);
        match *service_uid {
            Some(expected) if expected != uid => Err(security(format!(
                "DataLoader status UID changed from {expected} to {uid}"
            ))),
            Some(_) => Ok(()),
            None => {
                *service_uid = Some(uid);
                Ok(())
            }
        }
    }
}

impl Drop for NativeDataLoaderRuntime {
    fn drop(&mut self) {
        self.cleanup_connections();
        let Ok(slot) = self.thread.get_mut() else { return };
        let Some(thread) = slot.take() else { return };
        let _ = thread.quit(true);
        if !thread.is_current_thread() {
            let _ = thread.join();
        }
    }
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::revalidate_component;
    use super::super::system_server::{
        DataLoaderComponentName, DataLoaderPackageCaller, DataLoaderPackageResolver,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct RevalidationResolver {
        calls: AtomicUsize,
        result: Result<Option<DataLoaderComponentName>, String>,
    }

    impl DataLoaderPackageResolver for RevalidationResolver {
        fn resolve_data_loader_service(
            &self,
            _requested: &DataLoaderComponentName,
            _caller: DataLoaderPackageCaller,
        ) -> Result<Option<DataLoaderComponentName>, String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.result.clone()
        }
    }

    fn component(class_name: &str) -> DataLoaderComponentName {
        DataLoaderComponentName {
            package_name: "loader.package".to_owned(),
            class_name: class_name.to_owned(),
        }
    }

    fn caller() -> DataLoaderPackageCaller {
        DataLoaderPackageCaller {
            uid: 1_010_042,
            pid: 42,
            user_id: 10,
        }
    }

    #[test]
    fn bind_time_revalidation_reads_live_package_resolver() {
        let expected = component("LoaderService");
        let resolver = RevalidationResolver {
            calls: AtomicUsize::new(0),
            result: Ok(Some(expected.clone())),
        };

        revalidate_component(&resolver, &expected, &expected, caller()).unwrap();
        revalidate_component(&resolver, &expected, &expected, caller()).unwrap();

        assert_eq!(resolver.calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn bind_time_revalidation_fails_closed_for_disappearance_or_retarget() {
        let requested = component("LoaderService");
        let missing = RevalidationResolver {
            calls: AtomicUsize::new(0),
            result: Ok(None),
        };
        assert!(revalidate_component(&missing, &requested, &requested, caller()).is_err());

        let changed = RevalidationResolver {
            calls: AtomicUsize::new(0),
            result: Ok(Some(component("ReplacementService"))),
        };
        assert!(revalidate_component(&changed, &requested, &requested, caller()).is_err());

        let failed = RevalidationResolver {
            calls: AtomicUsize::new(0),
            result: Err("Package owner unavailable".to_owned()),
        };
        assert!(revalidate_component(&failed, &requested, &requested, caller()).is_err());
    }
}
