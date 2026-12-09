// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ReferenceSystemUIModule's DeviceProvisionedControllerImpl.
use crate::{
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    dump_manager::{DumpManager, Dumpable},
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback, UserTrackerImpl}},
};
use native_application_abi::SourceBinding;
use native_context_sdk::{ContentObserverChange, ContentResolver, ContentUri, Context, NativeContentObserverTransport};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak, atomic::{AtomicBool, Ordering}},
};

const TAG: &str = "DeviceProvisionedControllerImpl";
const DEVICE_PROVISIONED: &str = "device_provisioned";
const SECURE_FRP_MODE: &str = "secure_frp_mode";
const USER_SETUP_COMPLETE: &str = "user_setup_complete";
const USER_ALL: i32 = -1;

/// Callbacks are dispatched on MAIN in ArraySet order.
pub trait Listener: Send + Sync {
    fn on_device_provisioned_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_frp_active_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_user_setup_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_user_switched(&self) -> Result<(), CallbackFailure> { Ok(()) }
}

#[derive(Clone, Copy)]
enum Update {
    DeviceProvisioned,
    Frp,
    UserSetup,
    UserSwitched,
}

impl Update {
    fn deliver(self, listener: &dyn Listener) -> Result<(), CallbackFailure> {
        match self {
            Self::DeviceProvisioned => listener.on_device_provisioned_changed(),
            Self::Frp => listener.on_frp_active_changed(),
            Self::UserSetup => listener.on_user_setup_changed(),
            Self::UserSwitched => listener.on_user_switched(),
        }
    }
}

enum UserUpdate {
    Unchanged,
    KnownUsers,
    OneUser(i32),
}

struct Fields {
    user_setup: BTreeMap<i32, bool>,
    listeners: Vec<(i32, Arc<dyn Listener>)>,
    observing: bool,
}

pub struct DeviceProvisionedController {
    resolver: ContentResolver,
    tracker: Arc<UserTrackerImpl>,
    dump: Weak<DumpManager>,
    main: Arc<ExecutorImpl>,
    background: Arc<ExecutorImpl>,
    device_uri: ContentUri,
    frp_uri: ContentUri,
    setup_uri: ContentUri,
    provisioned: AtomicBool,
    frp: AtomicBool,
    initted: AtomicBool,
    stopped: AtomicBool,
    observer: OnceLock<Arc<NativeContentObserverTransport>>,
    tracker_callback: Arc<UserChanged>,
    fields: Mutex<Fields>,
}

struct UserChanged(Weak<DeviceProvisionedController>);

impl Callback for UserChanged {
    fn on_user_changed(&self, user: i32, _: &Context) -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        if owner.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        owner.update_values(false, false, UserUpdate::OneUser(user))?;
        owner.dispatch(Update::UserSwitched)
    }
}

impl DeviceProvisionedController {
    pub(crate) fn new(resolver: ContentResolver, tracker: Arc<UserTrackerImpl>,
        dump: &Arc<DumpManager>, background_handler: Handler, main: Arc<ExecutorImpl>,
        source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let device_uri = setting_uri(native_settings_app_sdk::global_uri_for(DEVICE_PROVISIONED))?;
        let frp_uri = setting_uri(native_settings_app_sdk::secure_uri_for(SECURE_FRP_MODE))?;
        let setup_uri = setting_uri(native_settings_app_sdk::secure_uri_for(USER_SETUP_COMPLETE))?;
        let user = tracker.user_id()?;
        let background = ExecutorImpl::from_handler(background_handler.clone(), source.clone());
        let owner = Arc::new_cyclic(|same: &Weak<Self>| Self {
            resolver, tracker, dump: Arc::downgrade(dump), main, background,
            device_uri, frp_uri, setup_uri, observer: OnceLock::new(),
            tracker_callback: Arc::new(UserChanged(same.clone())),
            provisioned: AtomicBool::new(false), frp: AtomicBool::new(false),
            initted: AtomicBool::new(false), stopped: AtomicBool::new(false),
            fields: Mutex::new(Fields {
                user_setup: BTreeMap::from([(user, false)]),
                listeners: Vec::new(), observing: false,
            }),
        });
        let weak = Arc::downgrade(&owner);
        let callback_source = source.clone();
        let acquire = Arc::new(move || {
            let root = callback_source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let controller = weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let dispatch: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> =
                Arc::new(move |change| {
                    let _root = &root;
                    controller.on_change(change)
                });
            Ok(dispatch)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            background_handler, acquire, source.reference())
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        assert!(owner.observer.set(observer).is_ok(), "original final provisioned observer");
        Ok(owner)
    }

    fn observer(&self) -> &Arc<NativeContentObserverTransport> {
        self.observer.get().expect("original observer assigned before init")
    }

    pub(crate) fn init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.initted.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        self.dump.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_dumpable(TAG, self.clone())?;
        self.update_values(true, true, UserUpdate::KnownUsers)?;
        let callback: Arc<dyn Callback> = self.tracker_callback.clone();
        self.tracker.add_callback(&callback, self.background.clone());
        self.resolver.register_content_observer(&self.device_uri, false, self.observer().clone())
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        self.fields().observing = true;
        self.resolver.register_content_observer(&self.frp_uri, false, self.observer().clone())
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        self.resolver.register_content_observer_for_user(&self.setup_uri, false, self.observer().clone(), USER_ALL)
            .map_err(native_context_sdk::Error::into_callback_failure)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update_values(&self, update_device: bool, update_frp: bool, user: UserUpdate)
        -> Result<(), CallbackFailure> {
        let resolver = self.resolver.resolver_client();
        if update_device {
            let provisioned = native_settings_app_sdk::global_int(&resolver, DEVICE_PROVISIONED, 0)? != 0;
            self.provisioned.store(provisioned, Ordering::Release);
        }
        if update_frp {
            let active = native_settings_app_sdk::global_int(&resolver, SECURE_FRP_MODE, 0)? != 0;
            self.frp.store(active, Ordering::Release);
        }
        let mut fields = self.fields();
        match user {
            UserUpdate::Unchanged => {}
            UserUpdate::KnownUsers => {
                for (&user, setup) in &mut fields.user_setup {
                    *setup = self.read_setup(user)?;
                }
            }
            UserUpdate::OneUser(user) => {
                let setup = self.read_setup(user)?;
                fields.user_setup.insert(user, setup);
            }
        }
        Ok(())
    }

    fn read_setup(&self, user: i32) -> Result<bool, CallbackFailure> {
        native_settings_app_sdk::secure_int_for_user(
            &self.resolver.resolver_client(), USER_SETUP_COMPLETE, 0, user).map(|value| value != 0)
    }

    fn on_change(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        if self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let device = change.uris.contains(&self.device_uri);
        let frp = change.uris.contains(&self.frp_uri);
        let setup = change.uris.contains(&self.setup_uri);
        let user = match (setup, change.user_id) {
            (false, _) => UserUpdate::Unchanged,
            (true, USER_ALL) => UserUpdate::KnownUsers,
            (true, user) => UserUpdate::OneUser(user),
        };
        self.update_values(device, frp, user)?;
        for (changed, event) in [
            (device, Update::DeviceProvisioned), (frp, Update::Frp), (setup, Update::UserSetup),
        ] {
            if changed {
                self.dispatch(event)?;
            }
        }
        Ok(())
    }

    fn dispatch(&self, update: Update) -> Result<(), CallbackFailure> {
        let listeners = self.fields().listeners.iter().map(|(_, listener)| listener.clone()).collect::<Vec<_>>();
        self.main.execute(Runnable::new(move || {
            for listener in &listeners {
                update.deliver(listener.as_ref())?;
            }
            Ok(())
        }))
    }

    pub(crate) fn add_callback(&self, listener: Arc<dyn Listener>) {
        let mut fields = self.fields();
        if fields.listeners.iter().any(|(_, current)| Arc::ptr_eq(current, &listener)) {
            return;
        }
        let hash = ((Arc::as_ptr(&listener) as *const () as usize) >> 3) as i32;
        let position = fields.listeners.partition_point(|(current, _)| *current <= hash);
        fields.listeners.insert(position, (hash, listener));
    }

    pub(crate) fn remove_callback(&self, listener: &Arc<dyn Listener>) {
        let retired = {
            let mut fields = self.fields();
            fields.listeners.iter().position(|(_, current)| Arc::ptr_eq(current, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    pub fn is_device_provisioned(&self) -> bool {
        self.provisioned.load(Ordering::Acquire)
    }

    pub fn is_frp_active(&self) -> Result<bool, CallbackFailure> {
        Ok(self.frp.load(Ordering::Acquire) && !native_build_time::is_debuggable().map_err(CallbackFailure::new)?)
    }

    pub fn current_user(&self) -> Result<i32, CallbackFailure> {
        self.tracker.user_id()
    }

    pub fn is_current_user_setup(&self) -> Result<bool, CallbackFailure> {
        self.is_user_setup(self.current_user()?)
    }

    pub fn is_user_setup(&self, user: i32) -> Result<bool, CallbackFailure> {
        if let Some(value) = self.fields().user_setup.get(&user).copied() {
            return Ok(value);
        }
        let value = self.read_setup(user)?;
        self.fields().user_setup.insert(user, value);
        Ok(value)
    }

    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        self.stopped.store(true, Ordering::Release);
        let callback: Arc<dyn Callback> = self.tracker_callback.clone();
        self.tracker.remove_callback(&callback);
        let observing = self.fields().observing;
        if observing {
            self.resolver.unregister_content_observer(self.observer())
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            self.fields().observing = false;
        }
        if let Some(dump) = self.dump.upgrade() {
            dump.unregister_dumpable(TAG);
        }
        let retired = std::mem::take(&mut self.fields().listeners);
        drop(retired);
        Ok(())
    }
}

impl Dumpable for DeviceProvisionedController {}

fn setting_uri(uri: native_uri_client::Uri) -> Result<ContentUri, CallbackFailure> {
    ContentUri::from_uri(&uri).map_err(native_context_sdk::Error::into_callback_failure)
}
