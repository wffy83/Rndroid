// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original `android.debug.IAdbManager` publication boundary.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::Inner;
use android_debug_aidl::aidl::android::debug::{
    FingerprintAndPairDevice::FingerprintAndPairDevice,
    IAdbCallback::IAdbCallback,
    IAdbManager::{BnAdbManager, IAdbManager},
};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_binder_process::BinderTransactionContext;
use std::sync::Arc;

const MANAGE_DEBUGGING: &str = "android.permission.MANAGE_DEBUGGING";
const FEATURE_WIFI: &str = "android.hardware.wifi";
const FEATURE_ETHERNET: &str = "android.hardware.ethernet";
const FEATURE_CAMERA_ANY: &str = "android.hardware.camera.any";

pub(super) fn new_binder(inner: Arc<Inner>) -> Strong<dyn IAdbManager> {
    BnAdbManager::new_binder(AdbBinder { inner }, BinderFeatures::default())
}

struct AdbBinder {
    inner: Arc<Inner>,
}

impl AdbBinder {
    fn enforce_calling_or_self(&self) -> binder::Result<()> {
        self.inner
            .context
            .enforce_calling_or_self_permission(MANAGE_DEBUGGING, None)
    }

    fn enforce_calling(&self) -> binder::Result<()> {
        let caller = BinderTransactionContext::capture();
        if caller.calling_pid() == unsafe { libc::getpid() } {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some("Permission Denial: checkCallingPermission called from same process"),
            ));
        }
        let granted = self.inner.context.check_permission(
            Some(MANAGE_DEBUGGING),
            caller.calling_pid(),
            caller.calling_uid() as i32,
        )?;
        if granted == 0 {
            Ok(())
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some("AdbService: requires android.permission.MANAGE_DEBUGGING"),
            ))
        }
    }

    fn unsupported(&self, method: &str) -> Status {
        Status::new_exception_str(
            ExceptionCode::UNSUPPORTED_OPERATION,
            Some(&format!(
                "IAdbManager.{method} wireless branch is not in the admitted USB path"
            )),
        )
    }

    fn check_not_empty(value: &str, name: &str) -> binder::Result<()> {
        if value.is_empty() {
            Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("{name} must not be empty")),
            ))
        } else {
            Ok(())
        }
    }

    fn has_feature(&self, name: &str) -> binder::Result<bool> {
        let package_manager = self.inner.context.package_manager()?.ok_or_else(|| {
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("PackageManager is null"))
        })?;
        package_manager.has_system_feature(Some(name), 0)
    }

    fn wifi_supported(&self) -> binder::Result<bool> {
        Ok(self.has_feature(FEATURE_WIFI)? || self.has_feature(FEATURE_ETHERNET)?)
    }
}

impl Interface for AdbBinder {}

impl IAdbManager for AdbBinder {
    fn r#allowDebugging(&self, always_allow: bool, public_key: &str) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Self::check_not_empty(public_key, "publicKey")?;
        let _ = self
            .inner
            .debugging
            .allow_debugging(always_allow, public_key.to_owned());
        Ok(())
    }

    fn r#denyDebugging(&self) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        let _ = self.inner.debugging.deny_debugging();
        Ok(())
    }

    fn r#clearDebuggingKeys(&self) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        let _ = self.inner.debugging.clear_debugging_keys();
        Ok(())
    }

    fn r#allowWirelessDebugging(&self, _always_allow: bool, bssid: &str) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Self::check_not_empty(bssid, "bssid")?;
        Err(self.unsupported("allowWirelessDebugging"))
    }

    fn r#denyWirelessDebugging(&self) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Err(self.unsupported("denyWirelessDebugging"))
    }

    fn r#getPairedDevices(&self) -> binder::Result<Vec<FingerprintAndPairDevice>> {
        self.enforce_calling_or_self()?;
        Err(self.unsupported("getPairedDevices"))
    }

    fn r#unpairDevice(&self, fingerprint: &str) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Self::check_not_empty(fingerprint, "fingerprint")?;
        Err(self.unsupported("unpairDevice"))
    }

    fn r#enablePairingByPairingCode(&self) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Err(self.unsupported("enablePairingByPairingCode"))
    }

    fn r#enablePairingByQrCode(&self, service_name: &str, password: &str) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Self::check_not_empty(service_name, "serviceName")?;
        Self::check_not_empty(password, "password")?;
        Err(self.unsupported("enablePairingByQrCode"))
    }

    fn r#getAdbWirelessPort(&self) -> binder::Result<i32> {
        self.enforce_calling_or_self()?;
        // The current USB-only state has never started a TLS port poller.
        Ok(-1)
    }

    fn r#disablePairing(&self) -> binder::Result<()> {
        self.enforce_calling_or_self()?;
        Err(self.unsupported("disablePairing"))
    }

    fn r#isAdbWifiSupported(&self) -> binder::Result<bool> {
        self.enforce_calling()?;
        self.wifi_supported()
    }

    fn r#isAdbWifiQrSupported(&self) -> binder::Result<bool> {
        self.enforce_calling()?;
        // The Java method calls isAdbWifiSupported(), including its second permission check.
        self.enforce_calling()?;
        Ok(self.wifi_supported()? && self.has_feature(FEATURE_CAMERA_ANY)?)
    }

    fn r#registerCallback(&self, callback: &Strong<dyn IAdbCallback>) -> binder::Result<()> {
        self.inner.callbacks.register(callback.as_binder());
        Ok(())
    }

    fn r#unregisterCallback(&self, callback: &Strong<dyn IAdbCallback>) -> binder::Result<()> {
        self.inner.callbacks.unregister(&callback.as_binder());
        Ok(())
    }
}
