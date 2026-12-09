// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 ContentProvider/ContentResolver shared runtime.
//!
//! AMS remains authoritative for provider discovery, process start, publication and server-side
//! connection counts. Provider implementations remain authoritative for their data. This crate
//! owns only the API-34 application-process connection/refcount and operation path.

#![allow(missing_docs)]

// Stateless owner-specific API carriers, not another Content runtime/connection owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_content_runtime;
#[cfg(not(native_framework_libcore))]
extern crate native_account_client;
#[cfg(not(native_framework_libcore))]
extern crate native_account_framework_values;
#[cfg(native_framework_libcore)]
use crate::native_attribution_source_client;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_attribution_source_client;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_content_values;
#[cfg(not(native_framework_libcore))]
extern crate native_database_cursor;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_uri;

pub use native_content_types::*;
#[cfg(target_os = "android")]
pub mod sync_types;
#[cfg(target_os = "android")]
pub mod sync_adapter;
#[cfg(target_os = "android")]
pub mod sync_sdk_owner;
pub use native_content_error::ContentError;
pub mod binder_error;
mod resolver_client;
#[cfg(target_os = "android")]
mod cursor_query;
pub use resolver_client::{ContentResolverClient, ProviderLeaseClient,
    export_content_error, import_content_error};

pub use native_memory_int_array_client::MemoryIntArray;

use native_handler_runtime::Executor;
use native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const CONTENT_PROVIDER_READY_TIMEOUT_BASE_MILLIS: u64 = 20_000;
pub const CONTENT_PROVIDER_RETAIN_TIME_MILLIS: u64 = 1_000;

/// Native structured transport implemented by each real ContentProvider Binder.
pub trait ContentProviderEndpoint: Send + Sync + 'static {
    /// Stable Binder-object identity, shared by every authority alias of this endpoint.
    fn endpoint_id(&self) -> u64;
    fn is_alive(&self) -> bool;
    /// Returns this URI's MIME type, or `None` when the provider does not know it.
    ///
    /// The default preserves the API-34 nullable result for existing providers which do not
    /// advertise a type. Providers with a MIME contract override this method; in particular the
    /// framework Icons provider returns `Some("image/png")` for every accepted URI.
    fn get_type(
        &self,
        _attribution: &ContentAttribution,
        _uri: &ContentUri,
    ) -> Result<Option<String>, ContentError> {
        Ok(None)
    }
    /// Exact original getType String for a public SDK reader. Existing native MIME
    /// owners use the same original value projection; image providers override this
    /// method without forcing their UTF-16 result through a Rust UTF-8 String.
    #[cfg(target_os = "android")]
    fn get_type_utf16(&self, _attribution: &ContentAttribution,
        _uri: &native_uri_abi::UriReference)
        -> Result<Option<Vec<u16>>, crate::native_database_cursor::contract::CursorFailure> {
        Err(crate::native_database_cursor::contract::CursorFailure::original(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ContentProvider same-Uri MIME receiver is not paired"))))
    }
    #[cfg(target_os = "android")]
    fn get_type_anonymous(&self, _uri: &native_uri_abi::UriReference)
        -> Result<Option<Vec<u16>>, crate::native_database_cursor::contract::CursorFailure> {
        Ok(None)
    }
    fn query(
        &self,
        attribution: &ContentAttribution,
        query: &ContentQuery,
    ) -> Result<Option<ContentQueryResult>, ContentError>;
    /// The original live Cursor query path. A legacy rows projection cannot supply a Cursor.
    #[cfg(target_os = "android")]
    fn query_cursor(&self, _attribution: &ContentAttribution, _query: &ContentCursorQuery)
        -> Result<Option<Arc<dyn crate::native_database_cursor::contract::CrossProcessCursor>>,
            crate::native_database_cursor::contract::CursorFailure> {
        Err(crate::native_database_cursor::contract::CursorFailure::original(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ContentProvider Cursor query receiver is not paired"))))
    }
    /// ContentProvider.getProviderName, from this same allocated Provider class receipt.
    #[cfg(target_os = "android")]
    fn cursor_provider_name(&self) -> Result<Vec<u16>,
        crate::native_database_cursor::contract::CursorFailure> {
        Err(crate::native_database_cursor::contract::CursorFailure::original(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ContentProvider class receipt is not paired"))))
    }
    /// Actual original ContentProvider.insert(Uri,ContentValues), with extras=null.
    /// A local call supplies the very same ContentValues map; only a remote Parcel
    /// materializes a new object. Legacy generic mutate is not an API-object substitute.
    #[cfg(target_os = "android")]
    fn insert_values(&self, _attribution: &ContentAttribution, _uri: &native_uri_abi::UriReference,
        _values: Option<Arc<crate::native_content_values::ContentValues>>)
        -> Result<Option<native_uri_abi::UriReference>, crate::native_database_cursor::contract::CursorFailure> {
        Err(crate::native_database_cursor::contract::CursorFailure::original(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ContentProvider original insert receiver is not paired"))))
    }
    /// Actual original ContentProvider.delete(Uri,String,String[]) receiving the
    /// SQL bundle projection; nullable values are not collapsed by the adapter.
    #[cfg(target_os = "android")]
    fn delete_selection(&self, _attribution: &ContentAttribution, _uri: &native_uri_abi::UriReference,
        _selection: Option<&[u16]>, _arguments: Option<&[Option<Vec<u16>>]>)
        -> Result<i32, crate::native_database_cursor::contract::CursorFailure> {
        Err(crate::native_database_cursor::contract::CursorFailure::original(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ContentProvider original delete receiver is not paired"))))
    }
    fn call(
        &self,
        attribution: &ContentAttribution,
        call: &ContentCall,
    ) -> Result<Option<ContentCallResult>, ContentError>;
    fn mutate(
        &self,
        attribution: &ContentAttribution,
        mutation: &ContentMutation,
    ) -> Result<ContentMutationResult, ContentError>;
    /// Returns an owned descriptor, or `None` when the provider completed successfully without
    /// opening one. A non-null descriptor's lease is retained separately by `ContentFile`.
    fn open_file(
        &self,
        attribution: &ContentAttribution,
        uri: &ContentUri,
        mode: &str,
    ) -> Result<Option<Box<dyn ContentFileDescriptor>>, ContentError>;
}

pub trait ProviderDeathRegistration: Send + 'static {}

/// Binder adapter for endpoint death. Local providers return `Ok(None)`.
pub trait ProviderDeathAuthority: Send + Sync + 'static {
    fn link_endpoint_death(
        &self,
        endpoint: Arc<dyn ContentProviderEndpoint>,
        callback: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn ProviderDeathRegistration>>, ContentError>;
}

/// Strong wrapper around AMS's real `ContentProviderConnection` Binder token.
pub trait ContentProviderConnection: Send + Sync + 'static {
    fn binder_identity(&self) -> u64;
}

/// Caller-owned Binder token used only by AMS external-provider handles. AMS links this Binder's
/// death and captures the transaction PID/UID; it never accepts these facts from parcel fields.
pub trait ExternalProviderToken: Send + Sync + 'static {
    fn binder_identity(&self) -> u64;
    fn is_alive(&self) -> bool;
}

#[derive(Clone)]
pub struct AcquiredProvider {
    pub endpoint: Arc<dyn ContentProviderEndpoint>,
    /// Exact semicolon-separated aliases resolved by Package/AMS, already split.
    pub authorities: Vec<String>,
    /// AMS's real `ContentProviderConnection`; absent only for no-release providers.
    pub connection: Option<Arc<dyn ContentProviderConnection>>,
    pub no_release_needed: bool,
}

#[derive(Clone)]
pub struct AcquiredExternalProvider {
    pub endpoint: Arc<dyn ContentProviderEndpoint>,
    pub authorities: Vec<String>,
    pub token: Arc<dyn ExternalProviderToken>,
    pub requested_authority: String,
    pub user_id: i32,
    pub calling_tag: String,
    /// Binder transaction identity captured by AMS, returned for fail-closed client validation.
    pub owner_pid: i32,
    pub owner_uid: u32,
    /// Monotonic per-token acquisition generation. Remove must match it to prevent token ABA.
    pub generation: u64,
}

/// Missing D03 integration surface. Implementations delegate to AMS ContentProviderHelper and
/// retain no second ProcessRecord, ProviderRecord, permission or package state.
pub trait ContentProviderLifecycleAuthority: Send + Sync + 'static {
    /// AMS's asynchronous fallback when a resolver could not acquire a stable provider.
    #[cfg(target_os = "android")]
    fn get_mime_type_filter(&self, _uri: &Arc<crate::native_uri::Uri>, _user_id: i32,
        _timeout: std::time::Duration) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ContentProviderHelper MIME callback is not paired")))
    }

    fn acquire(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredProvider>, ContentError>;
    fn adjust_refs(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> Result<bool, ContentError>;
    fn remove(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable: bool,
    ) -> Result<(), ContentError>;
    fn unstable_provider_died(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError>;
    fn acquire_external(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Arc<dyn ExternalProviderToken>,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredExternalProvider>, ContentError>;
    /// Returns false for a dead, already removed, or generation-mismatched handle without
    /// decrementing any newer acquisition.
    fn remove_external(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
    ) -> Result<bool, ContentError>;
    fn app_not_responding_via_provider(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderLaunchSpec {
    pub component_package: String,
    pub component_class: String,
    pub authorities: Vec<String>,
    pub user_id: i32,
    pub process_name: String,
}

#[derive(Clone)]
pub struct PublishedContentProvider {
    pub spec: ContentProviderLaunchSpec,
    pub endpoint: Arc<dyn ContentProviderEndpoint>,
    /// Original src.info.packageName retained for the post-OOM usage report.
    pub source_usage_package: String,
    /// Original src.info.authority, without splitting or rebuilding its text.
    pub source_usage_authority: String,
}

pub trait ContentProviderProcessToken: Send + Sync + 'static {
    fn binder_identity(&self) -> u64;
}

/// Second narrow D03 edge used during application attach. AMS supplies launch specs from its
/// existing ProviderRecord/Package facts and accepts publication; this runtime never owns those
/// records or starts a process itself.
pub trait ContentProviderPublicationAuthority: Send + Sync + 'static {
    fn providers_for_process_attach(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<Vec<ContentProviderLaunchSpec>, ContentError>;
    fn publish_from_process(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
        providers: Vec<PublishedContentProvider>,
    ) -> Result<(), ContentError>;
    fn publication_timed_out(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<(), ContentError>;
}

pub trait ScheduledRemoval: Send + 'static {
    fn cancel(&mut self);
}

/// Existing application main Handler supplies the delayed remove turn; no Content thread exists.
pub trait ContentResolverScheduler: Send + Sync + 'static {
    fn schedule(
        &self,
        delay_millis: u64,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
    ) -> Result<Box<dyn ScheduledRemoval>, ContentError>;
}

pub trait ContentRuntimeDiagnostics: Send + Sync + 'static {
    fn record(&self, detail: &str);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentObserverChange {
    pub self_change: bool,
    pub uris: Vec<ContentUri>,
    pub flags: u32,
    pub user_id: i32,
}

/// Client-side native observer Binder transport. A generated AIDL adapter delegates here.
pub trait ContentObserverTransport: Send + Sync + 'static {
    fn observer_id(&self) -> u64;
    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError>;
    fn get_content_observer(&self,
        create: &dyn Fn(Arc<ContentObserverDispatchFactory>) -> Arc<dyn ContentObserverBinder>)
        -> Result<Arc<dyn ContentObserverBinder>, ContentError>;
    /// Original releaseContentObserver: detach and return the same nullable IContentObserver.
    fn release(&self) -> Option<Arc<dyn ContentObserverBinder>>;
}

/// The original IContentObserver object retained by ContentObserver.mTransport.
pub trait ContentObserverBinder: Send + Sync + 'static {
    fn observer_id(&self) -> u64;
    fn as_binder(&self) -> Result<binder::SpIBinder, ContentError>;
}

/// Callback state held strongly by the original Transport, independently of mTransport's lease.
pub trait ContentObserverDispatch: Send + Sync + 'static {
    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError>;
}

/// Inward logical Transport factory. Only the escaping native Binder may retain
/// its returned whole-owner dispatch, like JavaBBinder's GlobalRef. The cached
/// JavaBBinderHolder equivalent must never retain that returned dispatch strongly.
pub type ContentObserverDispatchFactory = dyn Fn()
    -> Result<Arc<dyn ContentObserverDispatch>, ContentError> + Send + Sync + 'static;

/// Original per-ContentObserver mLock/mTransport, shared by all service endpoint wrappers.
#[derive(Default)]
pub struct ContentObserverBinderState {
    transport: Mutex<Option<(Arc<dyn ContentObserverBinder>, Arc<ObserverDispatchGeneration>)>>,
}

impl ContentObserverBinderState {
    pub fn get_or_create(&self, observer: Arc<dyn ContentObserverDispatch>,
        create: &dyn Fn(Arc<ContentObserverDispatchFactory>) -> Arc<dyn ContentObserverBinder>)
        -> Arc<dyn ContentObserverBinder> {
        self.get_or_create_classified(Arc::new(move || Ok(observer.clone())), create)
            .expect("unclassified observer generation has no promotion failure")
    }

    /// Original logical mTransport is built once per generation, but its native
    /// Binder holder is weak. Whole-owner retention belongs only to a real
    /// native Binder/accepted callback, not this cached inward generation.
    pub fn get_or_create_classified(&self,
        observer: Arc<ContentObserverDispatchFactory>,
        create: &dyn Fn(Arc<ContentObserverDispatchFactory>) -> Arc<dyn ContentObserverBinder>)
        -> Result<Arc<dyn ContentObserverBinder>, ContentError> {
        let mut transport = lock_unpoisoned(&self.transport);
        if let Some((binder, _)) = transport.as_ref() { return Ok(binder.clone()); }
        let generation = Arc::new(ObserverDispatchGeneration {
            state: Mutex::new(ObserverGenerationState {
                factory: Some(observer), published: Weak::new(),
            }),
        });
        let inward = generation.clone();
        let binder = create(Arc::new(move || inward.acquire()));
        *transport = Some((binder.clone(), generation));
        Ok(binder)
    }

    pub fn release(&self) -> Option<Arc<dyn ContentObserverBinder>> {
        let mut transport = lock_unpoisoned(&self.transport);
        let retired = if let Some((_, generation)) = transport.as_ref() {
            // Transport.releaseContentObserver clears only this generation's owner reference.
            // In-flight dispatch and queued Handler work retain their already-read strong owner.
            generation.detach()
        } else { (None, None) };
        let binder = transport.take().map(|(binder, _)| binder);
        drop(transport);
        // Native field/code destructors must not run under a non-reentrant Rust
        // storage guard. Android's clear-before-return order remains unchanged.
        drop(retired);
        binder
    }
}

struct ObserverGenerationState {
    factory: Option<Arc<ContentObserverDispatchFactory>>,
    published: Weak<ObserverDispatchTransport>,
}
struct ObserverDispatchGeneration {
    state: Mutex<ObserverGenerationState>,
}
impl ObserverDispatchGeneration {
    fn acquire(&self) -> Result<Arc<dyn ContentObserverDispatch>, ContentError> {
        let mut state = lock_unpoisoned(&self.state);
        if let Some(dispatch) = state.published.upgrade() { return Ok(dispatch); }
        let observer = match state.factory.as_ref() {
            Some(factory) => Some(factory()?),
            // releaseContentObserver left this old Transport detached, so a
            // later bridge acquisition must not republish an original owner.
            None => None,
        };
        let dispatch = Arc::new(ObserverDispatchTransport { observer: Mutex::new(observer) });
        state.published = Arc::downgrade(&dispatch);
        Ok(dispatch)
    }
    fn detach(&self) -> (Option<Arc<ContentObserverDispatchFactory>>,
        Option<Arc<dyn ContentObserverDispatch>>) {
        let (factory, published) = {
            let mut state = lock_unpoisoned(&self.state);
            (state.factory.take(), state.published.upgrade())
        };
        let observer = published.and_then(|dispatch|
            lock_unpoisoned(&dispatch.observer).take());
        // The caller releases both APP factory/code and callback only after
        // dropping mLock's additional non-reentrant storage guard.
        (factory, observer)
    }
}

struct ObserverDispatchTransport {
    observer: Mutex<Option<Arc<dyn ContentObserverDispatch>>>,
}

impl ContentObserverDispatch for ObserverDispatchTransport {
    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError> {
        let observer = lock_unpoisoned(&self.observer).clone();
        match observer {
            Some(observer) => observer.dispatch(change),
            None => Ok(()),
        }
    }
}

/// Complete notification request issued by a resolver before its URIs are split per user.
pub struct ContentObserverNotifyRequest<'a> {
    pub uris: &'a [ContentUri],
    /// `None` is the API-34 no-originating-observer case.
    pub source_observer_id: Option<u64>,
    pub source_wants_self: bool,
    pub flags: u32,
    pub default_user_id: i32,
    pub target_sdk: i32,
}

/// Complete per-user notification request delivered to the ContentService endpoint.
pub struct ContentObserverServiceNotifyRequest<'a> {
    pub uris: &'a [ContentUri],
    /// `None` is marshalled as the absent originating observer Binder.
    pub source_observer_id: Option<u64>,
    pub source_wants_self: bool,
    pub flags: u32,
    pub user_id: i32,
    pub target_sdk: i32,
    pub calling_package: &'a str,
}

pub trait ContentObserverCallback: Send + Sync + 'static {
    fn on_change(&self, change: ContentObserverChange);
}

static NEXT_CONTENT_OBSERVER_ID: AtomicU64 = AtomicU64::new(1);

/// Allocates one process-unique stable identity for a Native ContentObserver transport. Binder
/// object identity remains in the observer's mTransport lease; this token only distinguishes
/// local observer owners when a source is passed through an existing notify-by-id projection.
pub fn allocate_content_observer_id() -> u64 {
    NEXT_CONTENT_OBSERVER_ID.fetch_add(1, Ordering::Relaxed).max(1)
}

impl<F> ContentObserverCallback for F
where
    F: Fn(ContentObserverChange) + Send + Sync + 'static,
{
    fn on_change(&self, change: ContentObserverChange) {
        self(change)
    }
}

/// Native `ContentObserver.Transport`. The Binder adapter supplies its stable object identity.
/// A missing executor means direct Binder-thread dispatch; otherwise callbacks are posted to the
/// supplied existing Handler executor, which owns API-34 FIFO ordering.
pub struct NativeContentObserverTransport {
    id: u64,
    binder: ContentObserverBinderState,
    dispatcher: Option<Arc<NativeContentObserverDispatch>>,
    generation_factory: Option<(Option<HandlerExecutor>, Arc<ContentObserverCallbackFactory>)>,
}

struct NativeContentObserverDispatch {
    executor: Option<Arc<dyn Executor>>,
    callback: Mutex<Option<Arc<dyn ContentObserverCallback>>>,
    fallible_handler: Mutex<Option<(HandlerExecutor, Arc<FallibleContentObserverCallback>)>>,
    fallible_direct: Mutex<Option<Arc<FallibleDirectContentObserverCallback>>>,
}

/// Actual unchecked ContentObserver.onChange callback, retaining its Throwable.
pub type FallibleContentObserverCallback =
    dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync + 'static;
/// Original owner's outward callback construction. The resident factory holds
/// only inward edges; each returned callback roots its complete original owner.
pub type ContentObserverCallbackFactory = dyn Fn()
    -> Result<Arc<FallibleContentObserverCallback>, CallbackFailure> + Send + Sync + 'static;
type FallibleDirectContentObserverCallback =
    dyn Fn(ContentObserverChange) -> Result<(), ContentError> + Send + Sync + 'static;

impl NativeContentObserverTransport {
    pub fn new(
        id: u64,
        executor: Option<Arc<dyn Executor>>,
        callback: Arc<dyn ContentObserverCallback>,
    ) -> Result<Arc<Self>, ContentError> {
        if id == 0 {
            return Err(ContentError::Operation(
                "ContentObserver Binder identity must be nonzero".to_owned(),
            ));
        }
        Ok(Arc::new(Self {
            id,
            binder: ContentObserverBinderState::default(),
            dispatcher: Some(Arc::new(NativeContentObserverDispatch {
                executor,
                callback: Mutex::new(Some(callback)),
                fallible_handler: Mutex::new(None),
                fallible_direct: Mutex::new(None),
            })), generation_factory: None,
        }))
    }

    /// ContentObserver(Handler) with an unchecked owner callback. The Binder entry only posts
    /// to that existing Handler; the original callback failure escapes on its Looper thread.
    pub fn new_fallible_handler(
        id: u64,
        handler: HandlerExecutor,
        callback: Arc<FallibleContentObserverCallback>,
    ) -> Result<Arc<Self>, ContentError> {
        if id == 0 {
            return Err(ContentError::Operation(
                "ContentObserver Binder identity must be nonzero".to_owned(),
            ));
        }
        Ok(Arc::new(Self {
            id,
            binder: ContentObserverBinderState::default(),
            dispatcher: Some(Arc::new(NativeContentObserverDispatch {
                executor: None,
                callback: Mutex::new(None),
                fallible_handler: Mutex::new(Some((handler, callback))),
                fallible_direct: Mutex::new(None),
            })), generation_factory: None,
        }))
    }

    /// `ContentObserver(null)` dispatches directly on the incoming Binder thread. Unlike
    /// Handler-backed observers, an owner failure returns through this same dispatch call;
    /// no callback is silently treated as success or moved to another Looper.
    pub fn new_fallible_direct(id: u64,
        callback: Arc<FallibleDirectContentObserverCallback>) -> Result<Arc<Self>, ContentError> {
        if id == 0 {
            return Err(ContentError::Operation(
                "ContentObserver Binder identity must be nonzero".to_owned()));
        }
        Ok(Arc::new(Self {
            id,
            binder: ContentObserverBinderState::default(),
            dispatcher: Some(Arc::new(NativeContentObserverDispatch {
                executor: None,
                callback: Mutex::new(None),
                fallible_handler: Mutex::new(None),
                fallible_direct: Mutex::new(Some(callback)),
            })), generation_factory: None,
        }))
    }

    /// Direct observer delivery retaining the original unchecked callback failure. No Handler
    /// or executor is introduced for ContentObserver(null).
    pub fn new_fallible_direct_original(id: u64,
        callback: Arc<FallibleContentObserverCallback>) -> Result<Arc<Self>, ContentError> {
        Self::new_fallible_direct(id, Arc::new(move |change| {
            callback(change).map_err(ContentError::Original)
        }))
    }

    /// ContentObserver(Handler) of the same APP Service. Unlike the ordinary
    /// resident callback, this callback's complete Service/code root lives in
    /// the external native Binder and accepted Handler work, not in a permanent
    /// Service -> observer -> resident callback -> Service strong cycle.
    pub fn new_fallible_handler_rooted(id: u64, handler: HandlerExecutor,
        factory: Arc<ContentObserverCallbackFactory>) -> Result<Arc<Self>, ContentError> {
        if id == 0 { return Err(ContentError::Operation(
            "ContentObserver Binder identity must be nonzero".to_owned())); }
        Ok(Arc::new(Self { id, binder: ContentObserverBinderState::default(),
            dispatcher: None, generation_factory: Some((Some(handler), factory)) }))
    }

    /// ContentObserver(null) with the same Transport generation lifetime as a
    /// Handler observer. The resident factory holds only inward edges; publishing
    /// an external native Binder roots the complete callback owner, and each
    /// accepted synchronous Binder call retains that generation through return.
    /// No Handler, executor or deferred work is introduced for this constructor.
    pub fn new_fallible_direct_rooted(id: u64,
        factory: Arc<ContentObserverCallbackFactory>) -> Result<Arc<Self>, ContentError> {
        if id == 0 { return Err(ContentError::Operation(
            "ContentObserver Binder identity must be nonzero".to_owned())); }
        Ok(Arc::new(Self { id, binder: ContentObserverBinderState::default(),
            dispatcher: None, generation_factory: Some((None, factory)) }))
    }
    fn dispatcher_for_generation(&self) -> Result<Arc<dyn ContentObserverDispatch>, ContentError> {
        if let Some(dispatcher) = self.dispatcher.as_ref() { return Ok(dispatcher.clone()); }
        let (handler, factory) = self.generation_factory.as_ref()
            .expect("one original observer dispatch construction mode");
        Self::dispatcher_from_factory(handler.as_ref(), factory.as_ref())
    }
    fn dispatcher_from_factory(handler: Option<&HandlerExecutor>,
        factory: &ContentObserverCallbackFactory)
        -> Result<Arc<dyn ContentObserverDispatch>, ContentError> {
        let callback = factory().map_err(ContentError::Original)?;
        let (fallible_handler, fallible_direct) = match handler {
            Some(handler) => (Some((handler.clone(), callback)), None),
            None => {
                let direct: Arc<FallibleDirectContentObserverCallback> = Arc::new(move |change| {
                    callback(change).map_err(ContentError::Original)
                });
                (None, Some(direct))
            }
        };
        Ok(Arc::new(NativeContentObserverDispatch { executor: None,
            callback: Mutex::new(None), fallible_handler: Mutex::new(fallible_handler),
            fallible_direct: Mutex::new(fallible_direct) }))
    }
}

impl ContentObserverTransport for NativeContentObserverTransport {
    fn observer_id(&self) -> u64 {
        self.id
    }

    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError> {
        self.dispatcher_for_generation()?.dispatch(change)
    }

    fn get_content_observer(&self,
        create: &dyn Fn(Arc<ContentObserverDispatchFactory>) -> Arc<dyn ContentObserverBinder>)
        -> Result<Arc<dyn ContentObserverBinder>, ContentError> {
        let factory: Arc<ContentObserverDispatchFactory> = match self.dispatcher.as_ref() {
            Some(dispatcher) => {
                let dispatcher = dispatcher.clone();
                Arc::new(move || Ok(dispatcher.clone()))
            },
            None => {
                let (handler, factory) = self.generation_factory.as_ref()
                    .expect("one original observer dispatch construction mode").clone();
                Arc::new(move || Self::dispatcher_from_factory(handler.as_ref(), factory.as_ref()))
            },
        };
        self.binder.get_or_create_classified(factory, create)
    }

    fn release(&self) -> Option<Arc<dyn ContentObserverBinder>> {
        self.binder.release()
    }
}

impl ContentObserverDispatch for NativeContentObserverDispatch {
    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError> {
        if let Some(callback) = lock_unpoisoned(&self.fallible_direct).clone() {
            return callback(change);
        }
        if let Some((handler, callback)) = lock_unpoisoned(&self.fallible_handler).clone() {
            return match handler.execute_fallible(move || callback(change)) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(failure)) => Err(ContentError::Original(failure)),
                Err(error) => Err(ContentError::Original(CallbackFailure::new(error))),
            };
        }
        let callback = lock_unpoisoned(&self.callback).clone();
        let Some(callback) = callback else {
            return Ok(());
        };
        if let Some(executor) = &self.executor {
            // Already-posted Handler turns retain Java ContentObserver semantics and are allowed
            // to finish after a later release; only future Binder entries see the empty slot.
            executor
                .execute(Box::new(move || callback.on_change(change)))
                .map_err(|error| {
                    ContentError::Operation(format!("ContentObserver Handler rejected: {error}"))
                })
        } else {
            callback.on_change(change);
            Ok(())
        }
    }

}

/// Client for the observer subset of Android's existing `content` service.
pub trait ContentObserverServiceEndpoint: Send + Sync + 'static {
    fn register(
        &self,
        uri: &ContentUri,
        notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<bool, ContentError>;
    /// ContentObserver.getContentObserver has already created the Binder. An owner-retained
    /// observer keeps that same identity even when registration returns false or throws, until
    /// releaseContentObserver on unregister; failure does not revoke the owner-held transport.
    fn register_retained(
        &self,
        uri: &ContentUri,
        notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<bool, ContentError> {
        self.register(uri, notify_for_descendants, observer, user_id, target_sdk)
    }
    fn unregister(&self, observer: Arc<dyn ContentObserverBinder>) -> Result<(), ContentError>;
    /// ContentResolver's retained transport is released before IPC. Its checked
    /// RemoteException catch/rethrow applies only to this original owner path.
    fn unregister_retained(&self, observer: Arc<dyn ContentObserverBinder>) -> Result<(), ContentError> {
        self.unregister(observer)
    }
    fn notify_change(
        &self,
        request: ContentObserverServiceNotifyRequest<'_>,
    ) -> Result<(), ContentError>;
}

/// Endpoint-scoped `ContentResolver.notifyChange(uri, null, true, user)` effect.
///
/// The resolver, attribution and ContentService Binder endpoint are the process's existing
/// instances. This projection owns no observer registry, policy, cache, executor or thread.
#[derive(Clone)]
pub struct ContentResolverNotifyChangeEffect {
    resolver: NativeContentResolver,
    service: Arc<dyn ContentObserverServiceEndpoint>,
    target_sdk: i32,
}

impl ContentResolverNotifyChangeEffect {
    pub fn new(
        resolver: NativeContentResolver,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        target_sdk: i32,
    ) -> Result<Self, ContentError> {
        if target_sdk < 0 {
            return Err(ContentError::Operation(format!(
                "negative ContentResolver target SDK {target_sdk}"
            )));
        }
        Ok(Self {
            resolver,
            service,
            target_sdk,
        })
    }

    /// Performs one API-34 designated-user notify call synchronously on the caller's thread.
    pub fn notify_change(&self, uri: &str, user_id: i32) -> Result<(), ContentError> {
        let uri = ContentUri::parse(uri)?;
        self.resolver.notify_change_for_user(
            &*self.service,
            &[uri],
            None,
            false,
            NOTIFY_SYNC_TO_NETWORK,
            user_id,
            self.target_sdk,
        )
    }
}

struct ObserverRegistrationInner {
    service: Arc<dyn ContentObserverServiceEndpoint>,
    observer: Arc<dyn ContentObserverTransport>,
    active: AtomicBool,
}

/// Exact registration lifetime: detach the client transport before the server unregister call,
/// matching `ContentObserver.releaseContentObserver()` ordering.
pub struct ContentObserverRegistration {
    inner: Option<Vec<ObserverRegistrationInner>>,
}

pub struct ContentQueryObservation {
    pub initial: Option<ContentQueryResult>,
    pub observer: ContentObserverRegistration,
    pub connection: ProviderConnectionRegistration,
}

/// Mandatory resolver inputs for the API-34 register-before-read observer cut.
pub struct ContentQueryObservationRequest<'a> {
    pub service: Arc<dyn ContentObserverServiceEndpoint>,
    pub query: &'a ContentQuery,
    pub observer: Arc<dyn ContentObserverTransport>,
    pub connection_listener: Arc<dyn ProviderConnectionListener>,
    pub notify_for_descendants: bool,
    pub default_user_id: i32,
    pub target_sdk: i32,
}

impl ContentObserverRegistration {
    /// Combines registrations made by one original ContentObserver Binder object.  Android's
    /// resolver registers the same observer for multiple URIs and unregisters by that Binder
    /// identity; dropping either individual registration must not release that shared transport
    /// early. The combined owner releases the transport and unregisters that server identity
    /// once, since one unregister removes all URIs registered with the same observer Binder.
    pub fn merge(mut first: Self, mut second: Self) -> Self {
        let mut entries = first.inner.take().unwrap_or_default();
        entries.extend(second.inner.take().unwrap_or_default());
        Self { inner: Some(entries) }
    }

    pub fn unregister(mut self) -> Result<(), ContentError> {
        self.unregister_inner()
    }

    fn unregister_inner(&mut self) -> Result<(), ContentError> {
        let Some(entries) = self.inner.take() else {
            return Ok(());
        };
        let mut result = Ok(());
        let mut released = Vec::<(Arc<dyn ContentObserverTransport>,
            Option<Arc<dyn ContentObserverBinder>>)>::new();
        let mut unregistered = Vec::<(Arc<dyn ContentObserverServiceEndpoint>, u64)>::new();
        for inner in entries {
            if !inner.active.swap(false, Ordering::AcqRel) { continue; }
            let observer_id = inner.observer.observer_id();
            let released_index = released.iter().position(|(observer, _)| std::ptr::eq(
                Arc::as_ptr(observer).cast::<()>(),
                Arc::as_ptr(&inner.observer).cast::<()>(),
            ));
            let binder = match released_index {
                Some(index) => released[index].1.clone(),
                None => {
                    let binder = inner.observer.release();
                    released.push((inner.observer.clone(), binder.clone()));
                    binder
                }
            };
            // A repeated releaseContentObserver returns null: no service call in that case.
            let Some(binder) = binder else { continue; };
            if !unregistered.iter().any(|(service, id)| {
                *id == observer_id && std::ptr::eq(
                    Arc::as_ptr(service).cast::<()>(),
                    Arc::as_ptr(&inner.service).cast::<()>(),
                )
            }) {
                if let Err(error) = inner.service.unregister(binder) {
                    if result.is_ok() { result = Err(error); }
                }
                unregistered.push((inner.service, observer_id));
            }
        }
        result
    }
}

impl Drop for ContentObserverRegistration {
    fn drop(&mut self) {
        let _ = self.unregister_inner();
    }
}

struct ProviderRecord {
    acquired: AcquiredProvider,
    stable_count: u32,
    unstable_count: u32,
    remove_pending: bool,
    removal_generation: u64,
    removal: Option<Box<dyn ScheduledRemoval>>,
    _death: Option<Box<dyn ProviderDeathRegistration>>,
    connection_generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderConnectionEvent {
    Published { connection_generation: u64 },
    Died { connection_generation: u64 },
}

pub trait ProviderConnectionListener: Send + Sync + 'static {
    fn on_connection_event(&self, event: ProviderConnectionEvent);
}

struct ConnectionListenerEntry {
    id: u64,
    listener: Arc<dyn ProviderConnectionListener>,
}

#[derive(Default)]
struct ResolverState {
    by_key: BTreeMap<ProviderKey, u64>,
    by_endpoint: BTreeMap<u64, ProviderRecord>,
    listeners: BTreeMap<ProviderKey, Vec<ConnectionListenerEntry>>,
    next_listener_id: u64,
    next_connection_generation: u64,
}

// Keep this existing owner's complete automatic destructor in one place,
// instead of instantiating its fields in every Arc<ResolverInner> consumer.
// Inline ManuallyDrop storage adds no allocation or independent lifetime.
#[repr(transparent)]
struct ResolverInner {
    storage: std::mem::ManuallyDrop<ResolverData>,
}
impl std::ops::Deref for ResolverInner {
    type Target = ResolverData;
    fn deref(&self) -> &ResolverData { &self.storage }
}
impl Drop for ResolverInner {
    #[inline(never)]
    fn drop(&mut self) {
        // Both constructors initialize this private slot; it is never taken.
        // ResolverData's original Drop and then its automatic field cleanup run
        // once, with the same order, authority and caller as before.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage); }
    }
}
struct ResolverData {
    attribution: ContentAttribution,
    // ContentResolver.mContext.getUserId reads ContextImpl's immutable final mUser.
    // This projection is captured by that Context's actual constructor, never from uid.
    context_user_id: i32,
    // ContentResolver's original ctor captures mContext.getApplicationInfo().targetSdkVersion.
    // It is a field of this same resolver, not queried again at observer registration.
    context_target_sdk: i32,
    // Original mContext.getPackageName, not mOpPackageName from attribution.
    // The issuer retains the same Context fields; this is a live reader, no cache.
    context_package_name: Arc<dyn Fn() -> String + Send + Sync>,
    lifecycle: Arc<dyn ContentProviderLifecycleAuthority>,
    death: Arc<dyn ProviderDeathAuthority>,
    scheduler: Arc<dyn ContentResolverScheduler>,
    diagnostics: Arc<dyn ContentRuntimeDiagnostics>,
    ready_timeout_millis: u64,
    #[cfg(target_os = "android")]
    remote_type_timeout_millis: u64,
    state: Mutex<ResolverState>,
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn connection(acquired: &AcquiredProvider) -> &Arc<dyn ContentProviderConnection> {
    acquired
        .connection
        .as_ref()
        .expect("reference-counted provider connection was validated before publication")
}

fn balance_returned_acquire(
    inner: &Arc<ResolverInner>,
    acquired: &AcquiredProvider,
    reference: ProviderReference,
) -> Result<(), ContentError> {
    if acquired.no_release_needed {
        return Ok(());
    }
    if let Some(connection) = &acquired.connection {
        if let Err(error) = inner.lifecycle.remove(connection,
            reference == ProviderReference::Stable) {
            if !matches!(error, ContentError::RemoteProvider(_)) { return Err(error); }
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct NativeContentResolver {
    inner: Arc<ResolverInner>,
}

pub struct ProviderConnectionRegistration {
    inner: Weak<ResolverInner>,
    key: ProviderKey,
    id: u64,
}

impl Drop for ProviderConnectionRegistration {
    fn drop(&mut self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let mut state = lock_unpoisoned(&inner.state);
        let remove_key = if let Some(listeners) = state.listeners.get_mut(&self.key) {
            listeners.retain(|entry| entry.id != self.id);
            listeners.is_empty()
        } else {
            false
        };
        if remove_key {
            state.listeners.remove(&self.key);
        }
    }
}

impl NativeContentResolver {
    // Keep the existing same-owner authorities and immutable Context inputs explicit.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        attribution: ContentAttribution,
        lifecycle: Arc<dyn ContentProviderLifecycleAuthority>,
        death: Arc<dyn ProviderDeathAuthority>,
        scheduler: Arc<dyn ContentResolverScheduler>,
        diagnostics: Arc<dyn ContentRuntimeDiagnostics>,
        hardware_timeout_multiplier: u64,
        context_user_id: i32,
        context_target_sdk: i32,
        context_package_name: Arc<dyn Fn() -> String + Send + Sync>,
    ) -> Result<Self, ContentError> {
        attribution.validate()?;
        let ready_timeout_millis = CONTENT_PROVIDER_READY_TIMEOUT_BASE_MILLIS
            .checked_mul(hardware_timeout_multiplier)
            .filter(|timeout| *timeout > 0)
            .ok_or_else(|| {
                ContentError::Operation("invalid hardware timeout multiplier".to_owned())
            })?;
        Ok(Self {
            inner: Arc::new(ResolverInner { storage: std::mem::ManuallyDrop::new(ResolverData {
                attribution,
                context_user_id,
                context_target_sdk,
                context_package_name,
                lifecycle,
                death,
                scheduler,
                diagnostics,
                ready_timeout_millis,
                #[cfg(target_os = "android")]
                remote_type_timeout_millis: ready_timeout_millis
                    .saturating_add(3_000 * hardware_timeout_multiplier),
                state: Mutex::new(ResolverState::default()),
            }) }),
        })
    }

    pub fn attribution(&self) -> &ContentAttribution {
        &self.inner.attribution
    }

    /// Immutable mContext.mUser captured by this same ApplicationContentResolver's ctor.
    pub fn context_user_id(&self) -> i32 { self.inner.context_user_id }
    /// Original constructor-issued mTargetSdkVersion of this same Context resolver.
    pub fn context_target_sdk(&self) -> i32 { self.inner.context_target_sdk }
    /// Reads original mContext.getPackageName at its actual argument evaluation point.
    /// The constructor's original Context fields remain distinct from its op-package.
    pub fn context_package_name(&self) -> String { (self.inner.context_package_name)() }

    /// ContextImpl's new ApplicationContentResolver for a newly constructed Context.
    /// This is a new resolver object with empty connection/listener maps, not a clone of the
    /// old Context's resolver. Its process authorities and already-read timeout are shared.
    /// Capture that new Context's immutable mUser alongside its attribution. The original
    /// constructor does not validate or reject a nullable/NUL-containing tag here.
    pub fn for_attribution(&self, attribution: ContentAttribution, context_user_id: i32,
        context_target_sdk: i32, context_package_name: Arc<dyn Fn() -> String + Send + Sync>) -> Self {
        #[cfg(target_os = "android")]
        let attribution = {
            let mut attribution = attribution;
            if let Some(source) = &attribution.attribution_source {
                // Derived Contexts retain the original token and next/renounced fields.
                // Only their actual op-package/tag constructor inputs differ here.
                attribution.attribution_source = Some(
                    native_attribution_source_client::StateObject::for_context(source,
                        attribution.calling_pid, attribution.calling_uid as i32,
                        Some(attribution.calling_package.clone()), attribution.attribution_tag.clone()));
            }
            attribution
        };
        Self {
            inner: Arc::new(ResolverInner { storage: std::mem::ManuallyDrop::new(ResolverData {
                attribution,
                context_user_id,
                context_target_sdk,
                context_package_name,
                lifecycle: self.inner.lifecycle.clone(),
                death: self.inner.death.clone(),
                scheduler: self.inner.scheduler.clone(),
                diagnostics: self.inner.diagnostics.clone(),
                ready_timeout_millis: self.inner.ready_timeout_millis,
                #[cfg(target_os = "android")]
                remote_type_timeout_millis: self.inner.remote_type_timeout_millis,
                state: Mutex::new(ResolverState::default()),
            }) }),
        }
    }

    /// Whether two Context views retain the same original ContentResolver owner.
    pub fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    pub fn acquire(
        &self,
        uri: &ContentUri,
        default_user_id: i32,
        reference: ProviderReference,
    ) -> Result<ProviderLease, ContentError> {
        self.acquire_optional(uri, default_user_id, reference)?.ok_or_else(|| {
            ContentError::ProviderNotFound {
                authority: uri.authority().to_owned(),
                user_id: uri.user_id_or(default_user_id),
            }
        })
    }

    /// Original acquireUnstableContentProviderClient. A nullable acquisition
    /// stays separate from failures raised by the Package or Activity owner.
    pub fn acquire_unstable_client(&self, uri: &ContentUri, default_user_id: i32)
        -> Result<Option<ProviderLease>, ContentError> {
        self.acquire_optional(uri, default_user_id, ProviderReference::Unstable)
    }

    // Preserve AMS's nullable acquisition separately from failures. In particular, query's
    // original no-provider return must not catch a failure thrown by an existing provider.
    fn acquire_optional(
        &self,
        uri: &ContentUri,
        default_user_id: i32,
        reference: ProviderReference,
    ) -> Result<Option<ProviderLease>, ContentError> {
        let user_id = uri.user_id_or(default_user_id);
        if user_id < 0 {
            return Err(ContentError::InvalidUser(user_id));
        }
        self.acquire_key_optional(
            ProviderKey {
                authority: uri.authority().to_owned(),
                user_id,
            },
            reference,
        )
    }

    pub fn acquire_authority(
        &self,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
    ) -> Result<ProviderLease, ContentError> {
        if authority.is_empty() {
            return Err(ContentError::InvalidUri("empty authority".to_owned()));
        }
        if user_id < 0 {
            return Err(ContentError::InvalidUser(user_id));
        }
        self.acquire_key_optional(
            ProviderKey {
                authority: authority.to_owned(),
                user_id,
            },
            reference,
        )?.ok_or_else(|| ContentError::ProviderNotFound {
            authority: authority.to_owned(), user_id,
        })
    }

    /// AMS external-provider acquisition used by system components which do not have an
    /// ApplicationThread client connection. It deliberately bypasses the resolver provider map:
    /// its lifetime is the external token/generation pair, not stable/unstable reference counts.
    pub fn acquire_external(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: Arc<dyn ExternalProviderToken>,
    ) -> Result<ExternalProviderLease, ContentError> {
        if authority.is_empty()
            || user_id < 0
            || calling_tag.is_empty()
            || calling_tag.as_bytes().contains(&0)
            || token.binder_identity() == 0
        {
            return Err(ContentError::Operation(
                "invalid external content-provider request".to_owned(),
            ));
        }
        if !token.is_alive() {
            return Err(ContentError::ProviderDead);
        }
        let acquired = self
            .inner
            .lifecycle
            .acquire_external(
                authority,
                user_id,
                calling_tag,
                &token,
                self.inner.ready_timeout_millis,
            )?
            .ok_or_else(|| ContentError::ProviderNotFound {
                authority: authority.to_owned(),
                user_id,
            })?;
        let distinct_authorities: BTreeSet<&str> =
            acquired.authorities.iter().map(String::as_str).collect();
        let valid = acquired.endpoint.endpoint_id() != 0
            && acquired.endpoint.is_alive()
            && !acquired.authorities.is_empty()
            && acquired
                .authorities
                .iter()
                .all(|candidate| !candidate.is_empty())
            && distinct_authorities.len() == acquired.authorities.len()
            && acquired.token.binder_identity() == token.binder_identity()
            && acquired.token.is_alive()
            && acquired.requested_authority == authority
            && acquired
                .authorities
                .iter()
                .any(|candidate| candidate == authority)
            && acquired.user_id == user_id
            && acquired.calling_tag == calling_tag
            && acquired.owner_pid == self.inner.attribution.calling_pid
            && acquired.owner_uid == self.inner.attribution.calling_uid
            && acquired.generation != 0;
        if !valid {
            if acquired.generation != 0 {
                let _ = self.inner.lifecycle.remove_external(
                    &token,
                    authority,
                    user_id,
                    acquired.generation,
                );
            }
            return Err(ContentError::Operation(
                "AMS returned an inconsistent external provider handle".to_owned(),
            ));
        }
        Ok(ExternalProviderLease {
            lifecycle: Arc::clone(&self.inner.lifecycle),
            diagnostics: Arc::clone(&self.inner.diagnostics),
            acquired: Some(acquired),
        })
    }

    fn acquire_key_optional(
        &self,
        key: ProviderKey,
        reference: ProviderReference,
    ) -> Result<Option<ProviderLease>, ContentError> {
        loop {
            let mut state = lock_unpoisoned(&self.inner.state);
            if let Some(endpoint_id) = state.by_key.get(&key).copied() {
                let alive = state
                    .by_endpoint
                    .get(&endpoint_id)
                    .map_or(false, |record| record.acquired.endpoint.is_alive());
                if alive {
                    let endpoint =
                        increment_reference(&self.inner, &mut state, endpoint_id, reference)?;
                    return Ok(Some(ProviderLease::new(
                        self.inner.clone(),
                        endpoint_id,
                        endpoint,
                        reference,
                    )));
                }
                let dead = remove_endpoint_locked(&mut state, endpoint_id);
                drop(state);
                if let Some(dead) = dead {
                    report_unstable_death(&self.inner, dead);
                }
                continue;
            }
            // Remote requests serialize on ActivityThread's shared ProviderKey monitor,
            // not on an additional resolver-local acquisition wait.
            drop(state);

            let result = self.inner.lifecycle.acquire(
                &self.inner.attribution.calling_package,
                &key.authority,
                key.user_id,
                reference,
                self.inner.ready_timeout_millis,
            );
            let installed = result.and_then(|acquired| match acquired {
                Some(acquired) => self.install_acquired(key.clone(), reference, acquired).map(Some),
                None => Ok(None),
            });
            let state = lock_unpoisoned(&self.inner.state);
            let publication = installed.as_ref().ok().and_then(Option::as_ref).and_then(|lease| {
                state.by_endpoint.get(&lease.endpoint_id).map(|record| {
                    (
                        record.connection_generation,
                        listeners_for_endpoint(&state, lease.endpoint_id),
                    )
                })
            });
            drop(state);
            if let Some((connection_generation, listeners)) = publication {
                for listener in listeners {
                    listener.on_connection_event(ProviderConnectionEvent::Published {
                        connection_generation,
                    });
                }
            }
            return installed;
        }
    }

    fn install_acquired(
        &self,
        requested_key: ProviderKey,
        reference: ProviderReference,
        acquired: AcquiredProvider,
    ) -> Result<ProviderLease, ContentError> {
        if !acquired.endpoint.is_alive() {
            balance_returned_acquire(&self.inner, &acquired, reference)?;
            return Err(ContentError::ProviderDead);
        }
        let distinct_authorities: BTreeSet<&str> =
            acquired.authorities.iter().map(String::as_str).collect();
        if acquired.authorities.is_empty()
            || acquired.authorities.iter().any(String::is_empty)
            || distinct_authorities.len() != acquired.authorities.len()
            || !acquired
                .authorities
                .iter()
                .any(|authority| authority == &requested_key.authority)
        {
            balance_returned_acquire(&self.inner, &acquired, reference)?;
            return Err(ContentError::Operation(format!(
                "AMS returned inconsistent aliases for requested authority {:?}",
                requested_key.authority
            )));
        }
        if !acquired.no_release_needed
            && acquired
                .connection
                .as_ref()
                .map_or(true, |connection| connection.binder_identity() == 0)
        {
            return Err(ContentError::Operation(
                "reference-counted provider has no AMS connection Binder".to_owned(),
            ));
        }

        let endpoint_id = acquired.endpoint.endpoint_id();
        if endpoint_id == 0 {
            balance_returned_acquire(&self.inner, &acquired, reference)?;
            return Err(ContentError::Operation(
                "AMS returned a provider with zero endpoint identity".to_owned(),
            ));
        }
        // Allocate the publication generation before linking death. A queued callback from an
        // older Binder object must not remove a later publication which happens to reuse the
        // same adapter identity (the Native equivalent of ActivityThread's current-holder
        // check). Consuming a generation for a raced/lost installation is harmless and keeps
        // every published generation unique within this resolver.
        let connection_generation = {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.next_connection_generation =
                state.next_connection_generation.wrapping_add(1).max(1);
            state.next_connection_generation
        };
        let endpoint = acquired.endpoint.clone();
        let weak = Arc::downgrade(&self.inner);
        let death = match self.inner.death.link_endpoint_death(
            acquired.endpoint.clone(),
            Arc::new(move || {
                if let Some(inner) = weak.upgrade() {
                    endpoint_died_if_current(
                        &inner,
                        endpoint_id,
                        Some(connection_generation),
                        true,
                    );
                }
            }),
        ) {
            Ok(death) => death,
            Err(error) => {
                balance_returned_acquire(&self.inner, &acquired, reference)?;
                return Err(error);
            }
        };

        let mut state = lock_unpoisoned(&self.inner.state);
        if let Some(existing_id) = state.by_key.get(&requested_key).copied() {
            drop(death);
            // installProvider does not transfer a returned no-release holder into its
            // existing counts. acquireExistingProvider still increments that same record.
            let endpoint = if acquired.no_release_needed {
                state.by_endpoint.get(&existing_id).ok_or(ContentError::ProviderDead)?
                    .acquired.endpoint.clone()
            } else { increment_reference(&self.inner, &mut state, existing_id, reference)? };
            drop(state);
            balance_returned_acquire(&self.inner, &acquired, reference)?;
            return Ok(ProviderLease::new(
                self.inner.clone(),
                existing_id,
                endpoint,
                reference,
            ));
        }

        if state.by_endpoint.contains_key(&endpoint_id) {
            for authority in &acquired.authorities {
                if !authority.is_empty() {
                    state
                        .by_key
                        .entry(ProviderKey {
                            authority: authority.clone(),
                            user_id: requested_key.user_id,
                        })
                        .or_insert(endpoint_id);
                }
            }
            drop(death);
            let endpoint = if acquired.no_release_needed {
                state.by_endpoint.get(&endpoint_id).ok_or(ContentError::ProviderDead)?
                    .acquired.endpoint.clone()
            } else { increment_reference(&self.inner, &mut state, endpoint_id, reference)? };
            drop(state);
            // AMS already granted a new server reference for this acquire. ActivityThread first
            // transfers that into its existing local count, then balances the returned holder.
            balance_returned_acquire(&self.inner, &acquired, reference)?;
            return Ok(ProviderLease::new(
                self.inner.clone(),
                endpoint_id,
                endpoint,
                reference,
            ));
        }
        if !endpoint.is_alive() {
            drop(state);
            drop(death);
            balance_returned_acquire(&self.inner, &acquired, reference)?;
            return Err(ContentError::ProviderDead);
        }

        for authority in &acquired.authorities {
            if authority.is_empty() {
                continue;
            }
            let key = ProviderKey {
                authority: authority.clone(),
                user_id: requested_key.user_id,
            };
            state.by_key.entry(key).or_insert(endpoint_id);
        }
        let (stable_count, unstable_count) = if acquired.no_release_needed {
            (1000, 1000)
        } else if reference == ProviderReference::Stable {
            (1, 0)
        } else {
            (0, 1)
        };
        state.by_endpoint.insert(
            endpoint_id,
            ProviderRecord {
                acquired,
                stable_count,
                unstable_count,
                remove_pending: false,
                removal_generation: 0,
                removal: None,
                _death: death,
                connection_generation,
            },
        );
        if !state.by_key.contains_key(&requested_key) {
            // Avoid retaining an endpoint which cannot be reached by the requested alias.
            let removed = remove_endpoint_locked(&mut state, endpoint_id);
            drop(state);
            drop(removed);
            return Err(ContentError::Operation(
                "provider installation lost requested authority".to_owned(),
            ));
        }
        Ok(ProviderLease::new(
            self.inner.clone(),
            endpoint_id,
            endpoint,
            reference,
        ))
    }

    pub fn query(
        &self,
        query: &ContentQuery,
        default_user_id: i32,
    ) -> Result<Option<ContentQueryResult>, ContentError> {
        let unstable = match self.acquire_optional(&query.uri, default_user_id, ProviderReference::Unstable)? {
            Some(provider) => provider,
            None => return Ok(None),
        };
        let result = match unstable.endpoint().query(&self.inner.attribution, query) {
            Err(error) if error.is_provider_dead() => {
                // AOSP reports death before reacquisition and releases the unstable lease
                // in finally, including when the replacement provider is absent.
                endpoint_died(&self.inner, unstable.endpoint_id, true);
                match self.acquire_optional(&query.uri, default_user_id, ProviderReference::Stable) {
                    Ok(Some(stable)) => stable.endpoint().query(&self.inner.attribution, query),
                    Ok(None) => Ok(None),
                    Err(error) => Err(error),
                }
            }
            result => result,
        };
        match result {
            Err(error) if error.is_provider_remote_exception() => Ok(None),
            result => result,
        }
    }

    /// API-34 `ContentResolver.getType`: acquire one stable provider reference, invoke its
    /// transport with the user-id-free incoming URI, then release through the ordinary delayed
    /// ActivityThread reference path. `None` is the provider's legitimate unknown-type result;
    /// acquisition and transport failures remain distinguishable to the Native API facade.
    pub fn get_type(
        &self,
        uri: &ContentUri,
        default_user_id: i32,
    ) -> Result<Option<String>, ContentError> {
        let lease = self.acquire(uri, default_user_id, ProviderReference::Stable)?;
        let provider_uri = uri.without_user_id()?;
        lease
            .endpoint()
            .get_type(&self.inner.attribution, &provider_uri)
    }

    pub fn call(
        &self,
        user_id: i32,
        call: &ContentCall,
    ) -> Result<Option<ContentCallResult>, ContentError> {
        let lease = self.acquire_authority(&call.authority, user_id, ProviderReference::Stable)?;
        lease.endpoint().call(&self.inner.attribution, call)
    }

    pub fn mutate(
        &self,
        mutation: &ContentMutation,
        default_user_id: i32,
    ) -> Result<ContentMutationResult, ContentError> {
        let lease = self.acquire(&mutation.uri, default_user_id, ProviderReference::Stable)?;
        lease.endpoint().mutate(&self.inner.attribution, mutation)
    }

    pub fn open_file(
        &self,
        uri: &ContentUri,
        default_user_id: i32,
        mode: &str,
    ) -> Result<Option<ContentFile>, ContentError> {
        if mode.is_empty() {
            return Err(ContentError::Operation(
                "empty content file mode".to_owned(),
            ));
        }
        let mut lease = self.acquire(uri, default_user_id, ProviderReference::Unstable)?;
        let provider_uri = uri.without_user_id()?;
        let descriptor =
            match lease
                .endpoint()
                .open_file(&self.inner.attribution, &provider_uri, mode)
            {
                Ok(descriptor) => descriptor,
                Err(error) if error.is_provider_dead() => {
                    let endpoint_id = lease.endpoint_id;
                    lease.release()?;
                    endpoint_died(&self.inner, endpoint_id, true);
                    lease = self.acquire(uri, default_user_id, ProviderReference::Stable)?;
                    lease
                        .endpoint()
                        .open_file(&self.inner.attribution, &provider_uri, mode)?
                }
                Err(error) => return Err(error),
            };
        match descriptor {
            Some(descriptor) => Ok(Some(ContentFile {
                descriptor,
                _lease: lease,
            })),
            None => {
                // API-34 treats a provider's null as a successful result. Do not retain the
                // provider when there is no descriptor whose lifetime needs the lease.
                lease.release()?;
                Ok(None)
            }
        }
    }

    pub fn connection_generation(&self, authority: &str, user_id: i32) -> Option<u64> {
        let state = lock_unpoisoned(&self.inner.state);
        let endpoint = state.by_key.get(&ProviderKey {
            authority: authority.to_owned(),
            user_id,
        })?;
        state
            .by_endpoint
            .get(endpoint)
            .map(|record| record.connection_generation)
    }

    pub fn provider_died(&self, endpoint_id: u64) {
        endpoint_died(&self.inner, endpoint_id, true);
    }

    /// Client-observed death for one exact resolver publication. A stale operation from an older
    /// Binder generation is ignored instead of evicting a reacquired provider with a reused
    /// endpoint identity.
    pub fn provider_died_if_current(&self, endpoint_id: u64, connection_generation: u64) {
        endpoint_died_if_current(&self.inner, endpoint_id, Some(connection_generation), true);
    }

    /// AMS/ApplicationThread host-side death notification; do not echo it back to AMS.
    pub fn provider_died_from_host(&self, endpoint_id: u64) {
        endpoint_died(&self.inner, endpoint_id, false);
    }

    pub fn register_connection_listener(
        &self,
        authority: &str,
        user_id: i32,
        listener: Arc<dyn ProviderConnectionListener>,
    ) -> Result<ProviderConnectionRegistration, ContentError> {
        if authority.is_empty() || user_id < 0 {
            return Err(ContentError::Operation(
                "connection listener requires a concrete provider key".to_owned(),
            ));
        }
        let key = ProviderKey {
            authority: authority.to_owned(),
            user_id,
        };
        let mut state = lock_unpoisoned(&self.inner.state);
        state.next_listener_id = state.next_listener_id.wrapping_add(1).max(1);
        let id = state.next_listener_id;
        state
            .listeners
            .entry(key.clone())
            .or_default()
            .push(ConnectionListenerEntry { id, listener });
        Ok(ProviderConnectionRegistration {
            inner: Arc::downgrade(&self.inner),
            key,
            id,
        })
    }

    pub fn register_content_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        uri: &ContentUri,
        notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>,
        default_user_id: i32,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, ContentError> {
        let user_id = uri.user_id_or(default_user_id);
        let uri = uri.without_user_id()?;
        if !service.register(
            &uri,
            notify_for_descendants,
            observer.clone(),
            user_id,
            target_sdk,
        )? {
            // A swallowed registration failure does not call
            // ContentObserver.releaseContentObserver(). The same observer may still be used
            // for a later URI in this constructor.
            return Ok(None);
        }
        Ok(Some(ContentObserverRegistration {
            inner: Some(vec![ObserverRegistrationInner {
                service,
                observer,
                active: AtomicBool::new(true),
            }]),
        }))
    }

    /// Original resolver registration for observers whose lifetime is held by their Android
    /// owner. Unlike the scoped registration above, dropping a construction stack frame does
    /// not unregister an observer that the service has already accepted.
    pub fn register_retained_content_observer(
        &self,
        service: &Arc<dyn ContentObserverServiceEndpoint>,
        uri: &ContentUri,
        notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>,
        default_user_id: i32,
        target_sdk: i32,
    ) -> Result<bool, ContentError> {
        let user_id = uri.user_id_or(default_user_id);
        service.register_retained(&uri.without_user_id()?, notify_for_descendants, observer,
            user_id, target_sdk)
    }

    /// ContentResolver.unregisterContentObserver: release the same observer transport before
    /// making the service call. A service exception must not restore the released transport.
    pub fn unregister_retained_content_observer(
        &self,
        service: &Arc<dyn ContentObserverServiceEndpoint>,
        observer: &Arc<dyn ContentObserverTransport>,
    ) -> Result<(), ContentError> {
        self.unregister_retained_content_observer_with_service(observer, || Ok(service.clone()))
    }

    /// ContentResolver's original lazy service lookup occurs only after the observer has
    /// released its transport, and only when that exact nullable transport was non-null.
    pub fn unregister_retained_content_observer_with_service(
        &self,
        observer: &Arc<dyn ContentObserverTransport>,
        service: impl FnOnce() -> Result<Arc<dyn ContentObserverServiceEndpoint>, ContentError>,
    ) -> Result<(), ContentError> {
        let Some(binder) = observer.release() else { return Ok(()); };
        service()?.unregister_retained(binder)
    }

    pub fn notify_change(
        &self,
        service: &dyn ContentObserverServiceEndpoint,
        request: ContentObserverNotifyRequest<'_>,
    ) -> Result<(), ContentError> {
        // ContentResolver clusters by user and removes the encoded user before each Binder call.
        let mut clusters = BTreeMap::<i32, Vec<ContentUri>>::new();
        for uri in request.uris {
            clusters
                .entry(uri.user_id_or(request.default_user_id))
                .or_default()
                .push(uri.without_user_id()?);
        }
        for (user_id, uris) in clusters {
            service.notify_change(ContentObserverServiceNotifyRequest {
                uris: &uris,
                source_observer_id: request.source_observer_id,
                source_wants_self: request.source_wants_self,
                flags: request.flags,
                user_id,
                target_sdk: request.target_sdk,
                calling_package: &self.inner.attribution.calling_package,
            })?;
        }
        Ok(())
    }

    /// Hidden designated-user overload. Unlike the public collection overload above, API-34
    /// forwards the supplied URI array and user directly to ContentService without clustering or
    /// rewriting an encoded URI user.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_change_for_user(
        &self,
        service: &dyn ContentObserverServiceEndpoint,
        uris: &[ContentUri],
        source_observer_id: Option<u64>,
        source_wants_self: bool,
        flags: u32,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<(), ContentError> {
        service.notify_change(ContentObserverServiceNotifyRequest {
            uris,
            source_observer_id,
            source_wants_self,
            flags,
            user_id,
            target_sdk,
            calling_package: &self.inner.attribution.calling_package,
        })
    }

    /// Shared register-before-read cut used by Settings and LocalTransport adapters. The caller's
    /// observer transport and connection listener both dispatch on the consumer's existing
    /// Handler; this method creates no executor or cache.
    pub fn register_then_query(
        &self,
        request: ContentQueryObservationRequest<'_>,
    ) -> Result<ContentQueryObservation, ContentError> {
        let ContentQueryObservationRequest {
            service,
            query,
            observer,
            connection_listener,
            notify_for_descendants,
            default_user_id,
            target_sdk,
        } = request;
        let user_id = query.uri.user_id_or(default_user_id);
        let connection =
            self.register_connection_listener(query.uri.authority(), user_id, connection_listener)?;
        let observer = self
            .register_content_observer(
                service,
                &query.uri,
                notify_for_descendants,
                observer,
                default_user_id,
                target_sdk,
            )?
            .ok_or_else(|| {
                ContentError::PermissionDenied(
                    "ContentService ignored legacy observer registration".to_owned(),
                )
            })?;
        let initial = self.query(query, default_user_id)?;
        Ok(ContentQueryObservation {
            initial,
            observer,
            connection,
        })
    }
}

fn increment_reference(
    inner: &Arc<ResolverInner>,
    state: &mut ResolverState,
    endpoint_id: u64,
    reference: ProviderReference,
) -> Result<Arc<dyn ContentProviderEndpoint>, ContentError> {
    let record = state
        .by_endpoint
        .get_mut(&endpoint_id)
        .ok_or(ContentError::ProviderDead)?;
    match reference {
        ProviderReference::Stable => {
            let was_zero = record.stable_count == 0;
            record.stable_count = record.stable_count.checked_add(1).ok_or_else(|| {
                ContentError::Operation("stable provider ref overflow".to_owned())
            })?;
            if was_zero {
                let unstable_delta = if record.remove_pending { -1 } else { 0 };
                record.remove_pending = false;
                if let Some(mut removal) = record.removal.take() {
                    removal.cancel();
                }
                if let Err(error) =
                    inner
                        .lifecycle
                        .adjust_refs(connection(&record.acquired), 1, unstable_delta)
                {
                    if !matches!(error, ContentError::RemoteProvider(_)) {
                        return Err(error);
                    }
                }
            }
        }
        ProviderReference::Unstable => {
            let was_zero = record.unstable_count == 0;
            record.unstable_count = record.unstable_count.checked_add(1).ok_or_else(|| {
                ContentError::Operation("unstable provider ref overflow".to_owned())
            })?;
            if was_zero {
                if record.remove_pending {
                    record.remove_pending = false;
                    if let Some(mut removal) = record.removal.take() {
                        removal.cancel();
                    }
                } else if let Err(error) =
                    inner
                        .lifecycle
                        .adjust_refs(connection(&record.acquired), 0, 1)
                {
                    if !matches!(error, ContentError::RemoteProvider(_)) {
                        return Err(error);
                    }
                }
            }
        }
    }
    Ok(record.acquired.endpoint.clone())
}

fn release_reference(inner: &Arc<ResolverInner>, endpoint_id: u64, reference: ProviderReference)
    -> Result<bool, ContentError> {
    let mut state = lock_unpoisoned(&inner.state);
    let Some(record) = state.by_endpoint.get_mut(&endpoint_id) else {
        return Ok(false);
    };
    let last = match reference {
        ProviderReference::Stable => {
            if record.stable_count == 0 {
                inner
                    .diagnostics
                    .record("release of zero stable provider ref");
                return Ok(false);
            }
            record.stable_count -= 1;
            if record.stable_count != 0 {
                return Ok(true);
            }
            let last = record.unstable_count == 0;
            if let Err(error) = inner.lifecycle.adjust_refs(
                connection(&record.acquired),
                -1,
                if last { 1 } else { 0 },
            ) {
                if !matches!(error, ContentError::RemoteProvider(_)) {
                    return Err(error);
                }
            }
            last
        }
        ProviderReference::Unstable => {
            if record.unstable_count == 0 {
                inner
                    .diagnostics
                    .record("release of zero unstable provider ref");
                return Ok(false);
            }
            record.unstable_count -= 1;
            if record.unstable_count != 0 {
                return Ok(true);
            }
            let last = record.stable_count == 0;
            if !last {
                if let Err(error) = inner
                    .lifecycle
                    .adjust_refs(connection(&record.acquired), 0, -1)
                {
                    if !matches!(error, ContentError::RemoteProvider(_)) {
                        return Err(error);
                    }
                }
            }
            last
        }
    };
    if !last || record.remove_pending {
        return Ok(true);
    }
    record.remove_pending = true;
    record.removal_generation = record.removal_generation.wrapping_add(1);
    let generation = record.removal_generation;
    let weak = Arc::downgrade(inner);
    match inner.scheduler.schedule(
        CONTENT_PROVIDER_RETAIN_TIME_MILLIS,
        Box::new(move || {
            if let Some(inner) = weak.upgrade() {
                complete_remove(&inner, endpoint_id, generation)
                    .map_err(ContentError::into_callback_failure)
            } else {
                Ok(())
            }
        }),
    ) {
        Ok(removal) => record.removal = Some(removal),
        Err(error) => {
            // The original removePending assignment is not rolled back on send failure.
            return Err(error);
        }
    }
    Ok(true)
}

fn complete_remove(inner: &Arc<ResolverInner>, endpoint_id: u64, generation: u64)
    -> Result<(), ContentError> {
    let removed = {
        let mut state = lock_unpoisoned(&inner.state);
        let Some(record) = state.by_endpoint.get(&endpoint_id) else {
            return Ok(());
        };
        if !record.remove_pending || record.removal_generation != generation {
            return Ok(());
        }
        remove_endpoint_locked(&mut state, endpoint_id)
    };
    if let Some(record) = removed {
        if let Err(error) = inner.lifecycle.remove(connection(&record.acquired), false) {
            if !matches!(error, ContentError::RemoteProvider(_)) { return Err(error); }
        }
    }
    Ok(())
}

fn remove_endpoint_locked(state: &mut ResolverState, endpoint_id: u64) -> Option<ProviderRecord> {
    state.by_key.retain(|_, id| *id != endpoint_id);
    state.by_endpoint.remove(&endpoint_id)
}

fn listeners_for_endpoint(
    state: &ResolverState,
    endpoint_id: u64,
) -> Vec<Arc<dyn ProviderConnectionListener>> {
    let mut listeners = Vec::new();
    for (key, id) in &state.by_key {
        if *id != endpoint_id {
            continue;
        }
        if let Some(entries) = state.listeners.get(key) {
            for entry in entries {
                if !listeners
                    .iter()
                    .any(|existing: &Arc<dyn ProviderConnectionListener>| {
                        same_connection_listener(existing, &entry.listener)
                    })
                {
                    listeners.push(entry.listener.clone());
                }
            }
        }
    }
    listeners
}

/// Listener registration identity is the `Arc` allocation, not trait-object metadata.
fn same_connection_listener(
    left: &Arc<dyn ProviderConnectionListener>,
    right: &Arc<dyn ProviderConnectionListener>,
) -> bool {
    std::ptr::eq(
        Arc::as_ptr(left) as *const (),
        Arc::as_ptr(right) as *const (),
    )
}

fn endpoint_died(inner: &Arc<ResolverInner>, endpoint_id: u64, from_client: bool) {
    endpoint_died_if_current(inner, endpoint_id, None, from_client);
}

fn endpoint_died_if_current(
    inner: &Arc<ResolverInner>,
    endpoint_id: u64,
    expected_connection_generation: Option<u64>,
    from_client: bool,
) {
    let (listeners, removed) = {
        let mut state = lock_unpoisoned(&inner.state);
        if let Some(expected) = expected_connection_generation {
            if state
                .by_endpoint
                .get(&endpoint_id)
                .map_or(false, |record| record.connection_generation != expected)
            {
                return;
            }
        }
        let listeners = listeners_for_endpoint(&state, endpoint_id);
        let removed = remove_endpoint_locked(&mut state, endpoint_id);
        (listeners, removed)
    };
    if let Some(record) = removed {
        for listener in listeners {
            listener.on_connection_event(ProviderConnectionEvent::Died {
                connection_generation: record.connection_generation,
            });
        }
        if from_client && !record.acquired.no_release_needed {
            report_unstable_death(inner, record);
        }
    }
}

fn report_unstable_death(inner: &Arc<ResolverInner>, record: ProviderRecord) {
    if let Err(error) = inner
        .lifecycle
        .unstable_provider_died(connection(&record.acquired))
    {
        inner
            .diagnostics
            .record(&format!("report unstable provider death failed: {error}"));
    }
}

pub struct ProviderLease {
    inner: Arc<ResolverInner>,
    endpoint_id: u64,
    endpoint: Arc<dyn ContentProviderEndpoint>,
    reference: ProviderReference,
    released: AtomicBool,
}

/// One external AMS handle. It never enters the normal stable/unstable provider map and therefore
/// cannot be passed to ref/remove/ANR APIs which require `ContentProviderConnection`.
pub struct ExternalProviderLease {
    lifecycle: Arc<dyn ContentProviderLifecycleAuthority>,
    diagnostics: Arc<dyn ContentRuntimeDiagnostics>,
    acquired: Option<AcquiredExternalProvider>,
}

impl ExternalProviderLease {
    pub fn endpoint(&self) -> Result<&Arc<dyn ContentProviderEndpoint>, ContentError> {
        self.acquired
            .as_ref()
            .map(|handle| &handle.endpoint)
            .ok_or_else(|| ContentError::Operation("external provider was released".to_owned()))
    }

    pub fn generation(&self) -> Option<u64> {
        self.acquired.as_ref().map(|handle| handle.generation)
    }

    /// Returns false on a repeated local release and propagates AMS's false result for a stale or
    /// caller-death-cleaned generation. Neither case can decrement a newer token generation.
    pub fn release(&mut self) -> Result<bool, ContentError> {
        let Some(handle) = self.acquired.take() else {
            return Ok(false);
        };
        match self.lifecycle.remove_external(
            &handle.token,
            &handle.requested_authority,
            handle.user_id,
            handle.generation,
        ) {
            Ok(removed) => Ok(removed),
            Err(error) => {
                self.acquired = Some(handle);
                Err(error)
            }
        }
    }
}

impl Drop for ExternalProviderLease {
    fn drop(&mut self) {
        if let Err(error) = self.release() {
            self.diagnostics
                .record(&format!("remove external content provider failed: {error}"));
        }
    }
}

impl ProviderLease {
    /// A skipped explicit release is not retroactively executed by Rust field teardown.
    /// This retires only the local lease object's backstop; ActivityThread's actual
    /// provider count/connection and already committed partial state remain unchanged.
    #[cfg(target_os = "android")]
    fn retire_without_release(&self) { self.released.store(true, Ordering::Release); }
    fn new(
        inner: Arc<ResolverInner>,
        endpoint_id: u64,
        endpoint: Arc<dyn ContentProviderEndpoint>,
        reference: ProviderReference,
    ) -> Self {
        Self {
            inner,
            endpoint_id,
            endpoint,
            reference,
            released: AtomicBool::new(false),
        }
    }

    pub fn endpoint(&self) -> &Arc<dyn ContentProviderEndpoint> {
        &self.endpoint
    }

    /// ActivityThread's provider-ANR route. Only a live ordinary provider connection is accepted;
    /// no-release providers and external handles have no valid ANR connection.
    pub fn app_not_responding_via_provider(&self) -> Result<(), ContentError> {
        if self.released.load(Ordering::Acquire) {
            return Err(ContentError::Operation(
                "provider lease was already released".to_owned(),
            ));
        }
        let inner = &self.inner;
        let connection = {
            let state = lock_unpoisoned(&inner.state);
            let record = state
                .by_endpoint
                .get(&self.endpoint_id)
                .ok_or(ContentError::ProviderDead)?;
            if record.acquired.no_release_needed {
                return Err(ContentError::Operation(
                    "no-release provider has no AMS ANR connection".to_owned(),
                ));
            }
            record.acquired.connection.clone().ok_or_else(|| {
                ContentError::Operation("provider has no AMS connection".to_owned())
            })?
        };
        inner.lifecycle.app_not_responding_via_provider(&connection)
    }

    /// Original same-object once close. A failure leaves closed set and any already-decremented
    /// reference count intact, while existing aliases still refer to this very object.
    pub fn release(&self) -> Result<bool, ContentError> {
        if self.released.swap(true, Ordering::AcqRel) {
            return Ok(false);
        }
        release_reference(&self.inner, self.endpoint_id, self.reference)
    }
}

impl Drop for ProviderLease {
    fn drop(&mut self) {
        if let Err(error) = self.release() {
            self.inner.diagnostics.record(&format!("provider reference finalizer failed: {error}"));
        }
    }
}

impl ProviderLease {
    /// ContentProviderClient.call on this exact acquired Provider. Its caller's
    /// AttributionSource is the one retained by the acquiring ContentResolver.
    pub fn call(&self, request: &ContentCall) -> Result<Option<ContentCallResult>, ContentError> {
        let result = self.endpoint.call(&self.inner.attribution, request);
        if self.reference == ProviderReference::Unstable
            && result.as_ref().is_err_and(ContentError::is_provider_dead) {
            endpoint_died(&self.inner, self.endpoint_id, true);
        }
        result
    }
}

pub struct ContentFile {
    descriptor: Box<dyn ContentFileDescriptor>,
    _lease: ProviderLease,
}

impl ContentFile {
    pub fn descriptor(&self) -> i32 {
        self.descriptor.raw_fd()
    }
}

impl Drop for ResolverData {
    fn drop(&mut self) {
        let records = {
            let state = self
                .state
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.by_key.clear();
            std::mem::take(&mut state.by_endpoint)
        };
        for (_, record) in records {
            if !record.acquired.no_release_needed {
                if record.stable_count > 0 {
                    let _ = self.lifecycle.remove(connection(&record.acquired), true);
                }
                if record.unstable_count > 0 || record.remove_pending {
                    let _ = self.lifecycle.remove(connection(&record.acquired), false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct Endpoint;

    struct Descriptor;

    impl ContentFileDescriptor for Descriptor {
        fn raw_fd(&self) -> i32 {
            17
        }
    }

    impl ContentProviderEndpoint for Endpoint {
        fn endpoint_id(&self) -> u64 {
            7
        }

        fn is_alive(&self) -> bool {
            true
        }

        fn get_type(
            &self,
            _attribution: &ContentAttribution,
            uri: &ContentUri,
        ) -> Result<Option<String>, ContentError> {
            assert_eq!(uri.encoded(), "content://settings/icons/1");
            Ok(Some("image/png".to_owned()))
        }

        fn query(
            &self,
            _attribution: &ContentAttribution,
            _query: &ContentQuery,
        ) -> Result<Option<ContentQueryResult>, ContentError> {
            Ok(Some(ContentQueryResult {
                columns: vec!["value".to_owned()],
                rows: vec![vec![ContentValue::String("ok".to_owned())]],
                generation: 1,
            }))
        }

        fn call(
            &self,
            _attribution: &ContentAttribution,
            _call: &ContentCall,
        ) -> Result<Option<ContentCallResult>, ContentError> {
            Err(ContentError::Operation("unused".to_owned()))
        }

        fn mutate(
            &self,
            _attribution: &ContentAttribution,
            _mutation: &ContentMutation,
        ) -> Result<ContentMutationResult, ContentError> {
            Err(ContentError::Operation("unused".to_owned()))
        }

        fn open_file(
            &self,
            _attribution: &ContentAttribution,
            uri: &ContentUri,
            _mode: &str,
        ) -> Result<Option<Box<dyn ContentFileDescriptor>>, ContentError> {
            assert_eq!(uri.user_id_or(0), 0);
            if uri.path_segments().first().map(String::as_str) == Some("missing") {
                Ok(None)
            } else {
                Ok(Some(Box::new(Descriptor)))
            }
        }
    }

    #[derive(Default)]
    struct Lifecycle(Mutex<Vec<String>>, Mutex<BTreeSet<(u64, u64)>>);

    struct Connection;
    impl ContentProviderConnection for Connection {
        fn binder_identity(&self) -> u64 {
            9
        }
    }

    impl ContentProviderLifecycleAuthority for Lifecycle {
        fn acquire(
            &self,
            _calling_package: &str,
            authority: &str,
            user_id: i32,
            reference: ProviderReference,
            _ready_timeout_millis: u64,
        ) -> Result<Option<AcquiredProvider>, ContentError> {
            self.0
                .lock()
                .unwrap()
                .push(format!("acquire:{authority}:{user_id}:{reference:?}"));
            if authority == "absent" {
                return Ok(None);
            }
            if authority == "acquisition-failure" {
                return Err(ContentError::ProviderNotFound {
                    authority: authority.to_owned(), user_id,
                });
            }
            Ok(Some(AcquiredProvider {
                endpoint: Arc::new(Endpoint),
                authorities: vec![authority.to_owned()],
                connection: Some(Arc::new(Connection)),
                no_release_needed: false,
            }))
        }

        fn adjust_refs(
            &self,
            _connection: &Arc<dyn ContentProviderConnection>,
            stable_delta: i32,
            unstable_delta: i32,
        ) -> Result<bool, ContentError> {
            self.0
                .lock()
                .unwrap()
                .push(format!("ref:{stable_delta}:{unstable_delta}"));
            Ok(true)
        }

        fn remove(
            &self,
            _connection: &Arc<dyn ContentProviderConnection>,
            stable: bool,
        ) -> Result<(), ContentError> {
            self.0.lock().unwrap().push(format!("remove:{stable}"));
            Ok(())
        }

        fn unstable_provider_died(
            &self,
            _connection: &Arc<dyn ContentProviderConnection>,
        ) -> Result<(), ContentError> {
            self.0.lock().unwrap().push("died".to_owned());
            Ok(())
        }

        fn acquire_external(
            &self,
            authority: &str,
            user_id: i32,
            calling_tag: &str,
            token: &Arc<dyn ExternalProviderToken>,
            _ready_timeout_millis: u64,
        ) -> Result<Option<AcquiredExternalProvider>, ContentError> {
            let generation = self
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|entry| entry.starts_with("external-acquire:"))
                .count() as u64
                + 1;
            self.0.lock().unwrap().push(format!(
                "external-acquire:{}:{authority}:{user_id}:{calling_tag}:{generation}",
                token.binder_identity()
            ));
            self.1
                .lock()
                .unwrap()
                .insert((token.binder_identity(), generation));
            Ok(Some(AcquiredExternalProvider {
                endpoint: Arc::new(Endpoint),
                authorities: vec![authority.to_owned()],
                token: token.clone(),
                requested_authority: authority.to_owned(),
                user_id,
                calling_tag: calling_tag.to_owned(),
                owner_pid: 11,
                owner_uid: 10_123,
                generation,
            }))
        }

        fn remove_external(
            &self,
            token: &Arc<dyn ExternalProviderToken>,
            authority: &str,
            user_id: i32,
            generation: u64,
        ) -> Result<bool, ContentError> {
            let removed = {
                let mut active = self.1.lock().unwrap();
                active.remove(&(token.binder_identity(), generation))
            };
            self.0.lock().unwrap().push(format!(
                "external-remove:{}:{authority}:{user_id}:{generation}:{removed}",
                token.binder_identity()
            ));
            Ok(removed)
        }

        fn app_not_responding_via_provider(
            &self,
            connection: &Arc<dyn ContentProviderConnection>,
        ) -> Result<(), ContentError> {
            self.0
                .lock()
                .unwrap()
                .push(format!("anr:{}", connection.binder_identity()));
            Ok(())
        }
    }

    impl Lifecycle {
        fn external_token_died(&self, token_id: u64) {
            self.1
                .lock()
                .unwrap()
                .retain(|(active_token, _)| *active_token != token_id);
        }
    }

    struct ExternalToken {
        id: u64,
        alive: AtomicBool,
    }

    impl ExternalProviderToken for ExternalToken {
        fn binder_identity(&self) -> u64 {
            self.id
        }

        fn is_alive(&self) -> bool {
            self.alive.load(Ordering::Acquire)
        }
    }

    struct NoDeath;
    struct DeathRegistration;
    impl ProviderDeathRegistration for DeathRegistration {}

    impl ProviderDeathAuthority for NoDeath {
        fn link_endpoint_death(
            &self,
            _endpoint: Arc<dyn ContentProviderEndpoint>,
            _callback: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Option<Box<dyn ProviderDeathRegistration>>, ContentError> {
            Ok(Some(Box::new(DeathRegistration)))
        }
    }

    #[derive(Default)]
    struct Scheduler(Mutex<Vec<Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>>>);
    struct Removal;
    impl ScheduledRemoval for Removal {
        fn cancel(&mut self) {}
    }

    impl ContentResolverScheduler for Scheduler {
        fn schedule(
            &self,
            delay_millis: u64,
            task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
        ) -> Result<Box<dyn ScheduledRemoval>, ContentError> {
            assert_eq!(delay_millis, CONTENT_PROVIDER_RETAIN_TIME_MILLIS);
            self.0.lock().unwrap().push(task);
            Ok(Box::new(Removal))
        }
    }

    impl Scheduler {
        fn run(&self) {
            for task in std::mem::take(&mut *self.0.lock().unwrap()) {
                task().unwrap();
            }
        }
    }

    struct Diagnostics(AtomicUsize);
    impl ContentRuntimeDiagnostics for Diagnostics {
        fn record(&self, _detail: &str) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct ConnectionEventCounter(AtomicUsize);

    impl ProviderConnectionListener for ConnectionEventCounter {
        fn on_connection_event(&self, _event: ProviderConnectionEvent) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn uri_user_removal_and_path_normalization_match_content_provider() {
        let uri = ContentUri::parse("content://10@settings//secure///name?x=1").unwrap();
        assert_eq!(uri.user_id_or(0), 10);
        assert_eq!(uri.authority(), "settings");
        assert_eq!(
            uri.path_segments(),
            &["secure".to_owned(), "name".to_owned()]
        );
        assert_eq!(
            uri.without_user_id().unwrap().encoded(),
            "content://settings/secure/name?x=1"
        );
        assert_eq!(
            ContentUri::parse("content://bad@settings/secure")
                .unwrap()
                .user_id_or(0),
            USER_NULL
        );
    }

    #[test]
    fn connection_listener_dedup_uses_arc_data_identity() {
        let shared = Arc::new(ConnectionEventCounter(AtomicUsize::new(0)));
        let shared_listener: Arc<dyn ProviderConnectionListener> = shared.clone();
        let shared_alias: Arc<dyn ProviderConnectionListener> = shared.clone();
        let distinct = Arc::new(ConnectionEventCounter(AtomicUsize::new(0)));
        let distinct_listener: Arc<dyn ProviderConnectionListener> = distinct.clone();
        assert!(same_connection_listener(&shared_listener, &shared_alias));
        assert!(!same_connection_listener(
            &shared_listener,
            &distinct_listener
        ));

        let first_key = ProviderKey {
            authority: "first".to_owned(),
            user_id: 0,
        };
        let second_key = ProviderKey {
            authority: "second".to_owned(),
            user_id: 0,
        };
        let mut state = ResolverState::default();
        state.by_key.insert(first_key.clone(), 7);
        state.by_key.insert(second_key.clone(), 7);
        state.listeners.insert(
            first_key,
            vec![ConnectionListenerEntry {
                id: 1,
                listener: shared_listener,
            }],
        );
        state.listeners.insert(
            second_key,
            vec![
                ConnectionListenerEntry {
                    id: 2,
                    listener: shared_alias,
                },
                ConnectionListenerEntry {
                    id: 3,
                    listener: distinct_listener,
                },
            ],
        );

        let listeners = listeners_for_endpoint(&state, 7);
        assert_eq!(listeners.len(), 2);
        for listener in listeners {
            listener.on_connection_event(ProviderConnectionEvent::Published {
                connection_generation: 1,
            });
        }
        assert_eq!(shared.0.load(Ordering::Relaxed), 1);
        assert_eq!(distinct.0.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn stable_unstable_counts_and_delayed_remove_follow_activity_thread() {
        let lifecycle = Arc::new(Lifecycle::default());
        let scheduler = Arc::new(Scheduler::default());
        let resolver = NativeContentResolver::new(
            ContentAttribution {
                calling_pid: 11,
                calling_uid: 10_123,
                calling_package: "com.example".to_owned(),
                attribution_tag: None,
                #[cfg(target_os = "android")]
                attribution_source: None,
            },
            lifecycle.clone(),
            Arc::new(NoDeath),
            scheduler.clone(),
            Arc::new(Diagnostics(AtomicUsize::new(0))),
            1,
            0,
            34, // This test's explicit ApplicationInfo targetSdkVersion fixture.
            Arc::new(|| "com.example".to_owned()), // Actual fixture Context package, not op-package.
        )
        .unwrap();
        let uri = ContentUri::parse("content://settings/secure/name").unwrap();
        let stable = resolver
            .acquire(&uri, 0, ProviderReference::Stable)
            .unwrap();
        let unstable = resolver
            .acquire(&uri, 0, ProviderReference::Unstable)
            .unwrap();
        drop(unstable);
        drop(stable);
        scheduler.run();
        assert_eq!(
            *lifecycle.0.lock().unwrap(),
            vec![
                "acquire:settings:0:Stable",
                "ref:0:1",
                "ref:0:-1",
                "ref:-1:1",
                "remove:false",
            ]
        );
        // A null acquire is the original query-null result, not an empty cursor.
        // Even a similarly named acquisition error must remain an error.
        let mut query = ContentQuery {
            uri: ContentUri::parse("content://absent/events").unwrap(),
            projection: None,
            arguments: None,
        };
        assert!(resolver.query(&query, 0).unwrap().is_none());
        query.uri = ContentUri::parse("content://acquisition-failure/events").unwrap();
        assert!(matches!(resolver.query(&query, 0), Err(ContentError::ProviderNotFound { .. })));
        assert!(resolver.connection_generation("absent", 0).is_none());

        // The live provider owns this resolver independently. Its final release
        // queues removal, then the last resolver Drop must remove the pending
        // connection exactly once before its fields are retired. The queued
        // weak callback must not resurrect or remove it a second time.
        let lease = resolver.acquire(&uri, 0, ProviderReference::Stable).unwrap();
        let weak = Arc::downgrade(&resolver.inner);
        let before = lifecycle.0.lock().unwrap().len();
        drop(resolver);
        assert!(weak.upgrade().is_some());
        drop(lease);
        assert!(weak.upgrade().is_none());
        assert_eq!(&lifecycle.0.lock().unwrap()[before..], &["ref:-1:1", "remove:false"]);
        let after = lifecycle.0.lock().unwrap().len();
        scheduler.run();
        assert_eq!(lifecycle.0.lock().unwrap().len(), after);
    }

    #[test]
    fn get_type_uses_stable_lease_and_strips_routing_user_from_provider_uri() {
        let lifecycle = Arc::new(Lifecycle::default());
        let scheduler = Arc::new(Scheduler::default());
        let resolver = NativeContentResolver::new(
            ContentAttribution {
                calling_pid: 11,
                calling_uid: 10_123,
                calling_package: "com.example".to_owned(),
                attribution_tag: None,
                #[cfg(target_os = "android")]
                attribution_source: None,
            },
            lifecycle.clone(),
            Arc::new(NoDeath),
            scheduler.clone(),
            Arc::new(Diagnostics(AtomicUsize::new(0))),
            1,
            0,
            34, // This test's explicit ApplicationInfo targetSdkVersion fixture.
            Arc::new(|| "com.example".to_owned()), // Actual fixture Context package, not op-package.
        )
        .unwrap();
        let uri = ContentUri::parse("content://10@settings/icons/1").unwrap();

        assert_eq!(
            resolver.get_type(&uri, 0).unwrap().as_deref(),
            Some("image/png")
        );
        scheduler.run();
        assert_eq!(
            *lifecycle.0.lock().unwrap(),
            vec!["acquire:settings:10:Stable", "ref:-1:1", "remove:false",]
        );
    }

    #[test]
    fn nullable_open_file_releases_null_and_retains_non_null_descriptor_lease() {
        let lifecycle = Arc::new(Lifecycle::default());
        let scheduler = Arc::new(Scheduler::default());
        let resolver = NativeContentResolver::new(
            ContentAttribution {
                calling_pid: 11,
                calling_uid: 10_123,
                calling_package: "com.example".to_owned(),
                attribution_tag: None,
                #[cfg(target_os = "android")]
                attribution_source: None,
            },
            lifecycle.clone(),
            Arc::new(NoDeath),
            scheduler.clone(),
            Arc::new(Diagnostics(AtomicUsize::new(0))),
            1,
            0,
            34, // This test's explicit ApplicationInfo targetSdkVersion fixture.
            Arc::new(|| "com.example".to_owned()), // Actual fixture Context package, not op-package.
        )
        .unwrap();

        let missing = ContentUri::parse("content://10@settings/missing").unwrap();
        assert!(resolver.open_file(&missing, 0, "r").unwrap().is_none());
        scheduler.run();
        assert_eq!(
            *lifecycle.0.lock().unwrap(),
            vec!["acquire:settings:10:Unstable", "remove:false"]
        );

        lifecycle.0.lock().unwrap().clear();
        let present = ContentUri::parse("content://10@settings/present").unwrap();
        let file = resolver.open_file(&present, 0, "r").unwrap().unwrap();
        assert_eq!(file.descriptor(), 17);
        scheduler.run();
        assert_eq!(
            *lifecycle.0.lock().unwrap(),
            vec!["acquire:settings:10:Unstable"]
        );
        drop(file);
        scheduler.run();
        assert_eq!(
            *lifecycle.0.lock().unwrap(),
            vec!["acquire:settings:10:Unstable", "remove:false"]
        );
    }

    #[test]
    fn external_token_generation_blocks_aba_duplicate_remove_and_caller_death() {
        let lifecycle = Arc::new(Lifecycle::default());
        let resolver = NativeContentResolver::new(
            ContentAttribution {
                calling_pid: 11,
                calling_uid: 10_123,
                calling_package: "com.example".to_owned(),
                attribution_tag: None,
                #[cfg(target_os = "android")]
                attribution_source: None,
            },
            lifecycle.clone(),
            Arc::new(NoDeath),
            Arc::new(Scheduler::default()),
            Arc::new(Diagnostics(AtomicUsize::new(0))),
            1,
            0,
            34, // This test's explicit ApplicationInfo targetSdkVersion fixture.
            Arc::new(|| "com.example".to_owned()), // Actual fixture Context package, not op-package.
        )
        .unwrap();
        let concrete = Arc::new(ExternalToken {
            id: 41,
            alive: AtomicBool::new(false),
        });
        let token: Arc<dyn ExternalProviderToken> = concrete.clone();
        assert!(matches!(
            resolver.acquire_external("settings", 0, "*test*", token.clone()),
            Err(ContentError::ProviderDead)
        ));

        concrete.alive.store(true, Ordering::Release);
        let mut first = resolver
            .acquire_external("settings", 0, "*test*", token.clone())
            .unwrap();
        let first_generation = first.generation().unwrap();
        assert!(first.release().unwrap());
        assert!(!first.release().unwrap());

        let mut second = resolver
            .acquire_external("settings", 0, "*test*", token.clone())
            .unwrap();
        let second_generation = second.generation().unwrap();
        assert!(second_generation > first_generation);
        assert!(!lifecycle
            .remove_external(&token, "settings", 0, first_generation)
            .unwrap());
        lifecycle.external_token_died(token.binder_identity());
        assert!(!second.release().unwrap());
    }

    #[test]
    fn provider_anr_requires_a_live_ordinary_connection() {
        let lifecycle = Arc::new(Lifecycle::default());
        let resolver = NativeContentResolver::new(
            ContentAttribution {
                calling_pid: 11,
                calling_uid: 10_123,
                calling_package: "com.example".to_owned(),
                attribution_tag: None,
                #[cfg(target_os = "android")]
                attribution_source: None,
            },
            lifecycle.clone(),
            Arc::new(NoDeath),
            Arc::new(Scheduler::default()),
            Arc::new(Diagnostics(AtomicUsize::new(0))),
            1,
            0,
            34, // This test's explicit ApplicationInfo targetSdkVersion fixture.
            Arc::new(|| "com.example".to_owned()), // Actual fixture Context package, not op-package.
        )
        .unwrap();
        let uri = ContentUri::parse("content://settings/secure/name").unwrap();
        let lease = resolver
            .acquire(&uri, 0, ProviderReference::Unstable)
            .unwrap();
        lease.app_not_responding_via_provider().unwrap();
        lease.release().unwrap();
        assert!(matches!(
            lease.app_not_responding_via_provider(),
            Err(ContentError::Operation(_))
        ));
        assert!(lifecycle
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|event| event == "anr:9"));
    }

    #[test]
    fn merged_observer_uris_unregister_one_binder_identity() {
        struct Observer(AtomicUsize);
        struct ObserverBinder;
        impl ContentObserverBinder for ObserverBinder {
            fn observer_id(&self) -> u64 { 47 }
            fn as_binder(&self) -> Result<binder::SpIBinder, ContentError> {
                Err(ContentError::Operation("mock observer has no wire Binder".to_owned()))
            }
        }
        impl ContentObserverTransport for Observer {
            fn observer_id(&self) -> u64 { 47 }
            fn dispatch(&self, _change: ContentObserverChange) -> Result<(), ContentError> {
                Ok(())
            }
            fn get_content_observer(&self, _create: &dyn Fn(Arc<ContentObserverDispatchFactory>)
                -> Arc<dyn ContentObserverBinder>) -> Result<Arc<dyn ContentObserverBinder>, ContentError> {
                Ok(Arc::new(ObserverBinder))
            }
            fn release(&self) -> Option<Arc<dyn ContentObserverBinder>> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Some(Arc::new(ObserverBinder))
            }
        }
        struct Service(AtomicUsize);
        impl ContentObserverServiceEndpoint for Service {
            fn register(&self, _uri: &ContentUri, _descendants: bool,
                _observer: Arc<dyn ContentObserverTransport>, _user: i32, _sdk: i32)
                -> Result<bool, ContentError> { Ok(true) }
            fn unregister(&self, observer: Arc<dyn ContentObserverBinder>) -> Result<(), ContentError> {
                assert_eq!(observer.observer_id(), 47);
                assert_eq!(self.0.fetch_add(1, Ordering::Relaxed), 0);
                Ok(())
            }
            fn notify_change(&self, _request: ContentObserverServiceNotifyRequest<'_>)
                -> Result<(), ContentError> { Ok(()) }
        }
        let observer = Arc::new(Observer(AtomicUsize::new(0)));
        let service = Arc::new(Service(AtomicUsize::new(0)));
        let entry = || ObserverRegistrationInner {
            service: service.clone(), observer: observer.clone(), active: AtomicBool::new(true),
        };
        let first = ContentObserverRegistration { inner: Some(vec![entry()]) };
        let second = ContentObserverRegistration { inner: Some(vec![entry(), entry()]) };
        ContentObserverRegistration::merge(first, second).unregister().unwrap();
        assert_eq!(observer.0.load(Ordering::Relaxed), 1);
        assert_eq!(service.0.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn observer_generation_release_retires_owner_but_not_already_accepted_work() {
        struct Owner { state: ContentObserverBinderState }
        struct Dispatch {
            owner: Arc<Owner>,
            accepted: Arc<Mutex<Vec<Arc<Owner>>>>,
        }
        impl ContentObserverDispatch for Dispatch {
            fn dispatch(&self, _change: ContentObserverChange) -> Result<(), ContentError> {
                // Same strong accepted-work edge as the real Handler closure.
                lock_unpoisoned(&self.accepted).push(self.owner.clone());
                Ok(())
            }
        }
        struct ObserverBinder {
            factory: Arc<ContentObserverDispatchFactory>,
            native: Mutex<Option<Weak<dyn ContentObserverDispatch>>>,
        }
        impl ObserverBinder {
            // Model only JavaBBinderHolder's existing weak native-handle edge;
            // no host Binder/Looper implementation is introduced by this fixture.
            fn native(&self) -> Result<Arc<dyn ContentObserverDispatch>, ContentError> {
                let mut cached = lock_unpoisoned(&self.native);
                if let Some(dispatch) = cached.as_ref().and_then(Weak::upgrade) {
                    return Ok(dispatch);
                }
                let dispatch = (self.factory)()?;
                *cached = Some(Arc::downgrade(&dispatch));
                Ok(dispatch)
            }
        }
        impl ContentObserverBinder for ObserverBinder {
            fn observer_id(&self) -> u64 { 91 }
            fn as_binder(&self) -> Result<binder::SpIBinder, ContentError> {
                Err(ContentError::Operation("unit fixture has no native Binder".into()))
            }
        }
        let accepted = Arc::new(Mutex::new(Vec::new()));
        let generations: Mutex<Vec<Arc<ObserverBinder>>> = Mutex::new(Vec::new());
        let create = |factory: Arc<ContentObserverDispatchFactory>| -> Arc<dyn ContentObserverBinder> {
            let binder = Arc::new(ObserverBinder { factory, native: Mutex::new(None) });
            lock_unpoisoned(&generations).push(binder.clone());
            binder
        };
        let factory = |weak: Weak<Owner>| -> Arc<ContentObserverDispatchFactory> {
            let accepted = accepted.clone();
            Arc::new(move || Ok(Arc::new(Dispatch {
                owner: weak.upgrade().unwrap(), accepted: accepted.clone(),
            })))
        };

        // No native Binder has escaped: mTransport was created, but registration
        // failed before a server retained it. No unregister/release rollback runs.
        let failed = Arc::new(Owner { state: ContentObserverBinderState::default() });
        let failed_weak = Arc::downgrade(&failed);
        let failed_transport = failed.state.get_or_create_classified(
            factory(failed_weak.clone()), &create).unwrap();
        let failed_native = lock_unpoisoned(&generations)[0].native().unwrap();
        drop(failed_native);
        drop(failed);
        assert!(failed_weak.upgrade().is_none());
        drop(failed_transport);

        // The last real server/native root can also retire the owner without
        // invoking releaseContentObserver or inventing an unregister rollback.
        let remote_owner = Arc::new(Owner { state: ContentObserverBinderState::default() });
        let remote_weak = Arc::downgrade(&remote_owner);
        let remote_transport = remote_owner.state.get_or_create_classified(
            factory(remote_weak.clone()), &create).unwrap();
        let remote = lock_unpoisoned(&generations)[1].native().unwrap();
        drop(remote_owner);
        assert!(remote_weak.upgrade().is_some());
        drop(remote);
        assert!(remote_weak.upgrade().is_none());
        drop(remote_transport);

        let owner = Arc::new(Owner { state: ContentObserverBinderState::default() });
        let weak = Arc::downgrade(&owner);
        let first = owner.state.get_or_create_classified(factory(weak.clone()), &create).unwrap();
        let second = owner.state.get_or_create_classified(factory(weak.clone()), &create).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(lock_unpoisoned(&generations).len(), 3);
        let native = lock_unpoisoned(&generations)[2].native().unwrap();
        let repeated = lock_unpoisoned(&generations)[2].native().unwrap();
        assert!(Arc::ptr_eq(&native, &repeated));
        drop(repeated);
        // A successful server registration's native Binder keeps the complete
        // same dictionary alive even if construction later throws during reload.
        drop(owner);
        assert!(weak.upgrade().is_some());
        let change = || ContentObserverChange {
            self_change: false, uris: Vec::new(), flags: 0, user_id: 0,
        };
        native.dispatch(change()).unwrap();
        assert!(weak.upgrade().unwrap().state.release().is_some());
        native.dispatch(change()).unwrap();
        assert_eq!(lock_unpoisoned(&accepted).len(), 1);
        assert!(weak.upgrade().unwrap().state.release().is_none());
        // Clearing this generation did not weaken an already accepted Handler
        // callback. Only that callback's final release now retires the owner.
        lock_unpoisoned(&accepted).clear();
        assert!(weak.upgrade().is_none());
        // A later asBinder on detached Transport must not republish the owner.
        drop(native);
        lock_unpoisoned(&generations)[2].native().unwrap().dispatch(change()).unwrap();
        assert!(lock_unpoisoned(&accepted).is_empty());
    }
}
