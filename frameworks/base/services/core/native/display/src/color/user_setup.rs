// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ColorDisplayService.onUserChanged and its USER_SETUP_COMPLETE ContentObserver.
use super::*;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentError, ContentObserverChange,
    ContentObserverServiceEndpoint, ContentObserverTransport, ContentUri,
    NativeContentObserverTransport, NativeContentResolver};
use native_framework::native_handler_runtime::HandlerExecutor;

pub(super) struct UserSetupObserver {
    owner: Arc<ColorDisplayService>,
    resolver: NativeContentResolver,
    // The adapter owns this observer's Binder identity, not another ContentService authority.
    // Retain that exact endpoint for unregister; a fresh adapter has a different wire registry.
    service: Mutex<Option<Arc<dyn ContentObserverServiceEndpoint>>>,
    // ContentObserver.releaseContentObserver clears its transport before calling ContentService.
    // A subsequent unregister is a no-op, including after an earlier service call threw.
    transport: Mutex<Option<Arc<dyn ContentObserverTransport>>>,
}

impl UserSetupObserver {
    fn new(owner: Arc<ColorDisplayService>, resolver: NativeContentResolver) -> Result<Arc<Self>> {
        let observer = Arc::new(Self { owner, resolver, service: Mutex::new(None),
            transport: Mutex::new(None) });
        let callback = observer.clone();
        let transport = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&observer.owner.handler),
            Arc::new(move |change: ContentObserverChange| {
                // ContentObserver's collection overload invokes onChange once per URI; the
                // original anonymous observer ignores URI/selfChange and reads current user.
                for _uri in change.uris {
                    callback.on_change().map_err(callback_failure)?;
                }
                Ok(())
            }))?;
        *lock(&observer.transport) = Some(transport);
        Ok(observer)
    }

    fn register(&self, user: i32) -> Result<()> {
        // user_setup_complete is a Secure key, not one of Secure's MOVED_TO_GLOBAL names.
        let uri = ContentUri::parse("content://settings/secure/user_setup_complete")?;
        let target_sdk = self.owner.context.application_target_sdk()?;
        let service = native_framework::native_content_adapter::framework_content_service()?;
        *lock(&self.service) = Some(service.clone());
        let transport = lock(&self.transport).as_ref().expect("new observer transport").clone();
        // Do not roll back the already assigned owner field on failure. Shared Content owns
        // registration outcome/error policy; no RAII unregister belongs to this original
        // owner-retained ContentObserver.
        let _ = self.resolver.register_retained_content_observer(
            &service, &uri, false, transport, user, target_sdk)?;
        Ok(())
    }

    fn unregister(&self, resolver: &NativeContentResolver) -> Result<()> {
        let transport = lock(&self.transport).take();
        if let Some(transport) = transport {
            let service = lock(&self.service).clone();
            if let Some(service) = service {
                resolver.unregister_retained_content_observer(&service, &transport)?;
            } else {
                // The original getContentService failed before getContentObserver exported a
                // Binder. Release the unexported Native callback, with no spurious IPC.
                transport.release();
            }
        }
        Ok(())
    }

    fn on_change(&self) -> Result<()> {
        let user = lock(&self.owner.state).current_user;
        if self.owner.is_user_setup_completed(user)? {
            self.unregister(&self.resolver)?;
            // Java clears the service field, not an identity-conditional replacement. An old
            // already-posted observer therefore still uses its own transport and live user.
            let previous = lock(&self.owner.state).user_setup_observer.take();
            drop(previous);
            if lock(&self.owner.state).boot_completed {
                return Err(failure("Unfinished Android path", "ColorDisplay Settings/tint setup is not paired"));
            }
        }
        Ok(())
    }
}

impl ColorDisplayService {
    fn is_user_setup_completed(&self, user: i32) -> Result<bool> {
        Ok(self.settings.secure_for_user("user_setup_complete", 0, user)? == 1)
    }

    pub(super) fn user_changed(self: &Arc<Self>, user: i32) -> Result<()> {
        if self.defer_user_tint_for_core_recovery("MSG_USER_CHANGED", user) { return Ok(()); }
        let resolver = self.context.content_resolver()?;
        if lock(&self.state).current_user != USER_NULL {
            let previous = lock(&self.state).user_setup_observer.clone();
            if let Some(observer) = previous {
                observer.unregister(&resolver)?;
                let previous = lock(&self.state).user_setup_observer.take();
                drop(previous);
            } else if lock(&self.state).boot_completed {
                return Err(failure("Unfinished Android path", "ColorDisplay tint teardown is not paired"));
            }
        }
        lock(&self.state).current_user = user;
        if user != USER_NULL {
            if !self.is_user_setup_completed(user)? {
                let observer = UserSetupObserver::new(self.clone(), resolver)?;
                let previous = lock(&self.state).user_setup_observer.replace(observer.clone());
                drop(previous);
                observer.register(user)?;
            } else if lock(&self.state).boot_completed {
                return Err(failure("Unfinished Android path", "ColorDisplay Settings/tint setup is not paired"));
            }
        }
        Ok(())
    }
}

pub(super) fn callback_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    let error = match error.downcast::<CallbackFailure>() {
        Ok(failure) => return *failure,
        Err(error) => error,
    };
    let error = match error.downcast::<binder::Status>() {
        Ok(status) => return native_framework::native_binder_death::failure::status_to_callback_failure(*status),
        Err(error) => error,
    };
    match error.downcast::<ContentError>() {
        Ok(error) => error.into_callback_failure(),
        Err(error) => CallbackFailure::from_boxed(error),
    }
}
