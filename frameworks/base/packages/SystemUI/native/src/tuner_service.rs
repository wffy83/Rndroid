// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TunerServiceImpl's Secure setting observation for the system bars and Keyguard.
use crate::{
    concurrency::executor_impl::ExecutorImpl,
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback, UserTrackerImpl}},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    ContentObserverChange, ContentResolver, ContentUri, Context, Error,
    NativeContentObserverTransport,
};
use native_handler_runtime::{CallbackFailure, Handler};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

type Tunable = dyn Fn(Option<&str>) -> Result<(), CallbackFailure> + Send + Sync;

struct WatchedSetting {
    key: &'static str,
    uri: ContentUri,
    listeners: Vec<Arc<Tunable>>,
}

struct State {
    user: i32,
    settings: Vec<WatchedSetting>,
}

pub(crate) struct TunerService {
    resolver: ContentResolver,
    users: Arc<UserTrackerImpl>,
    state: Mutex<State>,
    observer: OnceLock<Arc<NativeContentObserverTransport>>,
    user_callback: OnceLock<Arc<dyn Callback>>,
}

/// The same TunerService registration, removed when its consumer retires.
pub(crate) struct TunableRegistration {
    service: Weak<TunerService>,
    listener: Arc<Tunable>,
}

impl Drop for TunableRegistration {
    fn drop(&mut self) {
        let Some(service) = self.service.upgrade() else { return };
        for setting in &mut service.state().settings {
            setting.listeners.retain(|entry| !Arc::ptr_eq(entry, &self.listener));
        }
    }
}

struct UserChanged(Weak<TunerService>);

impl Callback for UserChanged {
    fn on_user_changed(&self, user: i32, _context: &Context) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |service| service.change_user(user))
    }
}

impl TunerService {
    pub(crate) fn new(
        application: InwardApplicationContext,
        resolver: ContentResolver,
        users: Arc<UserTrackerImpl>,
        handler: Handler,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let user = users.user_id()?;
        let service = Arc::new(Self {
            resolver,
            users,
            state: Mutex::new(State { user, settings: Vec::new() }),
            observer: OnceLock::new(),
            user_callback: OnceLock::new(),
        });
        let weak = Arc::downgrade(&service);
        let source = application.source_binding().clone();
        let callback_source = source.clone();
        let acquire = Arc::new(move || {
            let root = callback_source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let service = weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let delivery: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> =
                Arc::new(move |change| {
                    let _source = &root;
                    service.settings_changed(change)
                });
            Ok(delivery)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            handler.create_handler(false, false), acquire, source.reference(),
        ).map_err(Error::into_callback_failure)?;
        assert!(service.observer.set(observer).is_ok());
        let user_callback: Arc<dyn Callback> = Arc::new(UserChanged(Arc::downgrade(&service)));
        service.users.add_callback(&user_callback, ExecutorImpl::from_handler(handler, source));
        assert!(service.user_callback.set(user_callback).is_ok());
        Ok(service)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn observer(&self) -> &Arc<NativeContentObserverTransport> {
        self.observer.get().expect("TunerService observer initialized")
    }

    /// Original addTunable, with one registered observer URI per key and initial synchronous delivery.
    pub(crate) fn add_tunable(
        self: &Arc<Self>,
        key: &'static str,
        listener: Arc<Tunable>,
    ) -> Result<TunableRegistration, CallbackFailure> {
        let uri = ContentUri::from_uri(&native_settings_app_sdk::secure_uri_for(key))
            .map_err(Error::into_callback_failure)?;
        let (user, register) = {
            let mut state = self.state();
            let register = if let Some(setting) = state.settings.iter_mut().find(|entry| entry.key == key) {
                if !setting.listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) {
                    setting.listeners.push(listener.clone());
                }
                false
            } else {
                state.settings.push(WatchedSetting {
                    key, uri: uri.clone(), listeners: vec![listener.clone()],
                });
                true
            };
            (state.user, register)
        };
        let registration = TunableRegistration { service: Arc::downgrade(self), listener };
        if register {
            if let Err(error) = self.register(&uri, user) {
                self.state().settings.retain(|entry| entry.key != key);
                return Err(error);
            }
        }
        let value = self.read(key, user)?;
        (registration.listener)(value.as_deref())?;
        Ok(registration)
    }

    fn read(&self, key: &str, user: i32) -> Result<Option<String>, CallbackFailure> {
        native_settings_app_sdk::secure_string_for_user(&self.resolver.resolver_client(), key, user)
    }

    /// Original TunerService.getValue(key, default) at a Tunable callback's receipt.
    pub(crate) fn int_value(&self, key: &str, default: i32) -> Result<i32, CallbackFailure> {
        let user = self.state().user;
        native_settings_app_sdk::secure_int_for_user(
            &self.resolver.resolver_client(), key, default, user)
    }

    fn register(&self, uri: &ContentUri, user: i32) -> Result<(), CallbackFailure> {
        self.resolver.register_content_observer_for_user(uri, false, self.observer().clone(), user)
            .map_err(Error::into_callback_failure)
    }

    fn settings_changed(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        if change.user_id != self.users.user_id()? { return Ok(()); }
        for uri in change.uris {
            let key = self.state().settings.iter().find(|entry| entry.uri == uri)
                .map(|entry| entry.key);
            if let Some(key) = key { self.reload(key)?; }
        }
        Ok(())
    }

    fn reload(&self, key: &str) -> Result<(), CallbackFailure> {
        let (user, listeners) = {
            let state = self.state();
            let Some(setting) = state.settings.iter().find(|entry| entry.key == key)
                else { return Ok(()) };
            (state.user, setting.listeners.clone())
        };
        let value = self.read(key, user)?;
        for listener in listeners { listener(value.as_deref())?; }
        Ok(())
    }

    fn change_user(&self, user: i32) -> Result<(), CallbackFailure> {
        let keys = {
            let mut state = self.state();
            state.user = user;
            state.settings.iter().map(|entry| entry.key).collect::<Vec<_>>()
        };
        for key in keys { self.reload(key)?; }
        let uris: Vec<_> = self.state().settings.iter().map(|entry| entry.uri.clone()).collect();
        if !uris.is_empty() {
            self.resolver.unregister_content_observer(self.observer())
                .map_err(Error::into_callback_failure)?;
            for uri in &uris { self.register(uri, user)?; }
        }
        Ok(())
    }
}

impl Drop for TunerService {
    fn drop(&mut self) {
        if let Some(callback) = self.user_callback.get() {
            self.users.remove_callback(callback);
        }
        if let Some(observer) = self.observer.get() {
            if let Err(error) = self.resolver.unregister_content_observer(observer) {
                native_log_output::warning(native_log_output::MAIN, "TunerService",
                    &format!("Could not unregister Secure settings observer: {error}"));
            }
        }
    }
}
