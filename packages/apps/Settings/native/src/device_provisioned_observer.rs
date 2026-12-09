// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SettingsApplication inner observer: null Handler, default-user registration,
//! exact URI equality, unregister first, then a new APP rules controller.
use native_application_client::Application;
use native_context_sdk::{ContentObserverChange, ContentResolver, ContentUri, NativeContentObserverTransport};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

struct ObserverState {
    application: Application,
    uri: Mutex<Option<(native_uri_client::Uri, ContentUri)>>,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
}
pub fn register(application: Application, source: &native_application_abi::Reference)
    -> Result<(), CallbackFailure> {
    let state = Arc::new(ObserverState { application, uri: Mutex::new(None), observer: Mutex::new(None) });
    let inward = Arc::downgrade(&state);
    // Only the external native Binder/accepted callback promotes this same subclass. The
    // resident factory has an inward weak edge; there is no state -> observer -> state cycle.
    let observer = NativeContentObserverTransport::new_fallible_direct_rooted(Arc::new(move || {
        let state = inward.upgrade().ok_or_else(|| crate::feature_factory::protocol_failure(
            "NativeBoundary: Settings observer publication lost its original subclass".into()))?;
        Ok(Arc::new(move |change| state.changed(change)))
    }), source).map_err(native_context_sdk::Error::into_callback_failure)?;
    *state.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer.clone());
    // Java field initialization follows super(null), before registerContentObserver.
    let uri = native_settings_app_sdk::user_setup_complete_uri();
    let projected = ContentUri::from_uri(&uri).map_err(native_context_sdk::Error::into_callback_failure)?;
    *state.uri.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((uri, projected.clone()));
    let resolver = state.application.content_resolver()?;
    ContentResolver::from_sdk_reference(&resolver).register_content_observer(&projected, false, observer)
        .map_err(native_context_sdk::Error::into_callback_failure)
    // No RAII unregister: the real ContentService Binder roots the callback after return.
}
impl ObserverState {
    fn changed(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        // ContentObserver's collection overload invokes the actual three-argument override
        // for each URI; it does not merge duplicate notifications or test the setup value.
        let expected = self.uri.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("original field initialized before publication").1.clone();
        for uri in change.uris {
            if uri != expected { continue; }
            let observer = self.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("same original observer").clone();
            let resolver = self.application.content_resolver()?;
            ContentResolver::from_sdk_reference(&resolver).unregister_content_observer(&observer)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            crate::embedding_rules::RulesController::new(self.application.clone())?.init_rules()?;
        }
        Ok(())
    }
}
