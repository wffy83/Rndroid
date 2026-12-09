// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque original Context factory result; DNS manager implementation stays in its APEX jar.
use native_application_abi::{Reference, SharedReference};
/// Original ServiceManager name, not a private Binder getter API.
pub const DNS_RESOLVER_SERVICE: &str = "dnsresolver";
/// One actual DnsResolverServiceManager reference. No Binder/class state is copied here.
#[derive(Clone)]
pub struct DnsResolverServiceManager(SharedReference);
impl DnsResolverServiceManager {
    /// Retains the original module factory's API object result.
    pub fn from_reference(reference: &Reference) -> Self { Self(unsafe { SharedReference::from_owned(reference.clone()) }) }
    /// Borrows the same opaque object for operations inside its original APEX.
    pub fn as_abi(&self) -> &Reference { self.0.as_reference() }
}
