// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS.updateActivityUsageStats: original nullable fields and receiver ordering.
//! ATMS supplies its own mH dispatch. This module adds no Handler, thread or service registry.
use native_framework::native_activity_manager_internal_client::ActivityUsageId;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::ComponentName;
use native_framework::native_binder_death::object_identity_hash_code;
use crate::native_usage_stats_internal_client::UsageStatsInternal;
use binder::SpIBinder;
use std::sync::{Arc, Mutex};

/// Same original ContentCaptureManagerInternal reference supplied at AMS's setter.
pub trait ContentCaptureActivityEvents: Send + Sync {
    /// Original getOptionsForPackage of this same ContentCaptureManagerInternal owner.
    fn options_for_package(&self, user: i32, package: &str)
        -> Result<Option<Arc<native_framework::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure>;
    /// Delegates to the original owner, with the actual shareable ActivityId/token.
    fn notify_activity_event(&self, user: i32, component: &ComponentName, event: i32,
        activity_id: &ActivityUsageId) -> Result<(), CallbackFailure>;
}

/// Original AMI.VoiceInteractionManagerProvider object, not a generic reverse port.
pub trait VoiceActivityEvents: Send + Sync {
    /// Receives the original app token, distinct from ActivityId's shareable token.
    fn notify_activity_destroyed(&self, token: &SpIBinder) -> Result<(), CallbackFailure>;
}

// Original fields start null. Missing normal startup owners and explicit diagnostic
// deferrals are reported at their startup slots, never as callback readiness failures.
enum Provider<T: ?Sized> {
    Original(Option<Arc<T>>),
    CoreDiagnosticDeferred,
}
impl<T: ?Sized> Clone for Provider<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Original(provider) => Self::Original(provider.clone()),
            Self::CoreDiagnosticDeferred => Self::CoreDiagnosticDeferred,
        }
    }
}
pub(crate) struct Providers {
    content_capture: Mutex<Provider<dyn ContentCaptureActivityEvents>>,
    voice: Mutex<Provider<dyn VoiceActivityEvents>>,
}
impl Providers {
    pub(crate) fn bind_options(&self, application_uid: u32, user: i32, package: &str)
        -> Result<Option<Arc<native_framework::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        // AMS.java4686: the ApplicationInfo UID gate precedes even the nullable local lookup.
        if application_uid % 100_000 < 10_000 { return Ok(None); }
        let provider = self.content_capture.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match provider {
            Provider::Original(None) => Ok(None),
            Provider::Original(Some(provider)) => provider.options_for_package(user, package),
            Provider::CoreDiagnosticDeferred => Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ContentCaptureOptions query belongs to the explicitly deferred ContentCapture owner"))),
        }
    }
    pub(crate) fn new() -> Self {
        Self { content_capture: Mutex::new(Provider::Original(None)),
            voice: Mutex::new(Provider::Original(None)) }
    }
    pub(crate) fn set_content_capture(&self, provider: Option<Arc<dyn ContentCaptureActivityEvents>>) {
        let old = std::mem::replace(&mut *self.content_capture.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), Provider::Original(provider));
        drop(old);
    }
    pub(crate) fn set_voice(&self, provider: Option<Arc<dyn VoiceActivityEvents>>) {
        let old = std::mem::replace(&mut *self.voice.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), Provider::Original(provider));
        drop(old);
    }
    pub(crate) fn defer_content_capture_for_core_diagnostic(&self) {
        let old = std::mem::replace(&mut *self.content_capture.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), Provider::CoreDiagnosticDeferred);
        drop(old);
    }
    pub(crate) fn defer_voice_for_core_diagnostic(&self) {
        let old = std::mem::replace(&mut *self.voice.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), Provider::CoreDiagnosticDeferred);
        drop(old);
    }
}

/// References to the original AMS fields, not copies of their current values.
#[derive(Clone)]
pub struct ActivityUsageReference {
    usage: Arc<Mutex<Option<UsageStatsInternal>>>,
    providers: Arc<Providers>,
}
impl ActivityUsageReference {
    /// Reads the same AMS/LocalServices instance at attachApplication's actual UID gate.
    pub fn content_capture_options_for_bind(&self, application_uid: u32, user: i32, package: &str)
        -> Result<Option<Arc<native_framework::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        self.providers.bind_options(application_uid, user, package)
    }
    pub(crate) fn new(usage: Arc<Mutex<Option<UsageStatsInternal>>>,
        providers: Arc<Providers>) -> Self { Self { usage, providers } }

    /// Original AMS mUsageStatsService read. It retains the same setter slot and
    /// actual LocalService rather than resolving a second owner from a registry.
    pub fn current_usage_stats_service(&self) -> Option<UsageStatsInternal> {
        self.usage.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Original Usage -> optional component-used -> ContentCapture -> destroyed Voice order.
    /// No Binder identity clear or additional AMS monitor belongs to this receiver.
    pub fn update(&self, component: &ComponentName, user: i32, event: i32,
        app_token: &SpIBinder, task_root: Option<&ComponentName>, activity_id: &ActivityUsageId)
        -> Result<(), CallbackFailure> {
        let usage = self.usage.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(usage) = usage {
            usage.report_activity_event(component, user, event,
                object_identity_hash_code(app_token), task_root)?;
            if event == 1 {
                // Original overload has a String error boundary. It is not used for the
                // DESTROYED callback; retain its existing limitation for RESUMED explicitly.
                usage.report_event(component.package_name(), user, 31)
                    .map_err(|message| CallbackFailure::new(UsagePackageReportFailure(message)))?;
            }
        }
        if event == 1 || event == 2 || event == 23 || event == 24 {
            let content_capture = self.providers.content_capture.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match content_capture {
                Provider::Original(Some(service)) =>
                    service.notify_activity_event(user, component, event, activity_id)?,
                Provider::Original(None) | Provider::CoreDiagnosticDeferred => {}
            }
        }
        if event == 24 {
            let voice = self.providers.voice.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match voice {
                Provider::Original(Some(provider)) => provider.notify_activity_destroyed(app_token)?,
                Provider::Original(None) | Provider::CoreDiagnosticDeferred => {}
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
struct UsagePackageReportFailure(String);
impl std::fmt::Display for UsagePackageReportFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for UsagePackageReportFailure {}
