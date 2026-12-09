// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Activity's original lazy voice lifecycle notification over the existing Binder path.
//! This owns only Activity.mVoiceInteractionManagerService; it does not publish a service,
//! add a listener/worker, clear calling identity or implement another voice authority.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::ActivityBaseReference;
use native_handler_runtime::CallbackFailure;

pub(super) const START: i32 = 1;
pub(super) const RESUME: i32 = 2;
pub(super) const PAUSE: i32 = 3;
pub(super) const STOP: i32 = 4;

impl ActivityBaseReference {
    pub(super) fn notify_voice_activity_event(&self, event: i32) -> Result<(), CallbackFailure> {
        let cached = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .voice_interaction_manager_service.clone();
        let service = match cached {
            Some(service) => service,
            None => {
                // The original shared Framework ServiceManager has its own getService
                // RemoteException catch. This lookup is outside Activity's transact catch.
                let service = native_framework_service_manager::get_service("voiceinteraction")
                    .map_err(CallbackFailure::new)?;
                self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
                    .voice_interaction_manager_service = service.clone();
                let Some(service) = service else {
                    let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "Activity",
                        "notifyVoiceInteractionManagerServiceActivityEvent: Can not get VoiceInteractionManagerService");
                    return Ok(());
                };
                service
            }
        };
        // The original method passes mToken directly, not parent-delegating getActivityToken.
        let token = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).token.clone();
        // IVoiceInteractionManagerService.aidl has 48 declarations; this final, 48th
        // method is oneway (offset 47). APP and system-server are separate processes here.
        // No eager descriptor/class query is added by the old Java Stub.asInterface proxy.
        let descriptor = "com.android.internal.app.IVoiceInteractionManagerService"
            .to_utf16_vec();
        let result = native_binder_failure_sdk::transact_with_descriptor(&service, &descriptor,
            binder::binder_impl::FIRST_CALL_TRANSACTION + 47,
            binder::binder_impl::FLAG_ONEWAY, false, |mut parcel| {
                native_binder_failure_sdk::write_strong_binder(&mut parcel, token.as_ref())?;
                native_binder_death::proxy::write_int(&mut parcel, event)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            });
        match result {
            // Unversioned oneway AIDL ignores transact(false), with no reply/readException.
            Ok(_) => Ok(()),
            Err(error) if error.remote_exception => Ok(()),
            Err(error) => Err(error.failure),
        }
    }
}
