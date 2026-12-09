// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached constructor and no-people process path of the original signal extractor.
//! Its Content observer and per-user Context cache belong to this one extractor instance;
//! neither is moved to NotificationMessagingUtil or a process-wide Contacts manager.

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverServiceEndpoint,
    ContentObserverTransport, ContentUri, NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const CONTACTS_URI: &str = "content://com.android.contacts/contacts";
const ENABLED_SETTING: &str = "validate_notification_people_enabled";

#[path = "notification_people_process.rs"]
mod process;

#[derive(Default)]
struct PeopleCache {
    // No contact handle is looked up on the reached PRE_BOOT Builder. The original cache still
    // has an instance and observer invalidation count; nonempty lookup state is a separate P1.
    entries: BTreeMap<String, ()>,
    eviction_count: i32,
}

pub(in crate::notification_manager_service) struct ValidateNotificationPeople {
    usage_stats: Arc<crate::notification_manager_service::notification_usage_stats::NotificationUsageStats>,
    // Original constructor-owned state/lifetime; its unconnected future reader is withdrawn.
    _retained_base_context: NativeApplicationContext,
    _retained_enabled: bool,
    _retained_user_contexts: Mutex<BTreeMap<i32, NativeApplicationContext>>,
    _cache: Arc<Mutex<PeopleCache>>,
    _observer: Option<Arc<NativeContentObserverTransport>>,
    _service: Option<Arc<dyn ContentObserverServiceEndpoint>>,
}

impl ValidateNotificationPeople {
    /// Original initialize: allocate Context map and 200-entry LRU owner; read Global setting;
    /// when _retained_enabled, create a distinct current-Looper Handler and register Contacts observer
    /// with descendants=true and USER_ALL. The registrar's internal bool is ignored like the
    /// original void API; an accepted observer is never automatically unregistered here.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        settings: &NativeSettingsIntClient,
        usage_stats: Arc<crate::notification_manager_service::notification_usage_stats::NotificationUsageStats>,
    ) -> Result<Self, CallbackFailure> {
        process::initialize_logging();
        let cache = Arc::new(Mutex::new(PeopleCache::default()));
        let _retained_enabled = settings.global(ENABLED_SETTING, 1)? == 1;
        let (observer, service) = if _retained_enabled {
            // `new Handler()` binds a distinct synchronous target to the calling thread's
            // Looper, including the original no-Looper RuntimeException and thread readout.
            let handler = Handler::new_current()?;
            let callback_cache = Arc::clone(&cache);
            let observer = NativeContentObserverTransport::new_fallible_handler(
                allocate_content_observer_id(),
                HandlerExecutor::new(&handler),
                Arc::new(move |_change: ContentObserverChange| {
                    let mut cache = callback_cache
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    process::log_cache_eviction(cache.eviction_count);
                    cache.entries.clear();
                    cache.eviction_count = cache.eviction_count.wrapping_add(1);
                    Ok(())
                }),
            )
            .map_err(|error| error.into_callback_failure())?;
            let uri =
                ContentUri::parse(CONTACTS_URI).map_err(|error| error.into_callback_failure())?;
            let resolver = context.content_resolver().map_err(|error| {
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error))
            })?;
            let service = native_framework::native_content_adapter::framework_content_service()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            let target_sdk = context.application_target_sdk().map_err(|error| {
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error))
            })?;
            let transport: Arc<dyn ContentObserverTransport> = observer.clone();
            let _registered = resolver
                .register_retained_content_observer(&service, &uri, true, transport, -1, target_sdk)
                .map_err(|error| error.into_callback_failure())?;
            (Some(observer), Some(service))
        } else {
            (None, None)
        };
        Ok(Self {
            usage_stats,
            _retained_base_context: context,
            _retained_enabled,
            _retained_user_contexts: Mutex::new(BTreeMap::new()),
            _cache: cache,
            _observer: observer,
            _service: service,
        })
    }

}
