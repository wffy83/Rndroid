// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerService's one cloud-provider map and H_CLOUD_MEDIA_PROVIDER_CHANGED consumer.
//! The map is not a Job projection: both LocalService replay and Binder updates use this state.

use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use native_framework::native_local_services::{self, DuplicateService};
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

const H_CLOUD_MEDIA_PROVIDER_CHANGED: i32 = 16;
const LOCAL_SERVICE: &str = "android.os.storage.StorageManagerInternal";

/// The original Job-owned listener called on StorageManagerService's HandlerThread.
pub(crate) trait CloudProviderChangeListener: Send + Sync + 'static {
    /// A null authority means that no cloud provider is currently assigned for this user.
    fn on_cloud_provider_changed(&self, user_id: i32, authority: Option<&str>)
        -> Result<(), CallbackFailure>;
}

enum CloudMessage {
    Replay { owner: Arc<CloudMediaProviderState>, listener: Arc<dyn CloudProviderChangeListener> },
    Changed { owner: Arc<CloudMediaProviderState>, user_id: i32,
        authority: Option<String> },
}

struct CloudMessageDispatcher;

impl TypedEventDispatcher<CloudMessage> for CloudMessageDispatcher {
    fn dispatch(&self, message: CloudMessage) {
        self.try_dispatch(message).expect("Storage cloud-provider Handler callback failed");
    }

    fn try_dispatch(&self, message: CloudMessage) -> Result<(), CallbackFailure> {
        match message {
            CloudMessage::Replay { owner, listener } => owner.replay_to_listener(listener.as_ref()),
            CloudMessage::Changed { owner, user_id, authority } =>
                owner.notify_listeners(user_id, authority.as_deref()),
        }
    }
}

/// Original `mCloudMediaProviders` and `StorageManagerInternalImpl` listener set.
/// The same StorageManagerService Handler handles both message variants.
pub(crate) struct CloudMediaProviderState {
    providers_monitor: Monitor,
    providers: Mutex<BTreeMap<i32, Option<String>>>,
    // CopyOnWriteArraySet insertion order and stable published snapshots.
    listeners: Mutex<Arc<Vec<Arc<dyn CloudProviderChangeListener>>>>,
    messages: TypedHandler<CloudMessage>,
}

impl CloudMediaProviderState {
    pub(crate) fn new(handler: &Handler) -> Arc<Self> {
        Arc::new(Self {
            providers_monitor: Monitor::new(),
            providers: Mutex::new(BTreeMap::new()),
            listeners: Mutex::new(Arc::new(Vec::new())),
            messages: handler.typed(Arc::new(CloudMessageDispatcher)),
        })
    }

    /// Java CopyOnWriteArraySet.add precedes an unconditional Handler enqueue, even when
    /// this exact listener was already present. The replay message holds its own reference.
    pub(crate) fn register_cloud_provider_change_listener(
        self: &Arc<Self>, listener: Arc<dyn CloudProviderChangeListener>,
    ) -> Result<(), CallbackFailure> {
        {
            let mut current = self.listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !current.iter().any(|entry| Arc::ptr_eq(entry, &listener)) {
                let mut next = current.as_ref().clone();
                next.push(listener.clone());
                *current = Arc::new(next);
            }
        }
        self.post(CloudMessage::Replay { owner: self.clone(), listener })
    }

    /// `IStorageManager.setCloudMediaProvider`: the caller already passed Storage's original
    /// permission and appId checks. Keep the user key when authority becomes null, compare
    /// nullable values, and enqueue while still under mCloudMediaProviders as in Java.
    pub(crate) fn set(self: &Arc<Self>, user_id: i32, authority: Option<&str>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.providers_monitor.enter();
        let updated = {
            let mut providers = self.providers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = providers.get(&user_id).and_then(Option::as_deref);
            if previous == authority { None } else {
                let authority = authority.map(str::to_owned);
                providers.insert(user_id, authority.clone());
                Some(authority)
            }
        };
        if let Some(authority) = updated {
            self.post(CloudMessage::Changed { owner: self.clone(), user_id, authority })?;
        }
        Ok(())
    }

    fn post(&self, message: CloudMessage) -> Result<(), CallbackFailure> {
        let options = MessageOptions { what: H_CLOUD_MEDIA_PROVIDER_CHANGED,
            ..MessageOptions::default() };
        match self.messages.send(message, options) {
            // Message.sendToTarget ignores false after the HandlerThread queue has quit.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn replay_to_listener(&self, listener: &dyn CloudProviderChangeListener)
        -> Result<(), CallbackFailure> {
        let _monitor = self.providers_monitor.enter();
        let count = self.providers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        // SparseArray.keyAt is ascending userId; the original loop visits indexes backward
        // under this very same recursive monitor, including present keys with null authority.
        // Only the inner Rust field borrow is released around the callback: reentry can acquire
        // the original monitor again and mutate the map before the next keyAt/valueAt lookup.
        for index in (0..count).rev() {
            let current = self.providers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().nth(index).map(|(&id, value)| (id, value.clone()))
                .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                    "mCloudMediaProviders changed under replay callback")))?;
            listener.on_cloud_provider_changed(current.0, current.1.as_deref())?;
        }
        Ok(())
    }

    fn notify_listeners(&self, user_id: i32, authority: Option<&str>)
        -> Result<(), CallbackFailure> {
        let snapshot = self.listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for listener in snapshot.iter() {
            listener.on_cloud_provider_changed(user_id, authority)?;
        }
        Ok(())
    }

    /// Publishes the StorageManagerService-owned listener state at its constructor slot.
    pub(crate) fn publish_local_service(self: &Arc<Self>) -> Result<(), DuplicateService> {
        if native_local_services::add_typed_service(LOCAL_SERVICE, self.clone()) != 0 {
            return Err(DuplicateService);
        }
        Ok(())
    }

    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("StorageManagerInternal provider type"))
    }
}
