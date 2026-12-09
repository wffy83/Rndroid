// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 framework-connectivity values reached by JobInfo/JobStatus/JobStore.
//! No ConnectivityService, routing, firewall or network availability authority lives here.
#![allow(missing_docs)]

use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use native_bundle_object_abi::{ParcelResult, ParcelableOps, ParcelableReference, Text};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
mod parcel_value;
pub use parcel_value::{read_request_parcelable,read_capabilities_parcelable,original_parcelable_text};
mod request_map;
pub use request_map::{original_request_key, OriginalRequestKey};

const VALID_CAPABILITIES: u64 = (1 << 36) - 1;
const VALID_TRANSPORTS: u64 = (1 << 10) - 1;
const TYPES: &[&str] = &[
    "NONE",
    "LISTEN",
    "TRACK_DEFAULT",
    "REQUEST",
    "BACKGROUND_REQUEST",
    "TRACK_SYSTEM_DEFAULT",
    "LISTEN_FOR_BEST",
];
// These are the seven actual Type payloads, not markers representing Request
// fields or temporary leases. Enum/VM form is removed, not their shared identity.
struct RequestType{name:&'static str,ordinal:usize,identity_hash:i32}
static TYPE_CONSTANTS:Mutex<Option<[Arc<RequestType>;7]>>=Mutex::new(None);
fn request_type(ordinal:usize)->Arc<RequestType>{
    let mut constants=TYPE_CONSTANTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    constants.get_or_insert_with(||std::array::from_fn(|index|Arc::new_cyclic(|allocation|RequestType{
        name:TYPES[index],ordinal:index,
        // The original complete Type allocation issues its default Object hash
        // once. Never use an ordinal, name, lease/envelope or the Arc handle.
        identity_hash:allocation.as_ptr() as usize as u32 as i32,
    })))[ordinal].clone()
}

#[derive(Debug)]
struct Failure {
    kind: i32,
    status: i32,
    message: String,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "Network Parcelable kind={} status={}: {}",
            self.kind, self.status, self.message
        )
    }
}
impl std::error::Error for Failure {}
impl Failure {
    fn argument(message: impl Into<String>) -> Self {
        Self {
            kind: 1,
            status: 0,
            message: message.into(),
        }
    }
    fn null() -> Self {
        Self {
            kind: 2,
            status: 0,
            message: String::new(),
        }
    }
    fn unsupported(name: String) -> Self {
        Self {
            kind: 3,
            status: 0,
            message: format!("NetworkCapabilities Parcelable owner not implemented: {name}"),
        }
    }
}
impl From<StatusCode> for Failure {
    fn from(status: StatusCode) -> Self {
        Self {
            kind: 0,
            status: status as i32,
            message: format!("{status:?}"),
        }
    }
}
type Result<T> = std::result::Result<T, Failure>;
fn result(value: Result<()>) -> *mut c_void {
    match value {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => Box::into_raw(Box::new(error)).cast(),
    }
}
type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);

/// # Safety
/// The error is live; both outputs are writable and emit borrows its bytes synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_error_read(
    error: *mut c_void,
    kind: *mut i32,
    status: *mut i32,
    context: *mut c_void,
    emit: Emit,
) {
    let error = &*error.cast::<Failure>();
    kind.write(error.kind);
    status.write(error.status);
    emit(context, error.message.as_ptr(), error.message.len());
}
/// # Safety
/// Consume exactly one error returned by this owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_error_release(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<Failure>()));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Capabilities {
    capabilities: u64,
    forbidden: u64,
    transports: u64,
    up: i32,
    down: i32,
    signal: i32,
    // ArraySet iteration order, including the nullable set distinction, is retained.
    uids: Option<Vec<Option<(i32, i32)>>>,
    allowed: Vec<i32>,
    ssid: Option<String>,
    private_dns_broken: bool,
    administrators: Vec<i32>,
    owner: i32,
    requestor: i32,
    package: Option<String>,
    subscriptions: Vec<i32>,
    underlying: Option<Vec<Option<i32>>>,
    enterprise: i32,
}
impl Capabilities {
    fn cleared() -> Self {
        Self {
            capabilities: 0,
            forbidden: 0,
            transports: 0,
            up: 0,
            down: 0,
            signal: i32::MIN,
            uids: None,
            allowed: vec![],
            ssid: None,
            private_dns_broken: false,
            administrators: vec![],
            owner: -1,
            requestor: -1,
            package: None,
            subscriptions: vec![],
            underlying: None,
            enterprise: 0,
        }
    }
    fn restricted(&mut self) {
        // NetworkCapabilitiesUtils.inferRestrictedCapability, API 34.
        let force = bits(&[29, 22, 26]);
        let unrestricted = bits(&[12, 0, 1, 6]);
        let restricted = bits(&[31, 5, 2, 10, 29, 3, 7, 4, 23, 8, 27, 30, 9, 33]);
        if self.capabilities & force != 0
            || (self.capabilities & unrestricted == 0 && self.capabilities & restricted != 0)
        {
            self.capabilities &= !(1 << 13);
        }
    }
}
fn bits(values: &[i32]) -> u64 {
    values.iter().fold(0, |mask, bit| mask | 1u64 << bit)
}
struct Request {
    caps: Arc<Mutex<Capabilities>>,
    legacy: i32,
    id: i32,
    kind: Arc<RequestType>,
}

const CAPABILITIES_CLASS: &[u8] = b"android.net.NetworkCapabilities";
const REQUEST_CLASS: &[u8] = b"android.net.NetworkRequest";

fn parcel_write_result(error: *mut c_void) -> ParcelResult {
    if error.is_null() {
        return ParcelResult::success();
    }
    let error = unsafe { *Box::from_raw(error.cast::<Failure>()) };
    if error.kind == 0 {
        ParcelResult {
            status: error.status,
            failure: std::ptr::null_mut(),
        }
    } else {
        ParcelResult {
            status: 0,
            failure: CallbackFailure::new(error).into_owned_handle(),
        }
    }
}

unsafe extern "C" fn clone_capabilities(value: *const c_void) -> *const c_void {
    native_network_capabilities_retain(value);
    value
}
unsafe extern "C" fn release_capabilities(value: *const c_void) {
    native_network_capabilities_release(value);
}
unsafe extern "C" fn capabilities_class(_: *const c_void) -> Text {
    Text {
        data: CAPABILITIES_CLASS.as_ptr(),
        length: CAPABILITIES_CLASS.len(),
    }
}
unsafe extern "C" fn write_capabilities(
    value: *const c_void,
    parcel: *mut c_void,
    _flags: i32,
) -> ParcelResult {
    parcel_write_result(native_network_capabilities_write(value, parcel))
}
unsafe extern "C" fn clone_request(value: *const c_void) -> *const c_void {
    native_network_request_retain(value);
    value
}
unsafe extern "C" fn release_request(value: *const c_void) {
    native_network_request_release(value);
}
unsafe extern "C" fn request_class(_: *const c_void) -> Text {
    Text {
        data: REQUEST_CLASS.as_ptr(),
        length: REQUEST_CLASS.len(),
    }
}
unsafe extern "C" fn write_request(
    value: *const c_void,
    parcel: *mut c_void,
    _flags: i32,
) -> ParcelResult {
    parcel_write_result(native_network_request_write(value, parcel))
}
unsafe extern "C" fn describe_parcelable(_: *const c_void) -> i32 {
    0
}
static CAPABILITIES_PARCELABLE_OPS: ParcelableOps = ParcelableOps {
    clone_reference: clone_capabilities,
    release: release_capabilities,
    class_name: capabilities_class,
    write: write_capabilities,
    describe_contents: describe_parcelable,
};
static REQUEST_PARCELABLE_OPS: ParcelableOps = ParcelableOps {
    clone_reference: clone_request,
    release: release_request,
    class_name: request_class,
    write: write_request,
    describe_contents: describe_parcelable,
};

/// # Safety
/// Borrows a live capabilities owner; result owns one reference to that same object.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_parcelable_reference(
    value: *const c_void,
) -> ParcelableReference {
    native_network_capabilities_retain(value);
    ParcelableReference {
        object: value,
        operations: &CAPABILITIES_PARCELABLE_OPS,
    }
}

/// # Safety
/// Borrows a live request owner; result owns one reference to that same object.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_parcelable_reference(
    value: *const c_void,
) -> ParcelableReference {
    native_network_request_retain(value);
    ParcelableReference {
        object: value,
        operations: &REQUEST_PARCELABLE_OPS,
    }
}

/// # Safety
/// Borrows a live ParcelableReference; validates this owner's exact operation table first.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_from_parcelable(
    value: *const ParcelableReference,
) -> *const c_void {
    let Some(value) = value.as_ref() else { return std::ptr::null(); };
    if value.object.is_null() || !std::ptr::eq(value.operations, &CAPABILITIES_PARCELABLE_OPS) {
        return std::ptr::null();
    }
    native_network_capabilities_retain(value.object);
    value.object
}

/// # Safety
/// Borrows a live ParcelableReference; validates this owner's exact operation table first.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_from_parcelable(
    value: *const ParcelableReference,
) -> *const c_void {
    let Some(value) = value.as_ref() else { return std::ptr::null(); };
    if value.object.is_null() || !std::ptr::eq(value.operations, &REQUEST_PARCELABLE_OPS) {
        return std::ptr::null();
    }
    native_network_request_retain(value.object);
    value.object
}

const CAPABILITY_NAMES: [&str; 36] = [
    "MMS",
    "SUPL",
    "DUN",
    "FOTA",
    "IMS",
    "CBS",
    "WIFI_P2P",
    "IA",
    "RCS",
    "XCAP",
    "EIMS",
    "NOT_METERED",
    "INTERNET",
    "NOT_RESTRICTED",
    "TRUSTED",
    "NOT_VPN",
    "VALIDATED",
    "CAPTIVE_PORTAL",
    "NOT_ROAMING",
    "FOREGROUND",
    "NOT_CONGESTED",
    "NOT_SUSPENDED",
    "OEM_PAID",
    "MCX",
    "PARTIAL_CONNECTIVITY",
    "TEMPORARILY_NOT_METERED",
    "OEM_PRIVATE",
    "VEHICLE_INTERNAL",
    "NOT_VCN_MANAGED",
    "ENTERPRISE",
    "VSIM",
    "BIP",
    "HEAD_UNIT",
    "MMTEL",
    "PRIORITIZE_LATENCY",
    "PRIORITIZE_BANDWIDTH",
];
const TRANSPORT_NAMES: [&str; 10] = [
    "CELLULAR",
    "WIFI",
    "BLUETOOTH",
    "ETHERNET",
    "VPN",
    "WIFI_AWARE",
    "LOWPAN",
    "TEST",
    "USB",
    "THREAD",
];

fn bit_names(mask: u64, names: &[&str], separator: &str) -> String {
    let mut parts = Vec::new();
    for bit in 0..64 {
        if mask & (1_u64 << bit) != 0 {
            parts.push(names.get(bit).copied().unwrap_or("UNKNOWN").to_owned());
        }
    }
    parts.join(separator)
}

fn int_array_set_display(values: &[i32]) -> String {
    let mut text = String::from("{");
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            text.push_str(", ");
        }
        text.push_str(&value.to_string());
    }
    text.push('}');
    text
}

fn uid_array_set_display(values: &[Option<(i32, i32)>]) -> String {
    let mut text = String::from("{");
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            text.push_str(", ");
        }
        match value {
            Some((start, stop)) => text.push_str(&format!("{start}-{stop}")),
            None => text.push_str("null"),
        }
    }
    text.push('}');
    text
}

fn capabilities_display(value: &Capabilities) -> Result<String> {
    let mut text = String::from("[");
    if value.transports != 0 {
        text.push_str(" Transports: ");
        text.push_str(&bit_names(value.transports, &TRANSPORT_NAMES, "|"));
    }
    if value.capabilities != 0 {
        text.push_str(" Capabilities: ");
        text.push_str(&bit_names(value.capabilities, &CAPABILITY_NAMES, "&"));
    }
    if value.forbidden != 0 {
        text.push_str(" Forbidden: ");
        text.push_str(&bit_names(value.forbidden, &CAPABILITY_NAMES, "&"));
    }
    if value.up > 0 {
        text.push_str(&format!(" LinkUpBandwidth>={}Kbps", value.up));
    }
    if value.down > 0 {
        text.push_str(&format!(" LinkDnBandwidth>={}Kbps", value.down));
    }
    if value.signal != i32::MIN {
        text.push_str(&format!(" SignalStrength: {}", value.signal));
    }
    if let Some(uids) = &value.uids {
        if uids.len() == 1 {
            // Java evaluates valueAt(0).count() before selecting the singleton spelling.
            let (start, stop) = uids[0].ok_or_else(Failure::null)?;
            if start == stop {
                text.push_str(&format!(" Uid: {start}"));
            } else {
                text.push_str(" Uids: <");
                text.push_str(&uid_array_set_display(uids));
                text.push('>');
            }
        } else {
            text.push_str(" Uids: <");
            text.push_str(&uid_array_set_display(uids));
            text.push('>');
        }
    }
    if !value.allowed.is_empty() {
        text.push_str(" AllowedUids: <");
        text.push_str(&int_array_set_display(&value.allowed));
        text.push('>');
    }
    if value.owner != -1 {
        text.push_str(&format!(" OwnerUid: {}", value.owner));
    }
    if !value.administrators.is_empty() {
        text.push_str(&format!(" AdminUids: {:?}", value.administrators));
    }
    if value.requestor != -1 {
        text.push_str(&format!(" RequestorUid: {}", value.requestor));
    }
    if let Some(package) = &value.package {
        text.push_str(" RequestorPkg: ");
        text.push_str(package);
    }
    if let Some(ssid) = &value.ssid {
        text.push_str(" SSID: ");
        text.push_str(ssid);
    }
    if value.private_dns_broken {
        text.push_str(" PrivateDnsBroken");
    }
    if !value.subscriptions.is_empty() {
        text.push_str(" SubscriptionIds: ");
        text.push_str(&int_array_set_display(&value.subscriptions));
    }
    if value.enterprise != 0 {
        text.push_str(" EnterpriseId: ");
        let names = (0..64).map(|index| index.to_string()).collect::<Vec<_>>();
        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
        text.push_str(&bit_names(value.enterprise as u64, &refs, "&"));
    }
    text.push_str(" UnderlyingNetworks: ");
    match &value.underlying {
        None => text.push_str("Null"),
        Some(networks) => {
            text.push('[');
            for (index, network) in networks.iter().enumerate() {
                if index != 0 {
                    text.push(',');
                }
                // NetworkCapabilities invokes each Network.toString(), not String.valueOf.
                text.push_str(&network.ok_or_else(Failure::null)?.to_string());
            }
            text.push(']');
        }
    }
    text.push(']');
    Ok(text)
}

/// # Safety
/// Request and callback context remain live; emit borrows bytes synchronously. The display is
/// generated from the same retained capabilities value used by the request and its Parcel form.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_to_string(
    request: *const c_void,
    context: *mut c_void,
    emit: Emit,
) -> *mut c_void {
    let request = &*request.cast::<Request>();
    let capabilities = request.caps.lock().unwrap().clone();
    let value = capabilities_display(&capabilities).map(|caps| {
        let mut text = format!("NetworkRequest [ {} id={}", request.kind.name, request.id);
        if request.legacy != -1 {
            text.push_str(&format!(", legacyType={}", request.legacy));
        }
        text.push_str(", ");
        text.push_str(&caps);
        text.push_str(" ]");
        text
    });
    match value {
        Ok(text) => {
            emit(context, text.as_ptr(), text.len());
            std::ptr::null_mut()
        }
        Err(error) => Box::into_raw(Box::new(error)).cast(),
    }
}

// NetworkCapabilities is an independently reference-counted framework value. The service
// copy-constructor makes a new allocation before its permission/requestor mutations; the
// NetworkRequest constructor then retains that same allocation rather than taking another
// snapshot. This preserves the original shared object identity during registration.
/// # Safety
/// Caller owns one reference and releases it through the capabilities owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_new() -> *const c_void {
    let mut value = Capabilities::cleared();
    value.capabilities = bits(&[13, 14, 15]);
    Arc::into_raw(Arc::new(Mutex::new(value))).cast()
}

/// # Safety
/// Capabilities is live; only valid Android capability and transport numbers are accepted.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_change_bit(
    capabilities: *const c_void,
    field: i32,
    bit: i32,
    add: bool,
) -> *mut c_void {
    result((|| {
        let limit = if field == 2 { 10 } else { 36 };
        if !(0..limit).contains(&bit) || !(field == 0 || field == 2) {
            return Err(Failure::argument(format!(
                "Invalid NetworkCapabilities bit {field}:{bit}"
            )));
        }
        let mut value = (*capabilities.cast::<Mutex<Capabilities>>())
            .lock()
            .unwrap();
        let mask = 1u64 << bit;
        let selected = if field == 0 {
            &mut value.capabilities
        } else {
            &mut value.transports
        };
        if add {
            *selected |= mask;
        } else {
            *selected &= !mask;
        }
        if field == 0 && add {
            value.forbidden &= !mask;
        }
        Ok(())
    })())
}

/// # Safety
/// Capabilities is live. Mirrors NetworkCapabilities.clearAll rather than Builder.clearCapabilities.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_clear_all(capabilities: *const c_void) {
    *(*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap() = Capabilities::cleared();
}

/// # Safety
/// Request is a live owner reference. The returned NetworkCapabilities is an owned copy.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_copy_capabilities(
    request: *const c_void,
) -> *const c_void {
    let request = &*request.cast::<Request>();
    Arc::into_raw(Arc::new(Mutex::new(request.caps.lock().unwrap().clone()))).cast()
}

/// # Safety
/// Capabilities is a live owner reference. The returned request owns a reference to the
/// exact capabilities value, as Android's NetworkRequest constructor does.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_new_with_capabilities(
    capabilities: *const c_void,
    legacy: i32,
    id: i32,
    kind: i32,
) -> *const c_void {
    if !(0..TYPES.len() as i32).contains(&kind) {
        return std::ptr::null();
    }
    Arc::increment_strong_count(capabilities.cast::<Mutex<Capabilities>>());
    let caps = Arc::from_raw(capabilities.cast::<Mutex<Capabilities>>());
    Arc::into_raw(Arc::new(Request {
        caps,
        legacy,
        id,
        kind: request_type(kind as usize),
    }))
    .cast()
}

/// # Safety
/// Capabilities is a live owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_retain(capabilities: *const c_void) {
    Arc::increment_strong_count(capabilities.cast::<Mutex<Capabilities>>());
}

/// # Safety
/// Consumes one owned NetworkCapabilities reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_release(capabilities: *const c_void) {
    Arc::decrement_strong_count(capabilities.cast::<Mutex<Capabilities>>());
}

/// # Safety
/// Capabilities is live. The returned value is a separate copy constructor result.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_copy(
    capabilities: *const c_void,
) -> *const c_void {
    let value = &*capabilities.cast::<Mutex<Capabilities>>();
    Arc::into_raw(Arc::new(Mutex::new(value.lock().unwrap().clone()))).cast()
}

/// # Safety
/// Capabilities is live; field is one of the three NetworkCapabilities bit fields.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_bits(
    capabilities: *const c_void,
    field: i32,
) -> u64 {
    let value = (*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap();
    match field {
        0 => value.capabilities,
        1 => value.forbidden,
        2 => value.transports,
        _ => 0,
    }
}

/// # Safety
/// Capabilities is live and exclusively mutated through its owner lock.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_set_single_uid(
    capabilities: *const c_void,
    uid: i32,
) -> *mut c_void {
    result((|| {
        let range = uid_range(uid, uid)?;
        (*capabilities.cast::<Mutex<Capabilities>>())
            .lock()
            .unwrap()
            .uids = Some(vec![Some(range)]);
        Ok(())
    })())
}

/// # Safety
/// Capabilities is live; package bytes remain live during this call. Null package is distinct
/// from the empty package name and follows NetworkCapabilities.setRequestorUidAndPackageName.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_set_requestor(
    capabilities: *const c_void,
    uid: i32,
    package: *const u8,
    package_len: usize,
) {
    let package = if package.is_null() {
        None
    } else {
        Some(
            String::from_utf8(std::slice::from_raw_parts(package, package_len).to_vec())
                .expect("framework package name is UTF-8"),
        )
    };
    let mut value = (*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap();
    value.requestor = uid;
    value.package = package;
}

/// # Safety
/// Capabilities is live. Adds FOREGROUND after original caller-permission evaluation.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_add_foreground(capabilities: *const c_void) {
    let mut value = (*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap();
    value.capabilities |= 1 << 19;
    value.forbidden &= !(1 << 19);
}

/// # Safety
/// Capabilities is live. This preserves the original nullable set distinction.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_has_uid_ranges(
    capabilities: *const c_void,
) -> bool {
    (*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap()
        .uids
        .is_some()
}

/// # Safety
/// Capabilities is live. Field 0..4 follows the service's original nullable/value tests.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_policy_field(
    capabilities: *const c_void,
    field: i32,
) -> bool {
    let value = (*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap();
    match field {
        0 => value.ssid.is_some(),
        1 => value.signal != i32::MIN,
        2 => !value.subscriptions.is_empty(),
        3 => value.private_dns_broken,
        4 => !value.allowed.is_empty(),
        _ => false,
    }
}

/// # Safety
/// Capabilities is live and mutated under its original value owner lock.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_clear_admin_and_owner(
    capabilities: *const c_void,
) {
    let mut value = (*capabilities.cast::<Mutex<Capabilities>>())
        .lock()
        .unwrap();
    value.administrators.clear();
    value.owner = -1;
}

/// # Safety
/// Capabilities is live; parcel is a live borrowed AParcel; output receives one owned value.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_read(
    parcel: *mut c_void,
    output: *mut *const c_void,
) -> *mut c_void {
    result((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        let value = read_caps(&parcel)?;
        output.write(Arc::into_raw(Arc::new(Mutex::new(value))).cast());
        Ok(())
    })())
}

/// # Safety
/// Capabilities and parcel are live for the duration of serialization.
#[no_mangle]
pub unsafe extern "C" fn native_network_capabilities_write(
    capabilities: *const c_void,
    parcel: *mut c_void,
) -> *mut c_void {
    result((|| {
        let mut parcel =
            BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        let value = (*capabilities.cast::<Mutex<Capabilities>>())
            .lock()
            .unwrap();
        write_caps(&value, &mut parcel)
    })())
}
struct Builder {
    caps: Arc<Mutex<Capabilities>>,
    deduce_vcn: bool,
}
extern "C" {
    fn getuid() -> u32;
}

/// # Safety
/// Release the returned builder through this owner when its client is done.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_new() -> *mut c_void {
    let mut caps = Capabilities::cleared();
    caps.capabilities = bits(&[13, 14, 15]);
    let uid = getuid() as i32;
    caps.uids = Some(vec![Some((uid, uid))]);
    Box::into_raw(Box::new(Builder {
        caps: Arc::new(Mutex::new(caps)),
        deduce_vcn: true,
    }))
    .cast()
}
/// # Safety
/// Request is a live owner reference. The returned builder has independent ownership.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_from(
    request: *const c_void,
) -> *mut c_void {
    // Original Builder(NetworkRequest) aliases networkCapabilities; it does not copy it.
    let request = &*request.cast::<Request>();
    Box::into_raw(Box::new(Builder {
        caps: request.caps.clone(),
        deduce_vcn: false,
    }))
    .cast()
}
/// # Safety
/// Consume exactly one builder; no calls may overlap this release.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_release(builder: *mut c_void) {
    drop(Box::from_raw(builder.cast::<Builder>()));
}
/// # Safety
/// Builder is live and exclusively borrowed for this operation.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_clear(builder: *mut c_void) {
    let builder = &mut *builder.cast::<Builder>();
    *builder.caps.lock().unwrap() = Capabilities::cleared();
    builder.deduce_vcn = false;
}
/// # Safety
/// Builder is live and exclusively borrowed; operation is the declared client ABI operation.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_capability(
    builder: *mut c_void,
    capability: i32,
    operation: i32,
) -> *mut c_void {
    result((|| {
        if !(0..=35).contains(&capability) {
            return Err(Failure::argument(format!(
                "NetworkCapability {capability} out of range"
            )));
        }
        let builder = &mut *builder.cast::<Builder>();
        let mut caps = builder.caps.lock().unwrap();
        let mask = 1u64 << capability;
        match operation {
            0 => {
                caps.capabilities |= mask;
                caps.forbidden &= !mask;
            }
            1 => caps.capabilities &= !mask,
            2 => {
                caps.forbidden |= mask;
                caps.capabilities &= !mask;
            }
            3 => caps.forbidden &= !mask,
            _ => return Err(StatusCode::BAD_VALUE.into()),
        }
        if capability == 28 && operation < 2 {
            builder.deduce_vcn = false;
        }
        Ok(())
    })())
}
/// # Safety
/// Builder is live and exclusively borrowed for this operation.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_transport(
    builder: *mut c_void,
    transport: i32,
    add: bool,
) -> *mut c_void {
    result((|| {
        if !(0..=9).contains(&transport) {
            return Err(Failure::argument(format!(
                "Invalid TransportType {transport}"
            )));
        }
        let builder = &*builder.cast::<Builder>();
        let mut caps = builder.caps.lock().unwrap();
        if add {
            caps.transports |= 1 << transport;
        } else {
            caps.transports &= !(1 << transport);
        }
        Ok(())
    })())
}
fn uid_range(start: i32, stop: i32) -> Result<(i32, i32)> {
    if start < 0 {
        return Err(Failure::argument("Invalid start UID."));
    }
    if stop < 0 {
        return Err(Failure::argument("Invalid stop UID."));
    }
    if start > stop {
        return Err(Failure::argument("Invalid UID range."));
    }
    Ok((start, stop))
}
fn uid_hash(value: &Option<(i32, i32)>) -> i32 {
    value
        .map(|(start, stop)| {
            17i32
                .wrapping_mul(31)
                .wrapping_add(start)
                .wrapping_mul(31)
                .wrapping_add(stop)
        })
        .unwrap_or(0)
}
fn insert_uid(values: &mut Vec<Option<(i32, i32)>>, value: Option<(i32, i32)>) {
    if values.contains(&value) {
        return;
    }
    let hash = uid_hash(&value);
    let position = values.partition_point(|entry| uid_hash(entry) <= hash);
    values.insert(position, value);
}
/// # Safety
/// Builder is exclusively borrowed; if present, ranges holds count pairs for this call.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_uids(
    builder: *mut c_void,
    ranges: *const i32,
    count: usize,
    present: bool,
) -> *mut c_void {
    result((|| {
        let mut values = Vec::new();
        if present {
            for i in 0..count {
                insert_uid(
                    &mut values,
                    Some(uid_range(*ranges.add(i * 2), *ranges.add(i * 2 + 1))?),
                );
            }
        }
        let builder = &*builder.cast::<Builder>();
        builder.caps.lock().unwrap().uids = if present { Some(values) } else { None };
        Ok(())
    })())
}
/// # Safety
/// Builder is live for this call; the caller owns the returned request reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_builder_build(
    builder: *const c_void,
) -> *const c_void {
    let builder = &*builder.cast::<Builder>();
    let mut caps = builder.caps.lock().unwrap().clone();
    caps.restricted();
    let supported = bits(&[17, 2, 19, 12, 20, 11, 13, 18, 21, 15, 24, 25, 14, 16]);
    if builder.deduce_vcn && caps.capabilities & !supported == 0 {
        caps.capabilities |= 1 << 28;
        caps.forbidden &= !(1 << 28);
    }
    Arc::into_raw(Arc::new(Request {
        caps: Arc::new(Mutex::new(caps)),
        legacy: -1,
        id: 0,
        kind: request_type(0),
    }))
    .cast()
}
/// # Safety
/// Request is a live owner reference protected throughout the retain.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_retain(request: *const c_void) {
    Arc::increment_strong_count(request.cast::<Request>());
}
/// # Safety
/// Consume exactly one retained request reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_release(request: *const c_void) {
    Arc::decrement_strong_count(request.cast::<Request>());
}
/// # Safety
/// Request is live for this call; the caller owns the returned copy reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_copy(request: *const c_void) -> *const c_void {
    let request = &*request.cast::<Request>();
    Arc::into_raw(Arc::new(Request {
        caps: Arc::new(Mutex::new(request.caps.lock().unwrap().clone())),
        legacy: request.legacy,
        id: request.id,
        kind: request.kind.clone(),
    }))
    .cast()
}
/// # Safety
/// Both request references remain live throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_equals(
    left: *const c_void,
    right: *const c_void,
) -> bool {
    let left = &*left.cast::<Request>();
    let right = &*right.cast::<Request>();
    if left.legacy != right.legacy || left.id != right.id || !Arc::ptr_eq(&left.kind,&right.kind) {
        return false;
    }
    if Arc::ptr_eq(&left.caps, &right.caps) {
        return true;
    }
    // No comparison-copy arrays or extra OOM prefix: original equals only reads
    // these same fields. Complete-allocation ordering is solely a Native lock
    // order, never Android equality/hash. Aliased fields returned above.
    if Arc::as_ptr(&left.caps)<Arc::as_ptr(&right.caps){
        let a=left.caps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let b=right.caps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        request_map::capabilities_equal(&a,&b)
    }else{
        let b=right.caps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let a=left.caps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        request_map::capabilities_equal(&a,&b)
    }
}
/// # Safety
/// Request is live and field is one of the client ABI's three bit fields.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_bits(request: *const c_void, field: i32) -> u64 {
    let request = &*request.cast::<Request>();
    let caps = request.caps.lock().unwrap();
    match field {
        0 => caps.capabilities,
        1 => caps.forbidden,
        2 => caps.transports,
        _ => 0,
    }
}

/// # Safety
/// Request is live; field 0/1/2 selects requestId/legacyType/Type ordinal.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_metadata(
    request: *const c_void,
    field: i32,
) -> i32 {
    let request = &*request.cast::<Request>();
    match field {
        0 => request.id,
        1 => request.legacy,
        2 => request.kind.ordinal as i32,
        _ => -1,
    }
}
type EmitUid = unsafe extern "C" fn(*mut c_void, bool, i32, i32);
/// # Safety
/// Request and context remain live throughout the synchronous emit callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_uids(
    request: *const c_void,
    context: *mut c_void,
    emit: EmitUid,
) -> bool {
    let request = &*request.cast::<Request>();
    let uids = request.caps.lock().unwrap().uids.clone();
    if let Some(uids) = uids {
        for uid in uids {
            let (start, stop) = uid.unwrap_or_default();
            emit(context, uid.is_some(), start, stop);
        }
        true
    } else {
        false
    }
}

fn required_int_array(parcel: &BorrowedParcel<'_>) -> Result<Vec<i32>> {
    // Parcel.createIntArray checks available bytes before allocating, then the NC caller
    // dereferences the returned array (or Objects.requireNonNull for subscription IDs).
    let size = read_int(parcel);
    let available = parcel.get_data_size() - parcel.get_data_position();
    if size < 0 || size > (available >> 2) {
        return Err(Failure::null());
    }
    Ok((0..size).map(|_| read_int(parcel)).collect())
}
// Framework Parcel nativeReadInt/nativeReadLong/nativeReadString16 use libbinder's
// value-returning readers: truncated reads return zero/null. NDK's checked status must not
// replace the original later constructor/array/enum exception with an earlier Binder failure.
fn read_int(parcel: &BorrowedParcel<'_>) -> i32 {
    parcel.read().unwrap_or(0)
}
fn read_long(parcel: &BorrowedParcel<'_>) -> i64 {
    parcel.read().unwrap_or(0)
}
fn read_string(parcel: &BorrowedParcel<'_>) -> Option<String> {
    parcel.read().unwrap_or(None)
}
fn int_set(mut values: Vec<i32>) -> Vec<i32> {
    values.sort();
    values.dedup();
    values
}
fn read_caps(parcel: &BorrowedParcel<'_>) -> Result<Capabilities> {
    let mut caps = Capabilities::cleared();
    caps.capabilities = read_long(parcel) as u64 & VALID_CAPABILITIES;
    caps.forbidden = read_long(parcel) as u64 & VALID_CAPABILITIES;
    caps.transports = read_long(parcel) as u64 & VALID_TRANSPORTS;
    caps.up = read_int(parcel);
    caps.down = read_int(parcel);
    // Sync requests do not specify bearer-specific Parcelable implementations. Do not silently
    // discard an unimplemented class or pretend that it is an unrestricted request.
    for _ in 0..2 {
        if let Some(class) = read_string(parcel) {
            return Err(Failure::unsupported(class));
        }
    }
    caps.signal = read_int(parcel);
    let size = read_int(parcel);
    if size >= 0 {
        let mut uids = Vec::new();
        for _ in 0..size {
            let value = match read_string(parcel) {
                None => None,
                Some(class) if class == "android.net.UidRange" => {
                    Some(uid_range(read_int(parcel), read_int(parcel))?)
                }
                Some(class) => return Err(Failure::unsupported(class)),
            };
            insert_uid(&mut uids, value);
        }
        caps.uids = Some(uids);
    }
    caps.allowed = int_set(required_int_array(parcel)?);
    caps.ssid = read_string(parcel);
    caps.private_dns_broken = read_int(parcel) != 0;
    caps.administrators = required_int_array(parcel)?;
    caps.administrators.sort();
    if caps.administrators.windows(2).any(|v| v[0] == v[1]) {
        return Err(Failure::argument("All administrator UIDs must be unique"));
    }
    caps.owner = read_int(parcel);
    caps.requestor = read_int(parcel);
    caps.package = read_string(parcel);
    caps.subscriptions = int_set(required_int_array(parcel)?);
    let size = read_int(parcel);
    if size >= 0 {
        let mut networks = Vec::new();
        for _ in 0..size {
            let present = read_int(parcel);
            networks.push(if present != 0 {
                Some(read_int(parcel))
            } else {
                None
            });
        }
        caps.underlying = Some(networks);
    }
    caps.enterprise = read_int(parcel) & 0x3e;
    Ok(caps)
}
fn write_caps(caps: &Capabilities, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
    parcel.write(&((caps.capabilities & VALID_CAPABILITIES) as i64))?;
    parcel.write(&((caps.forbidden & VALID_CAPABILITIES) as i64))?;
    parcel.write(&((caps.transports & VALID_TRANSPORTS) as i64))?;
    parcel.write(&caps.up)?;
    parcel.write(&caps.down)?;
    parcel.write(&None::<String>)?;
    parcel.write(&None::<String>)?;
    parcel.write(&caps.signal)?;
    parcel.write(&caps.uids.as_ref().map_or(-1, |v| v.len() as i32))?;
    if let Some(uids) = &caps.uids {
        for uid in uids {
            if let Some((start, stop)) = uid {
                parcel.write("android.net.UidRange")?;
                parcel.write(start)?;
                parcel.write(stop)?;
            } else {
                parcel.write(&None::<String>)?;
            }
        }
    }
    parcel.write(&caps.allowed)?;
    parcel.write(&caps.ssid)?;
    parcel.write(&caps.private_dns_broken)?;
    parcel.write(&caps.administrators)?;
    parcel.write(&caps.owner)?;
    parcel.write(&caps.requestor)?;
    parcel.write(&caps.package)?;
    parcel.write(&caps.subscriptions)?;
    parcel.write(&caps.underlying.as_ref().map_or(-1, |v| v.len() as i32))?;
    if let Some(networks) = &caps.underlying {
        for network in networks {
            parcel.write(&(if network.is_some() { 1i32 } else { 0 }))?;
            if let Some(net_id) = network {
                parcel.write(net_id)?;
            }
        }
    }
    parcel.write(&(caps.enterprise & 0x3e))?;
    Ok(())
}
/// # Safety
/// Parcel is a live borrowed AParcel and output is writable for one owned reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_read(
    parcel: *mut c_void,
    output: *mut *const c_void,
) -> *mut c_void {
    result((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        let caps = read_caps(&parcel)?;
        let legacy = read_int(&parcel);
        let id = read_int(&parcel);
        let name = read_string(&parcel).ok_or_else(|| Failure {
            kind: 2,
            status: 0,
            message: "name == null".to_owned(),
        })?;
        let kind = TYPES.iter().position(|kind| *kind == name).ok_or_else(|| {
            Failure::argument(format!(
                "No enum constant android.net.NetworkRequest.Type.{name}"
            ))
        })?;
        output.write(
            Arc::into_raw(Arc::new(Request {
                caps: Arc::new(Mutex::new(caps)),
                legacy,
                id,
                kind:request_type(kind),
            }))
            .cast(),
        );
        Ok(())
    })())
}
/// # Safety
/// Request is live and parcel is an exclusively borrowed writable AParcel.
#[no_mangle]
pub unsafe extern "C" fn native_network_request_write(
    request: *const c_void,
    parcel: *mut c_void,
) -> *mut c_void {
    result((|| {
        let request = &*request.cast::<Request>();
        let mut parcel =
            BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        let caps = request.caps.lock().unwrap().clone();
        write_caps(&caps, &mut parcel)?;
        parcel.write(&request.legacy)?;
        parcel.write(&request.id)?;
        parcel.write(request.kind.name)?;
        Ok(())
    })())
}
