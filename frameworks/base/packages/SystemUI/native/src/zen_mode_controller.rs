// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The ZenModeControllerImpl settings and callback paths used by KeyguardSliceProvider.

use crate::keyguard_slice_provider::{ZenCallback, ZenMode};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    ContentObserverChange, ContentResolver, ContentUri, Context, Error,
    NativeContentObserverTransport, NotificationManager, ZenModeConfig,
};
use native_handler_runtime::{CallbackFailure, Handler};
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    sync::{atomic::{AtomicI32, Ordering}, Arc, Mutex, PoisonError},
};

const ZEN_MODE: &str = "zen_mode";
const CONFIG_ETAG: &str = "zen_mode_config_etag";

pub(crate) struct ZenModeController {
    resolver: ContentResolver,
    manager: NotificationManager,
    mode: AtomicI32,
    config: Mutex<Option<ZenModeConfig>>,
    callbacks: ReentrantMutex<RefCell<Vec<Arc<dyn ZenCallback>>>>,
    observers: Mutex<Vec<Arc<NativeContentObserverTransport>>>,
}

impl ZenModeController {
    pub(crate) fn new(
        application: InwardApplicationContext,
        resolver: ContentResolver,
        handler: Handler,
        starting_user: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = application.rooted()?;
        let context = Context::from_borrowed(root.as_abi());
        let manager = context.notification_manager()
            .map_err(Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mode = Self::read_mode(&resolver)?;
        let controller = Arc::new(Self {
            resolver,
            manager,
            mode: AtomicI32::new(mode),
            config: Mutex::new(None),
            callbacks: ReentrantMutex::new(RefCell::new(Vec::new())),
            observers: Mutex::new(Vec::with_capacity(2)),
        });
        controller.observe(&application, &handler, starting_user, ZEN_MODE,
            Self::refresh_mode)?;
        controller.observe(&application, &handler, starting_user, CONFIG_ETAG,
            Self::refresh_config)?;
        controller.refresh_config()?;
        Ok(controller)
    }

    fn observe(
        self: &Arc<Self>,
        application: &InwardApplicationContext,
        handler: &Handler,
        user: i32,
        setting: &str,
        refresh: fn(&Self) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let uri = ContentUri::from_uri(&native_settings_app_sdk::global_uri_for(setting))
            .map_err(Error::into_callback_failure)?;
        let weak = Arc::downgrade(self);
        let source = application.source_binding().clone();
        let callback_source = source.clone();
        let acquire = Arc::new(move || {
            let live = callback_source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let controller = weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let deliver: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> =
                Arc::new(move |_| {
                    let _source = &live;
                    refresh(&controller)
                });
            Ok(deliver)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            handler.create_handler(false, false), acquire, source.reference(),
        ).map_err(Error::into_callback_failure)?;
        self.resolver.register_content_observer_for_user(&uri, false, observer.clone(), user)
            .map_err(Error::into_callback_failure)?;
        self.observers.lock().unwrap_or_else(PoisonError::into_inner).push(observer);
        Ok(())
    }

    fn read_mode(resolver: &ContentResolver) -> Result<i32, CallbackFailure> {
        native_settings_app_sdk::global_int(&resolver.resolver_client(), ZEN_MODE, 0)
    }

    fn refresh_mode(&self) -> Result<(), CallbackFailure> {
        // The original observer delivers even when a second notification reads the same mode.
        self.mode.store(Self::read_mode(&self.resolver)?, Ordering::Release);
        self.notify_slice_callbacks()
    }

    fn refresh_config(&self) -> Result<(), CallbackFailure> {
        let config = self.manager.zen_mode_config()?;
        {
            let mut current = self.config.lock().unwrap_or_else(PoisonError::into_inner);
            if *current == config { return Ok(()); }
            *current = config;
        }
        self.notify_slice_callbacks()
    }

    fn notify_slice_callbacks(&self) -> Result<(), CallbackFailure> {
        let callbacks = self.callbacks.lock();
        let count = callbacks.borrow().len();
        for index in (0..count).rev() {
            let callback = callbacks.borrow().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            callback.on_zen_or_config_changed()?;
        }
        Ok(())
    }
}

impl ZenMode for ZenModeController {
    fn get_zen(&self) -> i32 {
        self.mode.load(Ordering::Acquire)
    }

    fn add_callback(&self, callback: Arc<dyn ZenCallback>) {
        self.callbacks.lock().borrow_mut().push(callback);
    }

    fn remove_callback(&self, callback: &Arc<dyn ZenCallback>) {
        let callbacks = self.callbacks.lock();
        let position = callbacks.borrow().iter().position(|entry| Arc::ptr_eq(entry, callback));
        if let Some(position) = position { callbacks.borrow_mut().remove(position); }
    }
}

impl Drop for ZenModeController {
    fn drop(&mut self) {
        for observer in self.observers.get_mut().unwrap_or_else(PoisonError::into_inner).drain(..) {
            if let Err(error) = self.resolver.unregister_content_observer(&observer) {
                native_log_output::warning(native_log_output::MAIN, "ZenModeController",
                    &format!("Could not unregister setting observer: {error}"));
            }
        }
    }
}
