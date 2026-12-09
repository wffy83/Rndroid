// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's same frozen V11 IDnsResolver listener, registered at systemReady.
//! Before the first NetworkAgent the original three callbacks have no network to update.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::handler_messages;
use crate::request_dispatch::LiveNetworkCollections;
use binder::SpIBinder;
use native_handler_runtime::Handler;
use std::ffi::c_void;
use std::sync::Arc;

pub(crate) struct DnsResolverCallback {
    handler: Handler,
    networks: Arc<LiveNetworkCollections>,
}

impl DnsResolverCallback {
    pub(crate) fn new(handler: Handler, networks: Arc<LiveNetworkCollections>) -> Arc<Self> {
        Arc::new(Self { handler, networks })
    }

    pub(crate) fn register(self: &Arc<Self>, resolver: &SpIBinder) -> binder::Result<()> {
        let callbacks = Callbacks { owner: Arc::as_ptr(self).cast(), retain, release,
            health, nat64, validation };
        let (mut exception, mut service_error, mut transport) = (0, 0, 0);
        let mut description = String::new();
        unsafe { native_connectivity_register_dns_listener(resolver.as_raw().cast(), callbacks,
            &mut exception, &mut service_error, &mut transport,
            (&mut description as *mut String).cast(), describe); }
        if exception == 0 { Ok(()) } else { Err(binder::Status::from_ndk_fields(
            exception, transport, service_error, Some(&description), None)) }
    }

    fn no_matching_agent(&self, net_id: i32, event: &str) -> bool {
        if self.networks.has_net_id(net_id) {
            native_log_output::error(native_log_output::MAIN, "ConnectivityService",
                &format!("{event} requires real NetworkAgent netId/monitor consumer"));
            false
        } else { true }
    }
}

#[repr(C)]
struct Callbacks {
    owner: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    health: unsafe extern "C" fn(*const c_void, i32, i32) -> bool,
    nat64: unsafe extern "C" fn(*const c_void, i32, i32, *const u8, usize, i32) -> bool,
    validation: unsafe extern "C" fn(*const c_void, i32, *const u8, usize,
        *const u8, usize, i32, i32) -> bool,
}

extern "C" {
    fn native_connectivity_register_dns_listener(resolver: *mut c_void,
        callbacks: Callbacks, exception: *mut i32, service_error: *mut i32,
        transport_status: *mut i32, description_context: *mut c_void,
        describe: unsafe extern "C" fn(*mut c_void, *const u8, usize));
}

unsafe extern "C" fn describe(context: *mut c_void, bytes: *const u8, length: usize) {
    *context.cast::<String>() = String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned();
}
unsafe extern "C" fn retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<DnsResolverCallback>());
}
unsafe extern "C" fn release(owner: *const c_void) {
    Arc::decrement_strong_count(owner.cast::<DnsResolverCallback>());
}
unsafe extern "C" fn health(owner: *const c_void, net_id: i32, _result: i32) -> bool {
    (*owner.cast::<DnsResolverCallback>()).no_matching_agent(net_id, "onDnsHealthEvent")
}
unsafe extern "C" fn nat64(owner: *const c_void, net_id: i32, _operation: i32,
    _prefix: *const u8, _prefix_len: usize, _length: i32) -> bool {
    let owner = &*owner.cast::<DnsResolverCallback>();
    let networks = owner.networks.clone();
    handler_messages::post(&owner.handler, move || {
        if networks.has_net_id(net_id) { Err(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "handleNat64PrefixEvent live NetworkAgent is unpaired"))) }
        else { Ok(()) }
    }).is_ok()
}
unsafe extern "C" fn validation(owner: *const c_void, net_id: i32,
    ip: *const u8, ip_len: usize, _hostname: *const u8, _host_len: usize,
    _result: i32, _protocol: i32) -> bool {
    let owner = &*owner.cast::<DnsResolverCallback>();
    let ip = match std::str::from_utf8(std::slice::from_raw_parts(ip, ip_len)) {
        Ok(value) => value,
        Err(_) => { native_log_output::error(native_log_output::MAIN,
            "ConnectivityService", "Error parsing ip address in validation event"); return true; }
    };
    if native_inet_address_utils_client::parse_numeric_address_no_throw(
        &ip.to_utf16_vec()).is_none() {
        native_log_output::error(native_log_output::MAIN,
            "ConnectivityService", "Error parsing ip address in validation event");
        return true;
    }
    let networks = owner.networks.clone();
    handler_messages::send(&owner.handler, 38, move || {
        if networks.has_net_id(net_id) { Err(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "handlePrivateDnsValidationUpdate live NetworkAgent is unpaired"))) }
        else { Ok(()) }
    }).is_ok()
}
