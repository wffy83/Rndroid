// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockSettingsService's observer of Settings.Global.DEVICE_PROVISIONED.
use super::LockSettingsService;
use crate::locksettings_storage::LockSettingsReadyError as Error;
use native_framework::native_content_settings_client::NativeLockSettingsSettingsClient;
use native_framework::native_context_sdk::{ContentUri, Context, NativeContentObserverTransport};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_log_output::{self, SYSTEM};
use std::sync::{Arc, Mutex};

const URI: &str = "content://settings/global/device_provisioned";
const TAG: &str = "LockSettingsService";

#[derive(Default)]
pub(super) struct DeviceProvisionedObserver {
    state: Mutex<Registration>,
}

#[derive(Default)]
struct Registration {
    observer: Option<Arc<NativeContentObserverTransport>>,
    registered: bool,
}

impl DeviceProvisionedObserver {
    pub(super) fn on_system_ready(
        &self,
        owner: &Arc<LockSettingsService>,
        settings: &NativeLockSettingsSettingsClient,
    ) -> Result<(), Error> {
        if native_framework::native_lock_pattern_utils::frp_credential_enabled(owner.context())
            .map_err(Error::Resources)?
        {
            self.update_registration(owner, settings)
        } else if !settings.device_provisioned().map_err(Error::Settings)? {
            native_log_output::info(SYSTEM, TAG,
                "FRP credential disabled, reporting device setup complete to Gatekeeper immediately");
            owner.report_device_setup_complete()
        } else {
            Ok(())
        }
    }

    fn update_registration(
        &self,
        owner: &Arc<LockSettingsService>,
        settings: &NativeLockSettingsSettingsClient,
    ) -> Result<(), Error> {
        let register = !settings.device_provisioned().map_err(Error::Settings)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.registered == register {
            return Ok(());
        }
        let context = owner.context().for_application_attach();
        let resolver = Context::from_borrowed(&context)
            .content_resolver()
            .map_err(|error| Error::Original(error.into_callback_failure()))?;
        if register {
            let uri = ContentUri::parse(URI)
                .map_err(|error| Error::Original(error.into_callback_failure()))?;
            if state.observer.is_none() {
                let owner = Arc::downgrade(owner);
                let settings = settings.clone();
                let observed_uri = uri.clone();
                state.observer = Some(
                    NativeContentObserverTransport::new_fallible_direct_original(Arc::new(
                        move |change| {
                            if let Some(owner) = owner.upgrade() {
                                for uri in change.uris {
                                    if uri == observed_uri {
                                        owner
                                            .on_device_provisioned_changed(&settings)
                                            .map_err(callback_error)?;
                                    }
                                }
                            }
                            Ok(())
                        },
                    ))
                    .map_err(|error| Error::Original(error.into_callback_failure()))?,
                );
            }
            resolver
                .register_content_observer(
                    &uri,
                    false,
                    Arc::clone(
                        state
                            .observer
                            .as_ref()
                            .expect("constructed ContentObserver"),
                    ),
                )
                .map_err(|error| Error::Original(error.into_callback_failure()))?;
        } else {
            resolver
                .unregister_content_observer(
                    state.observer.as_ref().expect("registered ContentObserver"),
                )
                .map_err(|error| Error::Original(error.into_callback_failure()))?;
        }
        state.registered = register;
        Ok(())
    }
}

impl LockSettingsService {
    fn on_device_provisioned_changed(
        self: &Arc<Self>,
        settings: &NativeLockSettingsSettingsClient,
    ) -> Result<(), Error> {
        self._provisioned_observer
            .update_registration(self, settings)?;
        if settings.device_provisioned().map_err(Error::Settings)? {
            native_log_output::info(
                SYSTEM,
                TAG,
                "Reporting device setup complete to IGateKeeperService",
            );
            self.report_device_setup_complete()?;
            // SystemServer only starts the PersistentDataBlock authority on products with
            // a configured partition. LockSettingsStorage has no FRP handle to clear there.
            let partition = native_framework::native_system_properties::get("ro.frp.pst")
                .map_err(|error| Error::Original(CallbackFailure::new(error)))?;
            if !partition.is_empty() {
                return Err(Error::Pending(
                    "LockSettingsStorage FRP persistent data block",
                ));
            }
        }
        Ok(())
    }
}

fn callback_error(error: Error) -> CallbackFailure {
    match error {
        Error::Original(error) => error,
        error => CallbackFailure::new(std::io::Error::other(format!(
            "LockSettings DeviceProvisionedObserver: {error:?}"
        ))),
    }
}
