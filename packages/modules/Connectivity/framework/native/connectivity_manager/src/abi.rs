// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Connectivity's narrow in-process references; no network policy or live state.
use native_application_abi::{ErrorReceiver, NullableStringReceiver, Reference};
use native_context_abi::StatusRef;
use std::ffi::c_void;

pub const DESCRIPTOR: &str = "android.net.IConnectivityManager";

/// Same-platform arguments of the existing IConnectivityManager.requestNetwork call.
/// Local dispatch retains these same Binder/value objects; remote dispatch writes original AIDL.
pub struct RequestNetwork {
    pub as_uid: i32,
    pub capabilities: Option<native_network_request_client::NetworkCapabilities>,
    pub kind: i32,
    pub messenger: binder::SpIBinder,
    pub timeout_ms: i32,
    pub token: binder::SpIBinder,
    pub legacy_type: i32,
    pub callback_flags: i32,
    pub package: String,
    pub attribution: Option<String>,
}

/// Operations always travel with the exact Context data returned by the original lookup.
/// Ordinary CM and sInstance may hold different Context implementations.
#[repr(C)]
pub struct ConnectivityContextOps {
    pub context: Reference,
    // The original ContextImpl.getOpPackageName()/getAttributionTag() on this same Context.
    // The Context service-cache backedge is the preexisting weak manager_outer_reference;
    // neither operation replaces it with a strong for_application_attach() Context.
    pub op_package_name:
        unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver) -> *mut c_void,
    pub attribution_tag: unsafe extern "C" fn(*const c_void, *mut c_void, NullableStringReceiver),
}

/// Original Context.getApplicationContext, evaluated only by the first CM constructor.
#[repr(C)]
pub struct ConstructorContext {
    pub context: ConnectivityContextOps,
    // Borrowed for the constructor only; the cache's backedge does not retain this source.
    pub application_context_source: Reference,
    pub application_context: unsafe extern "C" fn(*const c_void) -> ConnectivityContextOps,
}

/// Transfers a nullable owned NetworkInfo reference, or a borrowed original Status.
pub type NetworkInfoResult = unsafe extern "C" fn(*mut c_void, *const c_void, StatusRef);

/// A synchronous `listenForNetwork` result borrows the original NetworkRequest owner until
/// this callback returns. The receiver retains it only after a successful status.
pub type NetworkRequestResult = unsafe extern "C" fn(*mut c_void, *const c_void, StatusRef);

/// Synchronous void AIDL result, preserving the producing Status without a text projection.
pub type ConnectivityResult = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Current original snapshot-list count, read synchronously from CS's live agent collection.
pub type ConnectivityCountResult = unsafe extern "C" fn(*mut c_void, usize, StatusRef);

/// Original IConnectivityManager local-interface dispatch, retaining inbound identity.
/// An attaching ConnectivityService must return a NetworkInfo from this shared owner.
#[repr(C)]
pub struct ConnectivityManagerLocal {
    /// Same original query, including package checking and caller permissions.
    pub get_network_capabilities: unsafe fn(*mut c_void, Option<&native_network_client::Network>,
        &str, Option<&str>) -> binder::Result<Option<native_network_request_client::NetworkCapabilities>>,
    /// Same-platform Rust local-interface call; no new C ABI or Binder-class copy.
    pub request_network: unsafe fn(*mut c_void, RequestNetwork)
        -> binder::Result<Option<native_network_request_client::NetworkRequest>>,
    /// Original IConnectivityManager.systemReady, with the same inbound Binder identity.
    pub system_ready: unsafe extern "C" fn(*mut c_void, ConnectivityResult, *mut c_void),
    pub get_active_network_info: unsafe extern "C" fn(*mut c_void, NetworkInfoResult, *mut c_void),
    pub get_all_network_state_snapshots_count:
        unsafe extern "C" fn(*mut c_void, ConnectivityCountResult, *mut c_void),
    pub listen_for_network: unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        *mut c_void,
        *mut c_void,
        i32,
        *const u8,
        usize,
        *const u8,
        usize,
        bool,
        NetworkRequestResult,
        *mut c_void,
    ),
    pub release_network_request:
        unsafe extern "C" fn(*mut c_void, *const c_void, ConnectivityResult, *mut c_void),
    pub update_metered_allow_list:
        unsafe extern "C" fn(*mut c_void, i32, bool, ConnectivityResult, *mut c_void),
    pub update_metered_deny_list:
        unsafe extern "C" fn(*mut c_void, i32, bool, ConnectivityResult, *mut c_void),
    pub set_uid_firewall_rule:
        unsafe extern "C" fn(*mut c_void, i32, i32, i32, ConnectivityResult, *mut c_void),
    pub set_firewall_chain_enabled:
        unsafe extern "C" fn(*mut c_void, i32, bool, ConnectivityResult, *mut c_void),
    pub replace_firewall_chain:
        unsafe extern "C" fn(*mut c_void, i32, *const i32, usize, ConnectivityResult, *mut c_void),
}

/// One Job-owned NetworkCallback identity retained by ConnectivityManager's original
/// process-wide sCallbacks map. No Rust trait object crosses the framework DSO boundary.
#[repr(C)]
pub struct NetworkCallbackRef {
    pub identity: *const c_void,
    pub context: *mut c_void,
    pub available: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void,
    pub capabilities_changed:
        unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void) -> *mut c_void,
    pub lost: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Borrowed independent supplying image code; Frame retains it separately
    /// before accepting this descriptor. None only for true resident producers.
    pub source_code:*const Reference,
    /// Roots the callback's actual enclosing owner for the declaring table entry.
    /// This is independent of whether the producer needs an image-code lease.
    pub acquire_source:Option<unsafe extern "C" fn(*mut c_void,*mut bool,*mut Reference)->*mut c_void>,
}
unsafe impl Send for NetworkCallbackRef {}
unsafe impl Sync for NetworkCallbackRef {}
impl Drop for NetworkCallbackRef {
    fn drop(&mut self) {
        unsafe { (self.release)(self.context) };
    }
}
