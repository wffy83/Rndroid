// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NMS listener: parse value objects on netd Binder ingress, then post ten events to
//! the fresh Handler on FgThread. Strict cleartext is the one direct AMS callback.
use binder::SpIBinder;
use native_connectivity_ip_prefix_client::IpPrefix;
use native_connectivity_link_address_client::LinkAddress;
use native_connectivity_route_info_client::RouteInfo;
use native_framework::native_handler_runtime::CallbackFailure;
use std::error::Error;
use std::ffi::c_void;
use std::fmt;
use std::sync::Arc;

/// The original posted callback payloads retain their real framework value owner objects.
pub enum NetdEvent {
    Activity {
        active: bool,
        label: i32,
        timestamp_ns: i64,
        uid: i32,
    },
    Limit {
        name: String,
        interface: String,
    },
    Dns {
        interface: String,
        lifetime: i64,
        servers: Vec<String>,
    },
    AddressUpdated {
        interface: String,
        address: LinkAddress,
    },
    AddressRemoved {
        interface: String,
        address: LinkAddress,
    },
    InterfaceAdded(String),
    InterfaceRemoved(String),
    InterfaceChanged {
        interface: String,
        up: bool,
    },
    LinkStateChanged {
        interface: String,
        up: bool,
    },
    Route {
        updated: bool,
        route: RouteInfo,
    },
    StrictCleartext {
        uid: i32,
        hex: String,
    },
}

type EventCallback = dyn Fn(NetdEvent) -> Result<(), CallbackFailure> + Send + Sync;
pub struct NetdListener {
    callback: Arc<EventCallback>,
}
impl NetdListener {
    pub fn new(callback: Arc<EventCallback>) -> Arc<Self> {
        Arc::new(Self { callback })
    }
    /// Same NetdService-selected Binder, generated AIDL asInterface local/proxy decision and
    /// original registration catch boundary. The Binder itself retains this listener on success.
    pub fn register(&self, netd: &SpIBinder) -> Result<(), RegistrationError> {
        let callbacks = NativeCallbacks {
            owner: self as *const Self as *const c_void,
            retain,
            release,
            event,
            report_failure,
        };
        let mut exception = 0;
        let mut service_error = 0;
        let mut transport_status = 0;
        let mut description = String::new();
        unsafe {
            native_network_management_register_netd_listener(
                netd.as_raw().cast(),
                callbacks,
                &mut exception,
                &mut service_error,
                &mut transport_status,
                (&mut description as *mut String).cast(),
                describe,
            );
        }
        if exception == 0 {
            Ok(())
        } else {
            Err(RegistrationError {
                exception,
                service_error,
                transport_status,
                description,
            })
        }
    }
}

/// Generated AIDL exception category and original service/transport codes.
#[derive(Debug)]
pub struct RegistrationError {
    exception: i32,
    service_error: i32,
    transport_status: i32,
    description: String,
}
impl RegistrationError {
    /// Only original RemoteException and ServiceSpecificException are caught by NMS.create().
    pub fn is_constructor_caught(&self) -> bool {
        matches!(self.exception, -129 | -8)
    }
}
impl fmt::Display for RegistrationError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            output,
            "INetd.registerUnsolicitedEventListener exception={} service={} \
            transport={}: {}",
            self.exception, self.service_error, self.transport_status, self.description
        )
    }
}
impl Error for RegistrationError {}

#[repr(C)]
struct View {
    data: *const u8,
    size: usize,
}
#[repr(C)]
struct NativeEvent {
    kind: i32,
    flag: bool,
    first_number: i32,
    second_number: i32,
    timestamp: i64,
    first: View,
    second: View,
    third: View,
    list: *const View,
    list_size: usize,
}
#[repr(C)]
struct NativeCallbacks {
    owner: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    event: unsafe extern "C" fn(*const c_void, *const NativeEvent) -> *mut c_void,
    report_failure: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
}
extern "C" {
    fn native_network_management_register_netd_listener(
        netd: *mut c_void,
        callbacks: NativeCallbacks,
        exception: *mut i32,
        service_error: *mut i32,
        transport_status: *mut i32,
        description_context: *mut c_void,
        describe: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn native_framework_binder_dispatch_platform_report_exception(
        session: *mut c_void,
        original: *const c_void,
        remote_exception: bool,
    ) -> bool;
}
unsafe extern "C" fn describe(context: *mut c_void, bytes: *const u8, length: usize) {
    *context.cast::<String>() =
        String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned();
}
unsafe extern "C" fn retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<NetdListener>());
}
unsafe extern "C" fn release(owner: *const c_void) {
    Arc::decrement_strong_count(owner.cast::<NetdListener>());
}
unsafe fn text(view: &View) -> Result<String, CallbackFailure> {
    let bytes = if view.size == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(view.data, view.size)
    };
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(CallbackFailure::new)
}
fn parse(input: &NativeEvent) -> Result<NetdEvent, CallbackFailure> {
    let first = || unsafe { text(&input.first) };
    let second = || unsafe { text(&input.second) };
    let third = || unsafe { text(&input.third) };
    match input.kind {
        0 => Ok(NetdEvent::Activity {
            active: input.flag,
            label: input.first_number,
            timestamp_ns: input.timestamp,
            uid: input.second_number,
        }),
        1 => Ok(NetdEvent::Limit {
            name: first()?,
            interface: second()?,
        }),
        2 => {
            let list = if input.list_size == 0 {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(input.list, input.list_size) }
            };
            let servers = list
                .iter()
                .map(|view| unsafe { text(view) })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(NetdEvent::Dns {
                interface: first()?,
                lifetime: input.timestamp,
                servers,
            })
        }
        3 | 4 => {
            let address =
                LinkAddress::from_string(&first()?, input.first_number, input.second_number)
                    .map_err(|error|error.into_callback_failure())?;
            let interface = second()?;
            if input.kind == 3 {
                Ok(NetdEvent::AddressUpdated { interface, address })
            } else {
                Ok(NetdEvent::AddressRemoved { interface, address })
            }
        }
        5 => Ok(NetdEvent::InterfaceAdded(first()?)),
        6 => Ok(NetdEvent::InterfaceRemoved(first()?)),
        7 => Ok(NetdEvent::InterfaceChanged {
            interface: first()?,
            up: input.flag,
        }),
        8 => Ok(NetdEvent::LinkStateChanged {
            interface: first()?,
            up: input.flag,
        }),
        9 => {
            let destination = IpPrefix::from_string(&first()?).map_err(CallbackFailure::new)?;
            let gateway = second()?;
            let interface = third()?;
            let route = RouteInfo::new(
                &destination,
                if gateway.is_empty() {
                    None
                } else {
                    Some(&gateway)
                },
                Some(&interface),
                1,
                0,
            )
            .map_err(|error|error.into_callback_failure())?;
            Ok(NetdEvent::Route {
                updated: input.flag,
                route,
            })
        }
        10 => Ok(NetdEvent::StrictCleartext {
            uid: input.first_number,
            hex: first()?,
        }),
        _ => Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Unknown NMS netd unsolicited event",
        ))),
    }
}
unsafe extern "C" fn event(owner: *const c_void, raw: *const NativeEvent) -> *mut c_void {
    let callback = &(*owner.cast::<NetdListener>()).callback;
    parse(&*raw)
        .and_then(|event| callback(event))
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn report_failure(session: *mut c_void, handle: *mut c_void) -> bool {
    let failure = CallbackFailure::from_owned_handle(handle);
    let description = failure.to_string();
    let status = native_framework::native_binder_death::failure::callback_failure_to_status(failure);
    let original = status
        .local_exception()
        .map_or(std::ptr::null(), |exception| {
            exception as *const _ as *const c_void
        });
    let caught =
        native_framework_binder_dispatch_platform_report_exception(session, original, false);
    if !caught {
        native_framework::native_log_output::error(
            native_framework::native_log_output::MAIN,
            "NetworkManagement",
            &format!("Netd unsolicited callback uncaught: {description}"),
        );
    }
    caught
}
