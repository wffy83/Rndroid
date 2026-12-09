// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The Context-cached `android.net.DnsResolverServiceManager` wrapper.
//!
//! `ConnectivityFrameworkInitializer` obtains `dnsresolver` with
//! `ServiceManager.getServiceOrThrow` before constructing this object. The wrapper retains that
//! exact Binder and `getService` returns it without another lookup or descriptor probe.

use binder::SpIBinder;
use std::sync::Arc;
mod factory;
pub use factory::register as register_service_wrapper;

/// Original service name shared with DnsResolverService.h.
pub const DNS_RESOLVER_SERVICE: &str = "dnsresolver";

/// One Context-cache identity around the original stable-AIDL resolver Binder.
#[derive(Clone)]
pub struct DnsResolverServiceManager(Arc<SpIBinder>);

impl DnsResolverServiceManager {
    /// Constructs the original wrapper after the registry's `getServiceOrThrow` succeeds.
    pub fn new(resolver: SpIBinder) -> Self {
        Self(Arc::new(resolver))
    }

    /// Returns the retained Binder identity; no service lookup or IPC occurs here.
    pub fn get_service(&self) -> SpIBinder {
        self.0.as_ref().clone()
    }
}

/// Original hidden getService, called only within this class's original APEX artifact.
///
/// # Safety
/// Reference is a live original DnsResolverServiceManager allocated by this owner.
pub unsafe fn get_service(reference: &native_application_abi::Reference) -> binder::Result<SpIBinder> {
    Ok((*reference.as_ptr().cast::<DnsResolverServiceManager>()).get_service())
}
