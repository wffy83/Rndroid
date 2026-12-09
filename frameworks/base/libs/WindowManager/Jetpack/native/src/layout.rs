// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OEM WindowLayoutComponentImpl constructor and its registered lifecycle observer.
use crate::{data_producer::Consumer, folding::{CommonFoldingFeature, DeviceStateFoldingFeatureProducer},
    owner::boundary};
use native_framework::{native_activity::ActivityBaseReference, native_application_abi::{ActivityEvent, Reference},
    native_activity_task_manager_framework::window_organizer::{TaskFragmentOrganizer, TaskFragmentOrganizerCallback},
    native_application::{register_activity_lifecycle_callbacks, ActivityLifecycleCallback},
    native_application_client::Application, native_handler_runtime::CallbackFailure,
    native_monitor_client::Monitor, native_throwable_sdk};
use std::sync::{Arc, Mutex};

pub(crate) struct WindowLayoutComponent {
    monitor: Monitor,
    folding: Arc<DeviceStateFoldingFeatureProducer>,
    last_features: Mutex<Vec<CommonFoldingFeature>>,
    // Actual listener collection starts empty. The current SDK embedding constructor
    // does not register a WindowLayout listener; this is not guessed activity availability.
    listeners: Mutex<Vec<native_framework::native_application_abi::SharedReference>>,
    organizer: Mutex<Option<TaskFragmentOrganizer>>,
}
struct NotAllowedExecutor;
impl TaskFragmentOrganizerCallback for NotAllowedExecutor {
    fn on_transaction_ready(&self, _input: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), binder::StatusCode> {
        // The independent unregistered organizer has no transaction producer in this
        // constructor path. Never acknowledge a foreign nonempty transaction as applied.
        Err(binder::StatusCode::UNKNOWN_TRANSACTION)
    }
}
impl WindowLayoutComponent {
    pub(crate) fn new(application: &Application, folding: Arc<DeviceStateFoldingFeatureProducer>)
        -> Result<Arc<Self>, CallbackFailure> {
        // WindowExtensionsImpl constructs this original Framework object before calling
        // this constructor. It remains unregistered and stores the Not-allowed executor.
        let organizer = TaskFragmentOrganizer::new(Arc::new(NotAllowedExecutor));
        let owner = Arc::new(Self { monitor: Monitor::new(), folding, last_features: Mutex::new(Vec::new()),
            listeners: Mutex::new(Vec::new()), organizer: Mutex::new(None) });
        // Java constructor casts this exact virtual ApplicationContext result before
        // registering. It neither assumes the supplied Application equals that result
        // nor roots a replacement base Context.
        // The current real SettingsApplication does not override this inherited
        // ContextWrapper getter. Evaluate it on this very constructor argument,
        // not by looking up a second CURRENT Application during construction.
        let application_context = native_framework::native_application::application_context(application)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application_context = Application::from(application_context.application_reference());
        register_activity_lifecycle_callbacks(&application_context, owner.clone());
        let target = owner.clone();
        let callback: Arc<Consumer<Vec<CommonFoldingFeature>>> = Arc::new(move |features| target.on_features(features));
        owner.folding.add(callback)?;
        // Its field assignment follows the producer's possibly synchronous callback.
        *owner.organizer.lock().unwrap_or_else(|e| e.into_inner()) = Some(organizer);
        Ok(owner)
    }
    fn on_features(&self, features: &[CommonFoldingFeature]) -> Result<(), CallbackFailure> {
        let _lock = self.monitor.enter();
        *self.last_features.lock().unwrap_or_else(|e| e.into_inner()) = features.iter()
            .map(|feature| CommonFoldingFeature { kind: feature.kind, state: feature.state,
                bounds: feature.bounds }).collect();
        if !self.listeners.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return Err(boundary("WindowLayout registered UI listener conversion is outside constructor surface"));
        }
        Ok(())
    }
}
impl ActivityLifecycleCallback for WindowLayoutComponent {
    unsafe fn dispatch(&self, event: ActivityEvent, activity: &Reference, _state: Option<&mut Reference>)
        -> Result<(), CallbackFailure> {
        if !matches!(event, ActivityEvent::Created | ActivityEvent::ConfigurationChanged) { return Ok(()); }
        let _lock = self.monitor.enter();
        let activity = ActivityBaseReference::from_borrowed_activity_reference(activity)
            .ok_or_else(|| boundary("Window Activity reference is not issued by its original owner"))?;
        let token = activity.activity_token();
        // Original reads the token even when no listener exists. No raw Reference payload
        // is interpreted by the OEM; the Framework allocating owner validates its identity.
        let listening = self.listeners.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .any(|listener| token.as_ref().map_or(false, |_| listener.as_ptr() == activity.as_reference().as_ptr()));
        if listening { return Err(boundary("WindowLayout UI listener getData consumer is not admitted")); }
        Ok(())
    }
}
