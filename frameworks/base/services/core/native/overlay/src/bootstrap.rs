// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Initial OMS restore/initIfNeeded/onStartUser resource pass at SystemServer's original slot.
//! This is not Binder/local-service publication or the package/user receiver lifecycle.
use crate::overlay_resources::{NativeIdmapDaemon, OverlayManagerResourcesAuthority, OverlayPackageReconciliation};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use crate::native_package_service::PackageOverlayFactsSource;
use crate::native_user_client::UserSnapshotAuthority;
use std::collections::BTreeSet;
use std::sync::Arc;

mod ids { include!(concat!(env!("OUT_DIR"), "/overlay_boot_resource_ids.rs")); }

/// Original OMS owner retained by SystemServer; target-update results remain available for
/// the original ApplicationInfo refresh/notification phase, not discarded as fake readiness.
pub struct OverlayInitialResources {
    /// The sole restored settings/idmap authority for this SystemServer.
    pub authority: Arc<OverlayManagerResourcesAuthority>,
    /// Nonswitchable secondary users are initialized first; user zero is last.
    pub reconciliations: Vec<OverlayPackageReconciliation>,
}

fn default_packages() -> Result<Vec<String>, String> {
    let value = rustutils::system_properties::read("ro.boot.vendor.overlay.theme")
        .map_err(|e| e.to_string())?.unwrap_or_default();
    let mut packages = Vec::new();
    for name in value.split(';').filter(|name| !name.is_empty()) {
        if !packages.iter().any(|existing| existing == name) { packages.push(name.to_owned()); }
    }
    // ArraySet.toArray preserves signed Java hash order, insertion order for hash collisions.
    packages.sort_by_key(|name| name.encode_utf16()
        .fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))));
    Ok(packages)
}

impl OverlayInitialResources {
    /// Performs the initial user resource pass with original User, Package, Context and FgThread.
    /// Does not create a replacement idmap daemon, register fake services, or claim lifecycle ready.
    pub fn restore_and_initialize(context: &NativeApplicationContext,
        users: &UserSnapshotAuthority, package: &PackageOverlayFactsSource,
        foreground: Handler) -> Result<Self, String> {
        let users = users.alive_user_switchability()?;
        let alive: BTreeSet<_> = users.iter().map(|(id, _)| *id).collect();
        let shell = context.system_context_string(ids::CONFIG_SYSTEMSHELL)?;
        let binary = rustutils::system_properties::read_bool("persist.sys.binary_xml", true)
            .map_err(|e| e.to_string())?;
        let authority = Arc::new(OverlayManagerResourcesAuthority::restore(
            "/data", binary, Arc::new(NativeIdmapDaemon::get_instance(foreground)?),
            &alive, Some(&shell), default_packages()?)?);
        if let Some(error) = authority.restore_error() {
            log::error!("failed to restore overlay state: {error}");
        }
        let mut reconciliations = Vec::new();
        for (id, switchable) in users {
            if id != 0 && !switchable {
                reconciliations.push(authority.reconcile_package_user(package, id, None)?);
            }
        }
        reconciliations.push(authority.reconcile_package_user(package, 0, None)?);
        for result in &reconciliations {
            if let Some(error) = &result.overlay.persistence_error {
                log::error!("failed to persist overlay state: {error}");
            }
        }
        Ok(Self { authority, reconciliations })
    }
}
