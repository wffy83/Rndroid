// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/SyncAdaptersCache.java
// Copyright (C) 2009 The Android Open Source Project

//! Android 14 SyncAdaptersCache and its RegisteredServicesCache selection state.
//! Package owns service resolution; this Framework owner owns per-user selected types, the
//! persistent type/UID map, notification and the authority-to-package derived cache.

#[cfg(native_framework_libcore)]
use crate::native_process_uid;
use crate::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeApplicationContext, NativeBroadcastReceiver,
    NativeContextPackageManager, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_package_framework_cache::registered_services_cache::{RegisteredServicesCache,
    RegisteredServiceKey, RegisteredServiceInfo, RegisteredServicesEnvironment,
    RegisteredServicesKeyCodec, RegisteredServicesListener, RegisteredServicesCacheHooks, CacheError};
use crate::native_intent::IntentFilter;
use crate::native_package_client::SyncAdapterService;
use native_system_resources_client::styleables;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
/// SyncAdapterType equality uses only the authority and account type.
pub struct SyncAdapterKey {
    /// Content authority.
    pub authority: String,
    /// Account type.
    pub account_type: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Original SyncAdapterType fields; `key` alone controls map identity.
pub struct SyncAdapterType {
    /// Identity used by RegisteredServicesCache.
    pub key: SyncAdapterKey,
    /// Whether the adapter is exposed to users.
    pub user_visible: bool,
    /// Whether upload syncs are supported.
    pub supports_uploading: bool,
    /// Whether the adapter is always syncable.
    pub is_always_syncable: bool,
    /// Whether accounts may run in parallel.
    pub allow_parallel_syncs: bool,
    /// Optional settings activity.
    pub settings_activity: Option<String>,
    /// Declaring package, absent only in persisted key rows.
    pub package_name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// RegisteredServicesCache.ServiceInfo for one selected adapter.
pub struct SyncAdapterServiceInfo {
    /// Parsed service attributes.
    pub adapter: SyncAdapterType,
    /// Service package used for binding.
    pub package_name: String,
    /// Fully qualified service name used for binding.
    pub class_name: String,
    /// Per-user service UID.
    pub uid: i32,
    /// Low 32 bits of ApplicationInfo.versionCode for updateServices.
    pub application_version_code: i32,
    /// The service's original direct-boot awareness.
    pub direct_boot_aware: bool,
}

/// The original listener is copied together with its Handler before each notification.
pub trait SyncAdapterCacheListener: Send + Sync {
    /// Called on SyncManager's dedicated Handler, with original catch/log responsibility.
    fn on_service_changed(
        &self,
        adapter: SyncAdapterType,
        user_id: i32,
        removed: bool,
    ) -> Result<(), CallbackFailure>;
}

#[derive(Debug)]
/// A transport or uncaught Framework failure; a missing/malformed adapter XML is caught
/// per service by the cache and does not become this error.
pub enum SyncAdapterCacheError {
    /// PackageManager Binder failure.
    Package(binder::Status),
    /// Framework resource or local state failure.
    Framework(String),
    /// The unchanged resource construction Throwable, outside a known parse catch.
    Original(CallbackFailure),
    /// Context.registerReceiver's original owner failure.
    Registration(crate::native_activity_thread_runtime::ContextReceiverError),
    /// Caught AtomicFile/serializer IOException.
    Io(std::io::Error),
}

impl std::fmt::Display for SyncAdapterCacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Package(error) => write!(f, "PackageManager: {error:?}"),
            Self::Framework(error) => f.write_str(error),
            Self::Original(error) => std::fmt::Display::fmt(error, f),
            Self::Registration(error) => write!(f, "registerReceiver: {error}"),
            Self::Io(error) => write!(f, "persistent services I/O: {error}"),
        }
    }
}
impl std::error::Error for SyncAdapterCacheError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), Self::Package(error) => Some(error),
            Self::Registration(error) => Some(error), Self::Io(error) => Some(error),
            Self::Framework(_) => None }
    }
}
impl SyncAdapterCacheError {
    /// Transfers known original exceptions, retaining other failures as owned diagnostics.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(error) => error,
            Self::Package(error) => native_binder_failure_sdk::status_to_callback_failure(error),
            Self::Registration(error) => error.into_callback_failure(),
            other => CallbackFailure::new(other) }
    }
}

enum ParseServiceError {
    Caught(String),
    CaughtOriginal(CallbackFailure),
    Fatal(String),
    Original(CallbackFailure),
}
impl From<CallbackFailure> for ParseServiceError {
    fn from(error: CallbackFailure) -> Self {
        // RegisteredServicesCache catches these checked types, not Resources.NotFound,
        // arbitrary Error or an opaque Native boundary. Inspect only the real retained leaf.
        let caught = error.uncaught().map_or(false, |lease| {
            let caught = if lease.readout.context.is_null() { false } else {
                lease.readout.operations.leaf_view.map_or(false, |view| unsafe {
                    view(lease.readout.context).description.as_ref().and_then(|text| text.class_name())
                        .map_or(false, |class| matches!(class,
                            "android.content.pm.PackageManager$NameNotFoundException" |
                            "java.io.IOException" | "java.io.FileNotFoundException" |
                            "org.xmlpull.v1.XmlPullParserException"))
                })
            };
            unsafe { lease.error.destroy.expect("original resource exception lease")(lease.error.payload); }
            caught
        });
        if caught { Self::CaughtOriginal(error) } else { Self::Original(error) }
    }
}
impl From<String> for ParseServiceError {
    fn from(error: String) -> Self {
        Self::Fatal(error)
    }
}

fn base_key(key: &SyncAdapterKey) -> RegisteredServiceKey {
    RegisteredServiceKey(vec![key.authority.clone(), key.account_type.clone()])
}
fn sync_key(key: &RegisteredServiceKey) -> Result<SyncAdapterKey, CacheError> {
    if key.0.len() != 2 { return Err(CacheError::Diagnostic("SyncAdapter key has wrong arity".to_owned())); }
    Ok(SyncAdapterKey { authority: key.0[0].clone(), account_type: key.0[1].clone() })
}
fn base_error(error: CacheError) -> SyncAdapterCacheError {
    SyncAdapterCacheError::Original(error.into_callback_failure())
}
struct Environment { context: NativeApplicationContext, package_manager: NativeContextPackageManager }
impl RegisteredServicesEnvironment for Environment {
    fn user_exists(&self, user: i32) -> Result<bool, CacheError> {
        let users = self.context.user_manager().map_err(|error|
            CacheError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))?
            .ok_or_else(|| CacheError::Original(native_throwable_sdk::null_pointer_failure()))?;
        users.user_info(user).map(|info| info.is_some()).map_err(|error|
            CacheError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))
    }
    fn alive_user_ids(&self) -> Result<Vec<i32>, CacheError> {
        let users = self.context.user_manager().map_err(|error|
            CacheError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))?
            .ok_or_else(|| CacheError::Original(native_throwable_sdk::null_pointer_failure()))?;
        users.alive_user_ids().map_err(|error|
            CacheError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))
    }
    fn in_system_image(&self, uid: i32) -> Result<bool, CacheError> {
        let Some(packages) = self.package_manager.package_names_for_uid(uid).map_err(|error|
            CacheError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))? else { return Ok(false); };
        for package in packages {
            match self.package_manager.package_info(&package).map_err(|error|
                CacheError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))? {
                None => return Ok(false),
                Some(info) if info.systemApp => return Ok(true),
                Some(_) => {}
            }
        }
        Ok(false)
    }
}
struct KeyCodec;
impl RegisteredServicesKeyCodec for KeyCodec {
    fn parse_key(&self, element: &crate::native_xml::Element) -> Result<Option<RegisteredServiceKey>, CacheError> {
        let authority = element.string("authority");
        let account = element.string("accountType");
        match (authority, account) {
            (Some(authority), Some(account)) => Ok(Some(RegisteredServiceKey(vec![authority, account]))),
            _ => Ok(None),
        }
    }
    fn write_key(&self, key: &RegisteredServiceKey, out: &mut crate::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), CacheError> {
        let key = sync_key(key)?;
        out.attribute("authority", &key.authority).map_err(key_write_error)?;
        out.attribute("accountType", &key.account_type).map_err(key_write_error)
    }
}
fn key_write_error(error: Box<dyn std::error::Error + Send + Sync>) -> CacheError {
    CacheError::from_xml(error)
}
struct Listener(Arc<dyn SyncAdapterCacheListener>);
impl RegisteredServicesListener for Listener {
    fn on_service_changed(&self, key: RegisteredServiceKey, user: i32, removed: bool,
        info: Option<RegisteredServiceInfo>) -> Result<(), CallbackFailure> {
        let adapter = match info {
            Some(info) => info.info.downcast_ref::<SyncAdapterServiceInfo>()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "SyncAdapter listener original info type mismatch")))?.adapter.clone(),
            None => SyncAdapterType { key: sync_key(&key).map_err(CacheError::into_callback_failure)?,
                user_visible: true, supports_uploading: true, is_always_syncable: false,
                allow_parallel_syncs: false, settings_activity: None, package_name: None },
        };
        self.0.on_service_changed(adapter, user, removed)
    }
}

/// The original mServicesLock owner. No Package snapshot is retained across a cache mutation.
pub struct SyncAdaptersCache {
    context: NativeApplicationContext,
    package_manager: NativeContextPackageManager,
    base: Arc<RegisteredServicesCache>,
    authority_packages: Arc<Mutex<HashMap<i32, HashMap<String, Vec<String>>>>>,
    receivers: Mutex<Vec<NativeRegisteredReceiver>>,
}

struct ServicesChanged(Arc<Mutex<HashMap<i32, HashMap<String, Vec<String>>>>>);
impl RegisteredServicesCacheHooks for ServicesChanged {
    fn on_services_changed_locked(&self, user: i32) -> Result<(), CacheError> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&user);
        Ok(())
    }
}

impl SyncAdaptersCache {
    /// Constructs the cache fields only. The full constructor must run legacy migration and
    /// register its three BackgroundThread receivers before this value is published by
    /// SyncManager; this private step cannot be mistaken for a complete Framework constructor.
    fn allocate(
        context: NativeApplicationContext,
        package_manager: NativeContextPackageManager,
    ) -> Result<Arc<Self>, SyncAdapterCacheError> {
        let environment = crate::native_environment_user_storage::AndroidUserStorageEnvironment::from_process_environment()
            .map_err(SyncAdapterCacheError::Framework)?;
        let authority_packages = Arc::new(Mutex::new(HashMap::new()));
        let base = RegisteredServicesCache::new("android.content.SyncAdapter",
            environment.data_directory().to_path_buf(),
            Arc::new(Environment { context: context.clone(), package_manager: package_manager.clone() }),
            Arc::new(KeyCodec)).map_err(base_error)?;
        // Original synchronous specialization hook: same monitor, before persistent writing.
        // A later XML/Runtime failure cannot retain stale authority-package derived state.
        base.set_hooks(Arc::new(ServicesChanged(authority_packages.clone())));
        Ok(Arc::new(Self {
            context,
            package_manager,
            base,
            authority_packages,
            receivers: Mutex::new(Vec::new()),
        }))
    }

    /// RegisteredServicesCache constructor's three distinct receiver identities, each
    /// dispatched on the existing BackgroundThread Handler. Persistent migration runs before
    /// registration; a later registration failure does not undo an earlier accepted filter.
    pub fn new(
        context: NativeApplicationContext,
        thread: Arc<NativeSystemActivityThread>,
        background_handler: Handler,
    ) -> Result<Arc<Self>, SyncAdapterCacheError> {
        let package_manager = context
            .package_manager()
            .map_err(SyncAdapterCacheError::Package)?
            .ok_or_else(|| {
                SyncAdapterCacheError::Framework(
                    "SyncAdaptersCache Context PackageManager is null".to_owned(),
                )
            })?;
        let cache = Self::allocate(context, package_manager)?;
        let high_priority = if native_process_uid::my_uid() < 10_000 {
            1_000
        } else {
            0
        };
        let package_filter = {
            let mut filter = IntentFilter {
                priority: high_priority,
                ..Default::default()
            };
            for action in [
                "android.intent.action.PACKAGE_ADDED",
                "android.intent.action.PACKAGE_CHANGED",
                "android.intent.action.PACKAGE_REMOVED",
            ] {
                filter.add_action(action);
            }
            filter.add_data_scheme("package");
            filter
        };
        cache.register(
            &thread,
            &background_handler,
            ReceiverKind::Package,
            package_filter,
            -1,
        )?;
        let external_filter = {
            let mut filter = IntentFilter {
                priority: high_priority,
                ..Default::default()
            };
            filter.add_action("android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE");
            filter.add_action("android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE");
            filter
        };
        cache.register(
            &thread,
            &background_handler,
            ReceiverKind::External,
            external_filter,
            cache.context.user_id() as i32,
        )?;
        let user_filter = {
            let mut filter = IntentFilter {
                priority: high_priority,
                ..Default::default()
            };
            filter.add_action("android.intent.action.USER_REMOVED");
            filter
        };
        cache.register(
            &thread,
            &background_handler,
            ReceiverKind::UserRemoved,
            user_filter,
            cache.context.user_id() as i32,
        )?;
        Ok(cache)
    }

    fn register(
        self: &Arc<Self>,
        thread: &NativeSystemActivityThread,
        handler: &Handler,
        kind: ReceiverKind,
        filter: IntentFilter,
        user_id: i32,
    ) -> Result<(), SyncAdapterCacheError> {
        let (receiver, _) = thread
            .register_receiver_on_handler(
                Box::new(CacheReceiver {
                    cache: Arc::clone(self),
                    kind,
                }),
                ReceiverRegistrationSpec {
                    filter,
                    package_name: self.context.package_name(),
                    feature_id: None,
                    receiver_id: None,
                    required_permission: None,
                    user_id,
                    flags: 0,
                },
                handler,
            )
            .map_err(SyncAdapterCacheError::Registration)?;
        self.receivers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(receiver);
        Ok(())
    }

    /// Original lazy selection, delegated to this specialization's shared base instance.
    pub fn get_service_info(&self, authority: &str, account_type: &str, user: i32)
        -> Result<Option<SyncAdapterServiceInfo>, SyncAdapterCacheError> {
        let _monitor = self.base.monitor().enter();
        self.base.ensure_user_loaded(user).map_err(base_error)?;
        if !self.base.services_resolved(user) { self.generate_services_map(None, user)?; }
        self.base.service_info(user, &RegisteredServiceKey(vec![authority.to_owned(), account_type.to_owned()]))
            .map(|info| info.info.downcast_ref::<SyncAdapterServiceInfo>().cloned().ok_or_else(||
                SyncAdapterCacheError::Framework("Selected SyncAdapter info type mismatch".to_owned()))).transpose()
    }
    /// Lazily resolves this user's services and returns their snapshot under the base monitor.
    pub fn get_all_services(&self, user: i32) -> Result<Vec<SyncAdapterServiceInfo>, SyncAdapterCacheError> {
        let _monitor = self.base.monitor().enter();
        self.base.ensure_user_loaded(user).map_err(base_error)?;
        if !self.base.services_resolved(user) { self.generate_services_map(None, user)?; }
        self.base.all_services(user).into_iter().map(|info|
            info.info.downcast_ref::<SyncAdapterServiceInfo>().cloned().ok_or_else(||
                SyncAdapterCacheError::Framework("Selected SyncAdapter info type mismatch".to_owned()))).collect()
    }
    /// Invalidates the shared user cache before clearing Sync-derived authority packages.
    pub fn invalidate_cache(&self, user: i32) -> Result<(), SyncAdapterCacheError> {
        let _monitor = self.base.monitor().enter();
        self.base.invalidate_cache(user).map_err(base_error)?;
        self.authority_packages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&user);
        Ok(())
    }
    /// Sync-specific derived cache; base ownership/selection/persistence is not duplicated.
    pub fn get_sync_adapter_packages_for_authority(&self, authority: &str, user: i32)
        -> Result<Vec<String>, SyncAdapterCacheError> {
        let _monitor = self.base.monitor().enter();
        let services = self.get_all_services(user)?;
        let mut derived = self.authority_packages.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entries = derived.entry(user).or_default();
        if let Some(packages) = entries.get(authority) { return Ok(packages.clone()); }
        let packages: Vec<_> = services.into_iter().filter(|service| service.adapter.key.authority == authority)
            .map(|service| service.package_name).collect();
        entries.insert(authority.to_owned(), packages.clone());
        Ok(packages)
    }
    /// Listener/Handler and per-notification strong leases belong to the shared original base.
    pub fn set_listener(&self, listener: Arc<dyn SyncAdapterCacheListener>, handler: Handler) {
        self.base.set_listener(Arc::new(Listener(listener)), handler);
    }

    /// RegisteredServicesCache.parseServiceInfo with SyncAdaptersCache's typed attributes.
    /// A missing metadata ID, wrong root or malformed XML is a per-candidate skip.
    fn parse_service(
        &self,
        service: &SyncAdapterService,
    ) -> Result<Option<SyncAdapterServiceInfo>, ParseServiceError> {
        let metadata = service
            .service
            .metadata
            .iter()
            .find(|item| item.name == "android.content.SyncAdapter" && item.kind == 4);
        let Some(id) = metadata.and_then(|item| u32::try_from(item.bits).ok()).filter(|id| *id != 0)
            else { return Err(ParseServiceError::Caught(
                "No android.content.SyncAdapter meta-data".to_owned())); };
        let resources = self.package_manager.sync_adapter_resources(service)?;
        let mut parser = resources.xml(id)?;
        let parsed = (|| -> Result<Option<SyncAdapterType>, ParseServiceError> {
            loop {
                let event = parser.next_event().map_err(|error| match error {
                    native_system_resources_client::XmlResourceError::Parser(message) => {
                        ParseServiceError::Caught(message)
                    }
                    native_system_resources_client::XmlResourceError::Resource(message) => {
                        ParseServiceError::Fatal(message)
                    }
                })?;
                if event.event_type == 1 {
                    return Err(ParseServiceError::Caught("No start tag found".to_owned()));
                }
                if event.event_type != 2 {
                    continue;
                }
                if event.name.as_deref() != Some("sync-adapter") {
                    return Err(ParseServiceError::Caught(
                        "Meta-data does not start with sync-adapter tag".to_owned(),
                    ));
                }
                break;
            }
            let mut attributes =
                resources.obtain_attributes(&mut parser, &styleables::SYNCADAPTER)?;
            let parsed = (|| -> Result<Option<SyncAdapterType>, ParseServiceError> {
                let authority = attributes.get_string(styleables::SYNCADAPTER_CONTENTAUTHORITY)?;
                let account_type = attributes.get_string(styleables::SYNCADAPTER_ACCOUNTTYPE)?;
                let (Some(authority), Some(account_type)) = (authority, account_type) else {
                    return Ok(None);
                };
                if authority.is_empty() || account_type.is_empty() {
                    return Ok(None);
                }
                Ok(Some(SyncAdapterType {
                    key: SyncAdapterKey {
                        authority,
                        account_type,
                    },
                    user_visible: attributes
                        .get_boolean(styleables::SYNCADAPTER_USERVISIBLE, true)?,
                    supports_uploading: attributes
                        .get_boolean(styleables::SYNCADAPTER_SUPPORTSUPLOADING, true)?,
                    is_always_syncable: attributes
                        .get_boolean(styleables::SYNCADAPTER_ISALWAYSSYNCABLE, false)?,
                    allow_parallel_syncs: attributes
                        .get_boolean(styleables::SYNCADAPTER_ALLOWPARALLELSYNCS, false)?,
                    settings_activity: attributes
                        .get_string(styleables::SYNCADAPTER_SETTINGSACTIVITY)?,
                    package_name: Some(service.service.packageName.clone()),
                }))
            })();
            attributes.recycle()?;
            parsed
        })();
        parser.close();
        Ok(parsed?.map(|adapter| SyncAdapterServiceInfo {
            adapter,
            package_name: service.service.packageName.clone(),
            class_name: service.service.className.clone(),
            uid: service.service.uid,
            application_version_code: service.applicationVersionCode,
            direct_boot_aware: service.directBootAware,
        }))
    }

    /// The original per-user lazy PM scan. The receiver path queries/parses before the
    /// mServicesLock selection pass; lazy getters already hold that reentrant monitor.
    /// The Rust data mutex never crosses Package Binder, listener posting, or file I/O.
    fn generate_services_map(
        &self,
        changed_uids: Option<&[i32]>,
        user_id: i32,
    ) -> Result<(), SyncAdapterCacheError> {
        let allow_instant = {
            let _monitor = self.base.monitor().enter();
            self.base.ensure_user_loaded(user_id).map_err(base_error)?;
            self.base.bind_instant_service_allowed(user_id).map_err(base_error)?
        };
        let candidates = self
            .package_manager
            .query_sync_adapter_services(user_id, allow_instant)
            .map_err(SyncAdapterCacheError::Package)?;
        let mut parsed = Vec::new();
        for candidate in candidates {
            match self.parse_service(&candidate) {
                Ok(Some(service)) => parsed.push(service),
                Ok(None) => {
                    crate::native_log_output::warning(
                        crate::native_log_output::SYSTEM,
                        "PackageManager",
                        "Unable to load SyncAdapter service info",
                    );
                }
                Err(ParseServiceError::Caught(error)) => {
                    crate::native_log_output::warning(
                        crate::native_log_output::SYSTEM,
                        "PackageManager",
                        &format!("Unable to load SyncAdapter service info: {error}"),
                    );
                }
                Err(ParseServiceError::CaughtOriginal(error)) => {
                    crate::native_log_output::warning(crate::native_log_output::SYSTEM, "PackageManager",
                        &format!("Unable to load SyncAdapter service info: {error}"));
                }
                Err(ParseServiceError::Fatal(error)) => {
                    return Err(SyncAdapterCacheError::Framework(error));
                }
                Err(ParseServiceError::Original(error)) => {
                    return Err(SyncAdapterCacheError::Original(error));
                }
            }
        }
        let _monitor = self.base.monitor().enter();
        let selected = parsed.into_iter().map(|info| RegisteredServiceInfo {
            key: base_key(&info.adapter.key), uid: info.uid, info: Arc::new(info),
        }).collect::<Vec<_>>();
        self.base.generate_services_map(user_id, &selected, changed_uids).map_err(base_error)?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ReceiverKind {
    Package,
    External,
    UserRemoved,
}

struct CacheReceiver {
    cache: Arc<SyncAdaptersCache>,
    kind: ReceiverKind,
}

impl NativeBroadcastReceiver for CacheReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        match self.kind {
            ReceiverKind::Package => {
                let uid = intent.extra_uid.unwrap_or(-1);
                if uid == -1 {
                    return Ok(());
                }
                let changed = [uid];
                self.cache.handle_package_event(
                    intent.action.as_deref(),
                    intent.extra_replacing.unwrap_or(false),
                    if uid > 0 {
                        Some(changed.as_slice())
                    } else {
                        None
                    },
                    uid / 100_000,
                )
            }
            ReceiverKind::External => {
                let changed = intent
                    .extra_changed_uid_list
                    .as_ref()
                    .and_then(|value| value.as_ref().map(AsRef::as_ref));
                self.cache.handle_package_event(
                    intent.action.as_deref(),
                    intent.extra_replacing.unwrap_or(false),
                    changed.map(Vec::as_slice),
                    0,
                )
            }
            ReceiverKind::UserRemoved => {
                let user = intent.extra_user_handle.unwrap_or(-1);
                let _monitor = self.cache.base.monitor().enter();
                self.cache.base.remove_user(user);
                self.cache.authority_packages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&user);
                Ok(())
            }
        }
        .map_err(|error| ReceiverCallbackError::Original(error.into_callback_failure()))
    }
}

impl SyncAdaptersCache {
    fn handle_package_event(
        &self,
        action: Option<&str>,
        replacing: bool,
        changed_uids: Option<&[i32]>,
        user_id: i32,
    ) -> Result<(), SyncAdapterCacheError> {
        let removal = matches!(
            action,
            Some(
                "android.intent.action.PACKAGE_REMOVED"
                    | "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE"
            )
        );
        if removal && replacing {
            return Ok(());
        }
        self.generate_services_map(changed_uids, user_id)
    }
}
