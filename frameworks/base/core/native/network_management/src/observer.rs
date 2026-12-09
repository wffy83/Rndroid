// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original oneway INetworkManagementEventObserver transactions, not an NMS-local callback map.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{
    Binder, BorrowedParcel, IBinderInternal, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_connectivity_link_address_client::LinkAddress;
use native_connectivity_route_info_client::RouteInfo;
use native_context_abi::StatusRef;
use native_framework_binder_client::LocalInterface;
use std::ffi::c_void;
use std::sync::{Arc, Once};

const DESCRIPTOR: &str = "android.net.INetworkManagementEventObserver";

/// Original BaseNetworkObserver Stub has no-op methods except an overriding limitReached.
/// The callback runs synchronously on the NMS FgThread for the local system_server instance.
pub type ObserverComplete = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Borrowed same-process callback table for the original `BaseNetworkObserver` local interface.
#[repr(C)]
pub struct BaseNetworkObserverLocal {
    /// UTF-16 pointers are borrowed for this call; null pointer represents a null Java String.
    pub limit_reached: unsafe extern "C" fn(
        *mut c_void,
        *const u16,
        usize,
        *const u16,
        usize,
        *mut c_void,
        ObserverComplete,
    ),
}

struct ObserverSource {
    context: *mut c_void,
    table: &'static BaseNetworkObserverLocal,
    release: unsafe extern "C" fn(*mut c_void),
}
// The originating NPMS owner guarantees its callback/context permit Binder-thread ingress;
// release always runs through that same owner callback, never a consumer-side Rust drop.
unsafe impl Send for ObserverSource {}
unsafe impl Sync for ObserverSource {}
impl Drop for ObserverSource {
    fn drop(&mut self) {
        unsafe { (self.release)(self.context) }
    }
}

struct BaseObserverBinder {
    _source: Arc<ObserverSource>,
}
impl Interface for BaseObserverBinder {}
impl Remotable for BaseObserverBinder {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        unsafe { CLASS.expect("BaseNetworkObserver Binder class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        _: &BorrowedParcel<'_>,
        _: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        // This original BaseNetworkObserver is registered with NMS in the same process and
        // reached through queryLocalInterface. Remote inbound decoding of its typed-object
        // no-op methods is not a current consumer; do not report a partial decode as success.
        if (FIRST_CALL_TRANSACTION..=FIRST_CALL_TRANSACTION + 10).contains(&code) {
            Err(StatusCode::INVALID_OPERATION)
        } else {
            Err(StatusCode::UNKNOWN_TRANSACTION)
        }
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // BaseNetworkObserver does not override Binder.dump; Binder's default is empty.
        Ok(())
    }
}

unsafe extern "C" fn local_limit_reached(
    context: *mut c_void,
    name: *const u16,
    name_len: usize,
    interface: *const u16,
    interface_len: usize,
    output: *mut c_void,
    complete: ObserverComplete,
) {
    let source = &*context.cast::<Arc<ObserverSource>>();
    (source.table.limit_reached)(
        source.context,
        name,
        name_len,
        interface,
        interface_len,
        output,
        complete,
    );
}
unsafe extern "C" fn release_local_source(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<ObserverSource>>()));
}
static BASE_OBSERVER_LOCAL: BaseNetworkObserverLocal = BaseNetworkObserverLocal {
    limit_reached: local_limit_reached,
};

/// Original `BaseNetworkObserver` Binder identity used by NPMS's AlertObserver subclass.
pub struct BaseNetworkObserver {
    binder: SpIBinder,
}
impl BaseNetworkObserver {
    /// Constructs the one Binder and its same-process local interface. Ownership of `context`
    /// transfers even if attachment fails; the Binder retains it until its last release.
    /// # Safety
    /// The context and callback must be Send+Sync, not unwind through C, and remain valid until
    /// `release` runs in their originating image. Callback text is borrowed only during the call.
    pub unsafe fn new(
        context: *mut c_void,
        table: &'static BaseNetworkObserverLocal,
        release: unsafe extern "C" fn(*mut c_void),
    ) -> Result<Self, StatusCode> {
        let source = Arc::new(ObserverSource { context, table, release });
        let binder = Binder::new(BaseObserverBinder { _source: source.clone() }).as_binder();
        let local_source = Box::into_raw(Box::new(source));
        if !native_framework_binder_client::attach_interface(
            &binder,
            DESCRIPTOR,
            local_source.cast(),
            (&BASE_OBSERVER_LOCAL as *const BaseNetworkObserverLocal).cast(),
            release_local_source,
        ) {
            return Err(StatusCode::INVALID_OPERATION);
        }
        Ok(Self { binder })
    }

    /// The same Binder retained by NMS RemoteCallbackList and NPMS's field.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }
}

/// Original callback payload, retaining address and route objects through the oneway send.
pub enum ObserverEvent<'a> {
    /// Interface administrative status changed.
    Status(&'a str, bool),
    /// Interface link state changed.
    LinkState(&'a str, bool),
    /// Interface was added.
    Added(&'a str),
    /// Interface was removed.
    Removed(&'a str),
    /// An interface address was added or updated.
    AddressUpdated(&'a str, &'a LinkAddress),
    /// An interface address was removed.
    AddressRemoved(&'a str, &'a LinkAddress),
    /// An interface quota limit was reached.
    Limit(&'a str, Option<&'a str>),
    /// Interface data activity changed.
    Activity(i32, bool, i64, i32),
    /// DNS server information changed.
    Dns(&'a str, i64, &'a [String]),
    /// A route was added or updated.
    RouteUpdated(&'a RouteInfo),
    /// A route was removed.
    RouteRemoved(&'a RouteInfo),
}

/// Sends the original generated AIDL oneway callback. Java AIDL's typed-object marker is an
/// int before LinkAddress/RouteInfo.writeToParcel; no service-local value serialization copy.
pub fn notify_observer(observer: &SpIBinder, event: &ObserverEvent<'_>) -> binder::Result<()> {
    if let Some(local) = LocalInterface::query(observer, DESCRIPTOR) {
        // BaseNetworkObserver's remaining ten methods are concrete no-ops. The NPMS override
        // must run here, on NMS's Handler thread, without an oneway Binder round-trip.
        if let ObserverEvent::Limit(name, interface) = event {
            unsafe extern "C" fn complete(output: *mut c_void, status: StatusRef) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let name = name.to_utf16_vec();
            let interface = interface.map(|value| value.to_utf16_vec());
            let (interface_data, interface_length) = interface.as_ref().map_or(
                (std::ptr::null(), 0),
                |value| (value.as_ptr(), value.len()),
            );
            let mut result = None;
            unsafe {
                (local.table::<BaseNetworkObserverLocal>().limit_reached)(
                    local.context(),
                    name.as_ptr(),
                    name.len(),
                    interface_data,
                    interface_length,
                    (&mut result as *mut Option<binder::Result<()>>).cast(),
                    complete,
                );
            }
            return result.expect("local BaseNetworkObserver limitReached reply");
        }
        return Ok(());
    }
    let code = match event {
        ObserverEvent::Status(..) => 0,
        ObserverEvent::LinkState(..) => 1,
        ObserverEvent::Added(..) => 2,
        ObserverEvent::Removed(..) => 3,
        ObserverEvent::AddressUpdated(..) => 4,
        ObserverEvent::AddressRemoved(..) => 5,
        ObserverEvent::Limit(..) => 6,
        ObserverEvent::Activity(..) => 7,
        ObserverEvent::Dns(..) => 8,
        ObserverEvent::RouteUpdated(..) => 9,
        ObserverEvent::RouteRemoved(..) => 10,
    };
    observer
        .transact(FIRST_CALL_TRANSACTION + code, FLAG_ONEWAY, |mut data| {
            write_event(&mut data, event)
        })
        .map(|_| ())
        .map_err(Status::from)
}

fn write_event(data: &mut BorrowedParcel<'_>, event: &ObserverEvent<'_>) -> Result<(), StatusCode> {
    match event {
        ObserverEvent::Status(name, up) | ObserverEvent::LinkState(name, up) => {
            data.write(*name)?;
            data.write(up)
        }
        ObserverEvent::Added(name) | ObserverEvent::Removed(name) => data.write(*name),
        ObserverEvent::AddressUpdated(name, address)
        | ObserverEvent::AddressRemoved(name, address) => {
            data.write(*name)?;
            data.write(&1i32)?;
            address.write_to_parcel(data)
        }
        ObserverEvent::Limit(name, interface) => {
            data.write(*name)?;
            data.write(&interface.map(str::to_owned))
        }
        ObserverEvent::Activity(transport, active, timestamp, uid) => {
            data.write(transport)?;
            data.write(active)?;
            data.write(timestamp)?;
            data.write(uid)
        }
        ObserverEvent::Dns(interface, lifetime, servers) => {
            data.write(*interface)?;
            data.write(lifetime)?;
            data.write(&servers.to_vec())
        }
        ObserverEvent::RouteUpdated(route) | ObserverEvent::RouteRemoved(route) => {
            data.write(&1i32)?;
            route.write_to_parcel(data)
        }
    }
}
