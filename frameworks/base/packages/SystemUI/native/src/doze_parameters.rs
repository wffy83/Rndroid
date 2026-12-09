// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DozeParameters' always-on state, read by the original KeyguardSliceProvider.
use crate::{
    battery_controller::BatteryController,
    concurrency::executor_impl::ExecutorImpl,
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback, UserTrackerImpl}},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    AmbientDisplayConfiguration, ContentObserverChange, ContentResolver, ContentUri, Context, Error,
    NativeContentObserverTransport,
};
use native_handler_runtime::{CallbackFailure, Handler};
use native_throwable_sdk::null_pointer_failure;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    Arc, OnceLock, Weak,
};

const SETTINGS: [&str; 2] = ["doze_always_on", "accessibility_display_inversion_enabled"];

pub(crate) struct DozeParameters {
    ambient: AmbientDisplayConfiguration,
    battery: Arc<BatteryController>,
    resolver: ContentResolver,
    users: Arc<UserTrackerImpl>,
    uris: [ContentUri; 2],
    current_user: AtomicI32,
    doze_always_on: AtomicBool,
    observer: OnceLock<Arc<NativeContentObserverTransport>>,
    user_callback: OnceLock<Arc<dyn Callback>>,
}

struct UserChanged(Weak<DozeParameters>);

impl Callback for UserChanged {
    fn on_user_changed(&self, user: i32, _: &Context) -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()) };
        owner.rebind(user)
    }
}

impl DozeParameters {
    pub(crate) fn new(
        application: InwardApplicationContext,
        handler: Handler,
        battery: Arc<BatteryController>,
        users: Arc<UserTrackerImpl>,
        resolver: ContentResolver,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = application.rooted()?;
        let context = Context::from_borrowed(root.as_abi());
        let ambient = AmbientDisplayConfiguration::new(&context)?;
        let uri = |name| ContentUri::from_uri(&native_settings_app_sdk::secure_uri_for(name))
            .map_err(Error::into_callback_failure);
        let uris = [uri(SETTINGS[0])?, uri(SETTINGS[1])?];
        let current_user = users.user_id()?;
        let owner = Arc::new(Self {
            ambient,
            battery,
            resolver,
            users,
            uris,
            current_user: AtomicI32::new(current_user),
            doze_always_on: AtomicBool::new(false),
            observer: OnceLock::new(),
            user_callback: OnceLock::new(),
        });
        let source = application.source_binding().clone();
        let callback_source = source.clone();
        let weak = Arc::downgrade(&owner);
        let factory = Arc::new(move || {
            let live = callback_source.rooted_shared().ok_or_else(null_pointer_failure)?;
            let owner = weak.upgrade().ok_or_else(null_pointer_failure)?;
            let deliver: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> =
                Arc::new(move |change| {
                    let _source = &live;
                    owner.on_settings_changed(change)
                });
            Ok(deliver)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            handler.create_handler(false, false), factory, source.reference(),
        ).map_err(Error::into_callback_failure)?;
        assert!(owner.observer.set(observer).is_ok());
        let callback: Arc<dyn Callback> = Arc::new(UserChanged(Arc::downgrade(&owner)));
        owner.users.add_callback(&callback, ExecutorImpl::new(&handler.queue(), source));
        assert!(owner.user_callback.set(callback).is_ok());
        owner.register(current_user)?;
        owner.refresh(current_user)?;
        Ok(owner)
    }

    fn register(&self, user: i32) -> Result<(), CallbackFailure> {
        let observer = self.observer.get().expect("Doze settings observer");
        for uri in &self.uris {
            self.resolver.register_content_observer_for_user(uri, false, observer.clone(), user)
                .map_err(Error::into_callback_failure)?;
        }
        Ok(())
    }

    fn refresh(&self, user: i32) -> Result<(), CallbackFailure> {
        let enabled = self.ambient.always_on_enabled(user)?;
        self.doze_always_on.store(enabled, Ordering::Release);
        Ok(())
    }

    fn on_settings_changed(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        let user = self.current_user.load(Ordering::Acquire);
        if change.user_id == user && change.uris.iter().any(|uri| self.uris.contains(uri)) {
            self.refresh(user)?;
        }
        Ok(())
    }

    fn rebind(&self, user: i32) -> Result<(), CallbackFailure> {
        let observer = self.observer.get().expect("Doze settings observer");
        self.resolver.unregister_content_observer(observer).map_err(Error::into_callback_failure)?;
        self.current_user.store(user, Ordering::Release);
        self.register(user)?;
        self.refresh(user)
    }

    /// Original DozeParameters.getAlwaysOn on the same battery policy and current-user state.
    pub(crate) fn always_on(&self) -> bool {
        self.doze_always_on.load(Ordering::Acquire) && !self.battery.is_aod_power_save()
    }
}

impl Drop for DozeParameters {
    fn drop(&mut self) {
        if let Some(callback) = self.user_callback.get() {
            self.users.remove_callback(callback);
        }
        if let Some(observer) = self.observer.get() {
            if let Err(error) = self.resolver.unregister_content_observer(observer) {
                native_log_output::warning(native_log_output::MAIN, "DozeParameters",
                    &format!("Could not unregister AOD settings observer: {error}"));
            }
        }
    }
}
