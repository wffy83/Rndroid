// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ConnectivityService Binder authority for the reached active-info/LISTEN/release
//! transactions. Both local-interface calls and remote transactions share one CS request table,
//! Handler and permission monitor; this module does not publish the Binder before construction.

use crate::bpf::{BpfNetMaps, BpfReplaceError, BpfRuleError};
use crate::constructor_tail::ConnectivityServiceProduction;
use crate::listen_request::ListenRequestError;
use crate::network_request_info::NetworkRequestInfoError;
use crate::permission_monitor::PermissionMonitor;
use crate::request_authority::{ListenConstructionError, RequestAuthority};
use crate::request_dispatch::{LiveNetworkCollections, RequestEvents};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use native_connectivity_manager_client::{
    ConnectivityCountResult, ConnectivityManagerLocal, ConnectivityResult, NetworkInfoResult,
    NetworkRequestResult,
    DESCRIPTOR,
};
use native_context_abi::StatusRef;
use native_context_sdk::{Context as NativeApplicationContext, AppOpsManager as NativeContextAppOpsManager};
use native_framework_binder_client::attach_interface;
use native_handler_runtime::{CallbackFailure, Handler};
use native_network_request_client::{
    Error as ValueError, ErrorKind, NetworkCapabilities, NetworkRequest,
};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Once, Weak};

const ACCESS_NETWORK_STATE: &str = "android.permission.ACCESS_NETWORK_STATE";
const NETWORK_STACK: &str = "android.permission.NETWORK_STACK";
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";
const NETWORK_SETTINGS: &str = "android.permission.NETWORK_SETTINGS";
#[path="network_capabilities_binder.rs"]
mod network_capabilities;

fn invalid(message: &'static str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
}
fn missing(message: &'static str) -> Status {
    Status::new_exception_str(ExceptionCode::NULL_POINTER, Some(message))
}
fn value_status(error: ValueError) -> Status {
    let (kind, _, message) = error.details();
    if kind == ErrorKind::MissingParcelableOwner {
        return native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(error));
    }
    let status = Status::new_exception_str(
        match kind {
            ErrorKind::Parcel => ExceptionCode::BAD_PARCELABLE,
            ErrorKind::MissingParcelableOwner => unreachable!("handled opaque Native failure"),
            ErrorKind::IllegalArgument => ExceptionCode::ILLEGAL_ARGUMENT,
            ErrorKind::NullPointer => ExceptionCode::NULL_POINTER,
        },
        Some(&message),
    );
    native_binder_failure_sdk::callback_failure_with_status(CallbackFailure::new(error), status)
}
fn listen_status(error: ListenConstructionError) -> Status {
    match error {
        ListenConstructionError::Prepare(ListenRequestError::Permission(error))
        | ListenConstructionError::Prepare(ListenRequestError::AppOps(error)) => error.into_status(),
        ListenConstructionError::Prepare(ListenRequestError::Rejected(status)) => status,
        ListenConstructionError::Prepare(ListenRequestError::Capabilities(error)) => {
            value_status(error)
        }
        ListenConstructionError::RequestType => invalid("LISTEN NetworkRequest type is invalid"),
        ListenConstructionError::Info(NetworkRequestInfoError::Counter(status))
        | ListenConstructionError::Info(NetworkRequestInfoError::DeathLink(status)) => status,
        ListenConstructionError::Info(error) => {
            native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(error))
        }
    }
}

struct State {
    context: NativeApplicationContext,
    app_ops: Option<Arc<NativeContextAppOpsManager>>,
    permission_monitor: Arc<PermissionMonitor>,
    authority: Arc<RequestAuthority>,
    events: Arc<RequestEvents>,
    networks: Arc<LiveNetworkCollections>,
    handler: Handler,
    bpf: Arc<BpfNetMaps>,
    service: Mutex<Weak<ConnectivityServiceProduction>>,
}
impl State {
    fn request_network(&self, args: native_connectivity_manager_client::RequestNetwork)
        -> binder::Result<Option<NetworkRequest>> {
        if args.legacy_type != -1 {
            return Err(native_binder_failure_sdk::callback_failure_to_status(
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "requestNetwork legacy type permission/target-SDK path is unpaired"))));
        }
        if args.as_uid != -1 && !crate::listen_request::has_settings_permission(&self.context,
            binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid() as i32)
            .map_err(|error| listen_status(ListenConstructionError::Prepare(error)))? {
            return Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(
                "Requires one of the following permissions: android.permission.NETWORK_SETTINGS, android.permission.MAINLINE_NETWORK_STACK.")));
        }
        if !matches!(args.kind, 2..=6) {
            return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Unsupported request type {}", args.kind))));
        }
        if args.kind != 2 {
            return Err(native_binder_failure_sdk::callback_failure_to_status(
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "requestNetwork non-TRACK_DEFAULT admission is unpaired"))));
        }
        let timeout = args.timeout_ms;
        let (request, nri) = self.authority.build_default_nri(&self.context, self.app_ops.as_deref(),
            args, &self.handler, self.events.death_release_callback()).map_err(listen_status)?;
        self.events.enqueue_request(nri).map_err(|error| {
            let failure = match error {
                native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            };
            native_binder_failure_sdk::callback_failure_to_status(failure)
        })?;
        if timeout > 0 {
            return Err(native_binder_failure_sdk::callback_failure_to_status(
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "requestNetwork positive timeout is unpaired after request registration"))));
        }
        Ok(Some(request))
    }

    fn system_ready(&self) -> binder::Result<()> {
        let service = self.service.lock().unwrap_or_else(|error| error.into_inner())
            .upgrade().ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        service.system_ready()
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }

    fn enforce_network_stack_or_settings(&self) -> binder::Result<()> {
        for permission in [NETWORK_SETTINGS, NETWORK_STACK, MAINLINE_NETWORK_STACK] {
            if self.context.check_calling_or_self_permission(permission)
                .map_err(native_context_sdk::Error::into_status)? == 0 {
                return Ok(());
            }
        }
        Err(Status::new_exception_str(ExceptionCode::SECURITY,
            Some("Requires one of the following permissions: android.permission.NETWORK_SETTINGS, android.permission.NETWORK_STACK, android.permission.MAINLINE_NETWORK_STACK.")))
    }

    fn metered_list(&self, uid: i32, allowlist: bool, add: bool) -> binder::Result<()> {
        self.enforce_network_stack_or_settings()?;
        self.bpf
            .change_uid_metered(uid, allowlist, add)
            .map_err(bpf_illegal_state)
    }

    fn set_uid_firewall_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()> {
        self.enforce_network_stack_or_settings()?;
        // ConnectivityService.getFirewallRuleType maps DEFAULT to the chain's default before
        // calling BpfNetMaps. Standby is the sole denylist in this reached NMS chain set.
        let default_rule = match chain {
            2 | 7 | 8 | 9 => 1,
            1 | 3 | 4 | 5 => 2,
            _ => return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Unsupported firewall chain: {chain}")))),
        };
        let rule = if rule == 0 { default_rule } else { rule };
        if !matches!(rule, 1 | 2) {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("setUidFirewallRule with invalid rule: {rule}")),
            ));
        }
        self.bpf
            .set_uid_rule(chain, uid, rule)
            .map_err(bpf_illegal_state)
    }

    fn set_firewall_chain_enabled(&self, chain: i32, enabled: bool) -> binder::Result<()> {
        self.enforce_network_stack_or_settings()?;
        self.bpf
            .set_child_chain(chain, enabled)
            .map_err(bpf_illegal_state)?;
        // API 34 closes live sockets only when enabling. Do not report successful enable until
        // the original destroyLiveTcpSockets dependency is paired with this same CS owner.
        if enabled {
            return Err(Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION,
                Some("ConnectivityService firewall-chain socket closure is unfinished"),
            ));
        }
        Ok(())
    }

    fn replace_firewall_chain(&self, chain: i32, uids: &[i32]) -> binder::Result<()> {
        self.enforce_network_stack_or_settings()?;
        if !matches!(chain, 1..=5 | 7..=9) {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Invalid firewall chain: {chain}")),
            ));
        }
        // Original BpfNetMaps.replaceUidChain logs map errors and returns, while invalid chain
        // is thrown before iteration. Keep any already-applied prefix of the pinned map.
        match self.bpf.replace_uid_chain(chain, uids) {
            Ok(()) => {},
            Err(BpfReplaceError::Map(error)) => { native_log_output::error(
                native_log_output::MAIN,
                "BpfNetMaps",
                &format!("replaceUidChain failed: {error}"),
            ); },
            Err(BpfReplaceError::Logging(error)) => {
                return Err(native_binder_failure_sdk::callback_failure_to_status(
                    CallbackFailure::from_boxed(error)));
            },
        }
        Ok(())
    }
    fn active_network_info(&self) -> binder::Result<()> {
        self.context.enforce_calling_or_self_permission(
            ACCESS_NETWORK_STATE,
            Some("ConnectivityService"),
        ).map_err(native_context_sdk::Error::into_status)?;
        if self.networks.has_agents() {
            return Err(Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION,
                Some("live NetworkAgent getActiveNetworkInfo is unpaired"),
            ));
        }
        // getNetworkAgentInfoForUid returns null for the actual empty NAI table.
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn listen(
        &self,
        capabilities: &NetworkCapabilities,
        messenger: SpIBinder,
        token: SpIBinder,
        flags: i32,
        package: &str,
        attribution: Option<String>,
    ) -> binder::Result<NetworkRequest> {
        let (request, nri) = self
            .authority
            .build_listen_nri(
                &self.context,
                self.app_ops.as_deref(),
                &self.permission_monitor,
                capabilities,
                messenger,
                token,
                flags,
                package,
                attribution,
                &self.handler,
                self.events.death_release_callback(),
            )
            .map_err(listen_status)?;
        // Original sendMessage(false) is ignored. Failure leaves counter/death registration
        // intact, exactly as it does when an already-quitting Looper declines the message.
        self.events.enqueue_register(nri).map_err(|error| {
            native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(error))
        })?;
        Ok(request)
    }

    fn release(&self, request: &NetworkRequest) -> binder::Result<()> {
        if request.type_ordinal() == 0 {
            return Err(invalid(
                "All NetworkRequests in ConnectivityService must have a type",
            ));
        }
        let calling_uid = binder::ThreadState::get_calling_uid() as i32;
        self.events
            .enqueue_release(request.clone(), calling_uid)
            .map_err(|error| {
                native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(
                    error,
                ))
            })
    }
}

fn bpf_illegal_state(error: BpfRuleError) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(error.to_string()))
}

struct ConnectivityBinder(Arc<State>);
impl Interface for ConnectivityBinder {}
impl Remotable for ConnectivityBinder {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        unsafe { CLASS.expect("IConnectivityManager Binder class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        match code {
            16=>{
                let network=if data.read::<i32>()?==0{None}else{
                    Some(native_network_client::Network::read_from_parcel(data)?)
                };
                let package:Option<String>=data.read()?;
                let attribution:Option<String>=data.read()?;
                if data.get_data_position()!=data.get_data_size(){return Err(StatusCode::BAD_VALUE);}
                let result=match package.as_deref(){Some(package)=>self.0.network_capabilities(
                    network.as_ref(),package,attribution.as_deref()),None=>Err(
                        native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(
                            std::io::Error::new(std::io::ErrorKind::Unsupported,
                                "Original AppOps nullable package query is not paired in this CS input"))))};
                match result{Ok(value)=>{reply.write(&Status::ok())?;
                    reply.write(&i32::from(value.is_some()))?;
                    if let Some(value)=value{value.write_to_parcel(reply).map_err(|_|StatusCode::BAD_VALUE)?;}Ok(())
                },Err(error)=>reply.write(&error)}
            },
            42 => {
                let as_uid = data.read()?;
                let capabilities = if data.read::<i32>()? == 0 { None } else {
                    Some(NetworkCapabilities::read_from_parcel(data).map_err(|_| StatusCode::BAD_VALUE)?)
                };
                let kind = data.read()?;
                let messenger = if data.read::<i32>()? == 0 { None } else { data.read()? };
                let timeout_ms = data.read()?;
                let token = data.read()?;
                let legacy_type = data.read()?;
                let callback_flags = data.read()?;
                let package: Option<String> = data.read()?;
                let attribution = data.read()?;
                if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
                let result = match (messenger, token, package) {
                    (Some(messenger), Some(token), Some(package)) => self.0.request_network(
                        native_connectivity_manager_client::RequestNetwork { as_uid, capabilities,
                            kind, messenger, timeout_ms, token, legacy_type, callback_flags,
                            package, attribution }),
                    _ => Err(missing("requestNetwork argument was null")),
                };
                match result {
                    Ok(Some(request)) => {
                        reply.write(&Status::ok())?;
                        reply.write(&1i32)?;
                        request.write_to_parcel(reply).map_err(|_| StatusCode::BAD_VALUE)
                    },
                    Ok(None) => { reply.write(&Status::ok())?; reply.write(&0i32) },
                    Err(error) => reply.write(&error),
                }
            },
            3 => {
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                match self.0.active_network_info() {
                    Ok(()) => {
                        reply.write(&Status::ok())?;
                        reply.write(&0i32)
                    }
                    Err(error) => reply.write(&error),
                }
            }
            45 => {
                let present: i32 = data.read()?;
                let capabilities = if present == 0 {
                    None
                } else {
                    Some(
                        NetworkCapabilities::read_from_parcel(data)
                            .map_err(|_| StatusCode::BAD_VALUE)?,
                    )
                };
                let messenger_present: i32 = data.read()?;
                let messenger: Option<SpIBinder> = if messenger_present == 0 {
                    None
                } else {
                    data.read()?
                };
                let token: Option<SpIBinder> = data.read()?;
                let flags: i32 = data.read()?;
                let package: Option<String> = data.read()?;
                let attribution: Option<String> = data.read()?;
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = match (capabilities.as_ref(), messenger, token, package.as_deref()) {
                    (Some(capabilities), Some(messenger), Some(token), Some(package)) => self
                        .0
                        .listen(capabilities, messenger, token, flags, package, attribution),
                    _ => Err(missing("listenForNetwork argument was null")),
                };
                match result {
                    Ok(request) => {
                        reply.write(&Status::ok())?;
                        reply.write(&1i32)?;
                        request
                            .write_to_parcel(reply)
                            .map_err(|_| StatusCode::BAD_VALUE)
                    }
                    Err(error) => reply.write(&error),
                }
            }
            47 => {
                let present: i32 = data.read()?;
                let request = if present == 0 {
                    None
                } else {
                    Some(
                        NetworkRequest::read_from_parcel(data)
                            .map_err(|_| StatusCode::BAD_VALUE)?,
                    )
                };
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = request
                    .as_ref()
                    .ok_or_else(|| missing("networkRequest"))
                    .and_then(|request| self.0.release(request));
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|error| error))
            }
            70 => {
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = self.0.system_ready();
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|error| error))
            }
            82 | 83 => {
                let uid: i32 = data.read()?;
                let add: i32 = data.read()?;
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = self.0.metered_list(uid, code == 82, add != 0);
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|error| error))
            }
            84 => {
                let chain: i32 = data.read()?;
                let uid: i32 = data.read()?;
                let rule: i32 = data.read()?;
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = self.0.set_uid_firewall_rule(chain, uid, rule);
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|error| error))
            }
            86 => {
                let chain: i32 = data.read()?;
                let enabled: i32 = data.read()?;
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = self.0.set_firewall_chain_enabled(chain, enabled != 0);
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|error| error))
            }
            88 => {
                let chain: i32 = data.read()?;
                let uids: Vec<i32> = data.read()?;
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = self.0.replace_firewall_chain(chain, &uids);
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|error| error))
            }
            _ => Err(StatusCode::UNKNOWN_TRANSACTION),
        }
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // Full ConnectivityService dumpsys is outside this reached listener path.
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

struct LocalContext {
    owner: Weak<State>,
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}
unsafe fn borrowed_binder(pointer: *mut c_void) -> Option<SpIBinder> {
    extern "C" {
        fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder);
    }
    let pointer = pointer.cast::<binder::unstable_api::AIBinder>();
    if pointer.is_null() {
        return None;
    }
    AIBinder_incStrong(pointer);
    binder::unstable_api::new_spibinder(pointer)
}
unsafe fn borrowed_text<'a>(pointer: *const u8, length: usize) -> &'a [u8] {
    if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(pointer, length)
    }
}
unsafe extern "C" fn local_active(
    context: *mut c_void,
    complete: NetworkInfoResult,
    output: *mut c_void,
) {
    let result = (*context.cast::<LocalContext>())
        .owner
        .upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
        .and_then(|owner| owner.active_network_info());
    match result {
        Ok(()) => complete(output, std::ptr::null(), StatusRef::OK),
        Err(error) => complete(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
unsafe fn local_request_network(context: *mut c_void,
    args: native_connectivity_manager_client::RequestNetwork)
    -> binder::Result<Option<NetworkRequest>> {
    let owner = (*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
    owner.request_network(args)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn local_listen(
    context: *mut c_void,
    capabilities: *const c_void,
    messenger: *mut c_void,
    token: *mut c_void,
    flags: i32,
    package: *const u8,
    package_len: usize,
    attribution: *const u8,
    attribution_len: usize,
    has_attribution: bool,
    complete: NetworkRequestResult,
    output: *mut c_void,
) {
    let result = (|| {
        let owner = (*context.cast::<LocalContext>())
            .owner
            .upgrade()
            .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        let capabilities = NetworkCapabilities::retain_from_borrowed(capabilities)
            .ok_or_else(|| missing("networkCapabilities"))?;
        let messenger = borrowed_binder(messenger).ok_or_else(|| missing("messenger"))?;
        let token = borrowed_binder(token).ok_or_else(|| missing("binder"))?;
        let package = std::str::from_utf8(borrowed_text(package, package_len)).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::BAD_PARCELABLE,
                Some("callingPackageName was not UTF-8"),
            )
        })?;
        let attribution = if has_attribution {
            Some(
                std::str::from_utf8(borrowed_text(attribution, attribution_len))
                    .map_err(|_| {
                        Status::new_exception_str(
                            ExceptionCode::BAD_PARCELABLE,
                            Some("callingAttributionTag was not UTF-8"),
                        )
                    })?
                    .to_owned(),
            )
        } else {
            None
        };
        owner.listen(&capabilities, messenger, token, flags, package, attribution)
    })();
    match result {
        Ok(request) => complete(output, request.as_owner_reference(), StatusRef::OK),
        Err(error) => complete(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_release(
    context: *mut c_void,
    request: *const c_void,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    let result = (|| {
        let owner = (*context.cast::<LocalContext>())
            .owner
            .upgrade()
            .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        let request = NetworkRequest::retain_from_borrowed(request)
            .ok_or_else(|| missing("networkRequest"))?;
        owner.release(&request)
    })();
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_network_state_snapshots_count(
    context: *mut c_void,
    complete: ConnectivityCountResult,
    output: *mut c_void,
) {
    let result = (*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
        .and_then(|owner| {
            owner.enforce_network_stack_or_settings()?;
            // getAllNetworks and getNetworkAgentInfoForNetwork read the same live
            // mNetworkAgentInfos. Its current real constructor state is empty. Once an
            // actual agent is inserted, the typed snapshot projection must be paired.
            if owner.networks.has_agents() {
                Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("live NetworkAgent NetworkStateSnapshot projection is unpaired")))
            } else {
                Ok(0)
            }
        });
    match result {
        Ok(count) => complete(output, count, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)),
    }
}
unsafe fn local_policy(
    context: *mut c_void,
    complete: ConnectivityResult,
    output: *mut c_void,
    operation: impl FnOnce(&State) -> binder::Result<()>,
) {
    let result = (*context.cast::<LocalContext>())
        .owner
        .upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
        .and_then(|owner| operation(&owner));
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_metered_allow(
    context: *mut c_void,
    uid: i32,
    add: bool,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    local_policy(context, complete, output, |owner| {
        owner.metered_list(uid, true, add)
    });
}
unsafe extern "C" fn local_metered_deny(
    context: *mut c_void,
    uid: i32,
    add: bool,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    local_policy(context, complete, output, |owner| {
        owner.metered_list(uid, false, add)
    });
}
unsafe extern "C" fn local_uid_firewall(
    context: *mut c_void,
    chain: i32,
    uid: i32,
    rule: i32,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    local_policy(context, complete, output, |owner| {
        owner.set_uid_firewall_rule(chain, uid, rule)
    });
}
unsafe extern "C" fn local_chain_enabled(
    context: *mut c_void,
    chain: i32,
    enabled: bool,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    local_policy(context, complete, output, |owner| {
        owner.set_firewall_chain_enabled(chain, enabled)
    });
}
unsafe extern "C" fn local_replace_chain(
    context: *mut c_void,
    chain: i32,
    uids: *const i32,
    length: usize,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    let slice = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(uids, length)
    };
    local_policy(context, complete, output, |owner| {
        owner.replace_firewall_chain(chain, slice)
    });
}
static LOCAL: ConnectivityManagerLocal = ConnectivityManagerLocal {
    get_network_capabilities:network_capabilities::local_network_capabilities,
    request_network: local_request_network,
    system_ready: local_system_ready,
    get_active_network_info: local_active,
    get_all_network_state_snapshots_count: local_network_state_snapshots_count,
    listen_for_network: local_listen,
    release_network_request: local_release,
    update_metered_allow_list: local_metered_allow,
    update_metered_deny_list: local_metered_deny,
    set_uid_firewall_rule: local_uid_firewall,
    set_firewall_chain_enabled: local_chain_enabled,
    replace_firewall_chain: local_replace_chain,
};

// API: M:android.net.ConnectivityManager#systemReady()
unsafe extern "C" fn local_system_ready(
    context: *mut c_void,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    local_policy(context, complete, output, State::system_ready);
}

/// The actual IConnectivityManager Binder plus the same CS request/permission authorities.
pub struct ConnectivityServiceBinder {
    _owner: Arc<State>,
    binder: SpIBinder,
}
impl ConnectivityServiceBinder {
    /// Creates the Binder only after the enclosing CS constructor has completed every slot;
    /// Host publishes this identity at the original Initializer.onStart position, not here.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        context: NativeApplicationContext,
        app_ops: Option<Arc<NativeContextAppOpsManager>>,
        permission_monitor: Arc<PermissionMonitor>,
        authority: Arc<RequestAuthority>,
        events: Arc<RequestEvents>,
        networks: Arc<LiveNetworkCollections>,
        handler: Handler,
        bpf: Arc<BpfNetMaps>,
    ) -> Self {
        let owner = Arc::new(State {
            context,
            app_ops,
            permission_monitor,
            authority,
            events,
            networks,
            handler,
            bpf,
            service: Mutex::new(Weak::new()),
        });
        let binder = Binder::new(ConnectivityBinder(owner.clone())).as_binder();
        let local = Box::new(LocalContext {
            owner: Arc::downgrade(&owner),
        });
        assert!(
            unsafe {
                attach_interface(
                    &binder,
                    DESCRIPTOR,
                    Box::into_raw(local).cast(),
                    (&LOCAL as *const ConnectivityManagerLocal).cast(),
                    release_local,
                )
            },
            "IConnectivityManager local interface must attach to its Binder"
        );
        Self {
            _owner: owner,
            binder,
        }
    }
    // Finalized inside this service artifact before Initializer publishes the Binder.
    // The lifecycle owner retains the service; the Binder backreference must not form a cycle.
    pub(crate) fn bind_service(&self, service: Weak<ConnectivityServiceProduction>) {
        *self._owner.service.lock().unwrap_or_else(|error| error.into_inner()) = service;
    }

    /// The single Binder identity handed to SystemServer's original publication slot.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }
}
