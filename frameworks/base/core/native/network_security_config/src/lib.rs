// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.security.net.config.ApplicationConfig / NetworkSecurityConfigProvider owner.
//! No-XML configuration materializes original shared directory sources before cleartext reads.
//! XML, trust-manager/certificate decoding and trust-storage updates remain incomplete.
#![allow(missing_docs)]
pub mod certificate_source;
use certificate_source::DefaultConfig;
use crate::native_network_security_policy::{self, NetworkSecurityPolicy};
use once_cell::sync::Lazy;
use std::ffi::CString;
use std::sync::{Arc, Mutex};

/// Frozen ApplicationInfo inputs, including flags needed by the original config source.
/// Default is LoadedApk(ActivityThread)'s initially empty framework ApplicationInfo, NOT a
/// manifest default computed from targetSdk. Later installSystemApplicationInfo does not mutate it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ApplicationInfo {
    pub flags: u32,
    pub private_flags: u32,
    pub target_sdk: i32,
    pub config_resource: u32,
    pub instant_app: bool,
    pub process_name: Option<String>,
}

struct ApplicationConfig {
    info: ApplicationInfo,
    initialized: Mutex<Option<DefaultConfig>>,
}
impl ApplicationConfig {
    fn new(info: ApplicationInfo) -> Self { Self { info, initialized: Mutex::new(None) } }
    fn cleartext(&self) -> Result<bool, String> {
        let mut initialized = self.initialized.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(config) = initialized.as_ref() { return Ok(config.cleartext); }
        if self.info.config_resource != 0 {
            return Err(format!("XmlConfigSource resource {:#x} is not implemented",
                self.info.config_resource));
        }
        let config = DefaultConfig::new(&self.info).map_err(|cause| format!("DefaultConfigSource: {cause:?}"))?;
        let value = config.cleartext;
        *initialized = Some(config);
        Ok(value)
    }
    fn has_per_domain_configs(&self) -> Result<bool, String> {
        self.cleartext()?;
        // The successfully initialized no-XML DefaultConfigSource has a null domain set.
        Ok(false)
    }
}
static DEFAULT: Lazy<Mutex<Option<Arc<ApplicationConfig>>>> = Lazy::new(|| Mutex::new(None));

fn set_default(config: Arc<ApplicationConfig>) {
    let previous = DEFAULT.lock().unwrap_or_else(|e| e.into_inner()).replace(config);
    drop(previous);
}
impl NetworkSecurityPolicy for ApplicationConfig {
    fn cleartext_permitted(&self, _hostname: Option<&[u16]>) -> Result<bool, String> {
        self.cleartext()
    }

    fn certificate_transparency_required(&self, _hostname: Option<&[u16]>) -> Result<bool, String> {
        // ConfigNetworkSecurityPolicy does not initialize config in this query.
        Ok(false)
    }
}

impl ApplicationInfo {
    /// Installs the policy at the original application binding point.
    pub fn install(&self) {
        let config = Arc::new(ApplicationConfig::new(self.clone()));
        set_default(config.clone());
        // The policy keeps the original initial configuration. LoadedApk may
        // replace DEFAULT later while this policy lease remains valid.
        native_network_security_policy::set(config);
    }

    pub fn handle_new_application(&self) -> Result<(), String> {
        handle_new(self.clone())
    }
}

fn handle_new(info: ApplicationInfo) -> Result<(), String> {
    let mut config = Arc::new(ApplicationConfig::new(info));
    let previous = DEFAULT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(previous) = previous {
        if previous.cleartext()? != config.cleartext()? {
            let warning = CString::new(format!("{}: New config does not match the previously set config.",
                config.info.process_name.as_deref().unwrap_or("null")))
                .map_err(|_| "ApplicationInfo process name contains NUL".to_owned())?;
            extern "C" { fn __android_log_write(priority: i32,
                tag: *const std::os::raw::c_char, message: *const std::os::raw::c_char) -> i32; }
            unsafe { __android_log_write(5, b"nsconfig\0".as_ptr().cast(), warning.as_ptr()); }
            if previous.has_per_domain_configs()? || config.has_per_domain_configs()? {
                return Err("Found multiple conflicting per-domain rules".to_owned());
            }
            if previous.cleartext()? { config = previous; }
        }
    }
    set_default(config);
    Ok(())
}
