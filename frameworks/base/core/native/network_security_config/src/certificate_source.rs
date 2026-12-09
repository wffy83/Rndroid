// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemCertificateSource/UserCertificateSource directory initialization.
//! Certificate decoding and trust evaluation are lazy, separate consumers, not supplied here.
#[cfg(native_framework_libcore)]
use crate::native_environment_root;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::{FilePath, PathError, QueryError};
use native_environment_root::DirectoryError;
use crate::native_system_property_object_abi::native_system_get_property;
use crate::native_properties_abi::native_properties_value_release;
use once_cell::sync::Lazy;
use std::{ffi::CStr, sync::Arc};

/// Preserve the original failure payload until its configuration/source releases it.
#[derive(Debug)]
pub enum Failure {
    Path(PathError),
    Query(QueryError),
    Environment(DirectoryError),
    Getenv(crate::native_system_environment::Failure),
    Property(i32),
    NullPropertyReceiver,
    NullDirectoryListing,
}
// Query's completed policy payload is immutable and retained by its original owner. Moving
// this failure does not execute the policy callback or move a live filesystem operation.
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}

/// One original directory source; all configurations retain this same source instance.
pub struct CertificateSource {
    pub directory: FilePath,
    pub removed_directory: Option<FilePath>,
}

fn file(path: &str) -> Result<FilePath, Failure> {
    FilePath::new(Some(&path.to_utf16_vec())).map_err(Failure::Path)
}
fn child(parent: &FilePath, name: &str) -> Result<FilePath, Failure> {
    parent.child(Some(&name.to_utf16_vec())).map_err(Failure::Path)
}
fn system_certs_enabled() -> Result<Option<bool>, Failure> {
    let key: Vec<u16> = "system.certs.enabled".to_utf16_vec();
    let access = unsafe { native_system_get_property(key.as_ptr(), key.len()) };
    let result = if access.code != 0 { Err(Failure::Property(access.code)) }
        else if access.value.reference.is_null() { Ok(None) }
        else {
            let units = unsafe { std::slice::from_raw_parts(access.value.units, access.value.length) };
            Ok(Some(units == [116, 114, 117, 101]))
        };
    unsafe { native_properties_value_release(access.value); }
    result
}
fn system_directory() -> Result<FilePath, Failure> {
    // Keep the original two independently synchronized System.getProperty reads. A removed
    // second value throws at equals(), rather than silently selecting another trust store.
    if system_certs_enabled()?.is_some()
        && system_certs_enabled()?.ok_or(Failure::NullPropertyReceiver)? {
        return legacy_system_directory();
    }
    let updatable = file("/apex/com.android.conscrypt/cacerts")?;
    if updatable.exists().map_err(Failure::Query)? {
        let listing = updatable.list().map_err(Failure::Query)?
            .ok_or(Failure::NullDirectoryListing)?;
        if listing.view().count != 0 { return Ok(updatable); }
    }
    legacy_system_directory()
}
fn legacy_system_directory() -> Result<FilePath, Failure> {
    // This source uses live System.getenv, not Environment's frozen /system fallback.
    let name = CStr::from_bytes_with_nul(b"ANDROID_ROOT\0").expect("constant getenv name");
    let root = crate::native_system_environment::get_constant(name).map_err(Failure::Getenv)?;
    let mut units = root.as_ref().map_or_else(|| "null".to_utf16_vec(),
        |value| value.as_utf16().to_vec());
    units.extend("/etc/security/cacerts".encode_utf16());
    FilePath::new(Some(&units)).map_err(Failure::Path)
}
fn user_directory() -> Result<FilePath, Failure> {
    // UserHandle.myUserId: the process UID, never Binder calling identity or AppInfo.uid.
    let user = unsafe { libc::getuid() } as i32 / 100_000;
    native_environment_root::user_config_directory(user).map_err(Failure::Environment)
}
static SYSTEM: Lazy<Result<Arc<CertificateSource>, Arc<Failure>>> = Lazy::new(|| {
    (|| Ok(Arc::new(CertificateSource {
        directory: system_directory()?,
        removed_directory: Some(child(&user_directory()?, "cacerts-removed")?),
    })))().map_err(Arc::new)
});
static USER: Lazy<Result<Arc<CertificateSource>, Arc<Failure>>> = Lazy::new(|| {
    (|| Ok(Arc::new(CertificateSource {
        directory: child(&user_directory()?, "cacerts-added")?, removed_directory: None,
    })))().map_err(Arc::new)
});

pub struct CertificatesEntryRef {
    pub source: Arc<CertificateSource>,
    pub overrides_pins: bool,
}
/// DefaultConfigSource's materialized directory references, in original builder order.
pub struct DefaultConfig {
    pub cleartext: bool,
    pub hsts: bool,
    pub certificates: Vec<CertificatesEntryRef>,
}
impl DefaultConfig {
    pub fn new(info: &super::ApplicationInfo) -> Result<Self, Arc<Failure>> {
        let mut certificates = vec![CertificatesEntryRef {
            source: SYSTEM.clone()?, overrides_pins: false,
        }];
        if info.target_sdk <= 23 && info.private_flags & (1 << 3) == 0 {
            certificates.push(CertificatesEntryRef { source: USER.clone()?, overrides_pins: false });
        }
        Ok(Self {
            // ManifestConfigSource overrides the builder's SDK default with the copied flag.
            cleartext: info.flags & (1 << 27) != 0 && !info.instant_app,
            hsts: false, certificates,
        })
    }
}
