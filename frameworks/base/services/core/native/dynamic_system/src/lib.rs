// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DynamicSystemService constructor and boot-consumed image-state queries. The original
//! installation/GSI request paths are not constructor dependencies and remain unfinished.
#![allow(missing_docs)]
use binder::{Interface, SpIBinder, Status, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPermissionEnforcer};
use native_framework::native_dynamic_system_abi::{DESCRIPTOR, Table, QueryResult, StatusRef};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::{ffi::c_void, sync::{Arc, Once}};

pub struct DynamicSystemService {
    _context: NativeApplicationContext,
    _enforcer: NativeContextPermissionEnforcer,
}
impl DynamicSystemService {
    /// SystemServer supplies its actual SystemContext. Generated Stub's default constructor
    /// fetches that Context's PermissionEnforcer before the subclass assigns mContext.
    /// No gsid lookup, Storage query, worker, callback or systemReady is performed here.
    pub fn new_binder(context: NativeApplicationContext) -> binder::Result<SpIBinder> {
        let enforcer = context.permission_enforcer()?;
        Ok(Arc::new(Self { _context: context, _enforcer: enforcer }).binder())
    }
    fn is_in_use(&self) -> bool {
        native_framework::native_system_properties::get_boolean("ro.gsid.image_running", false)
            .expect("constant SystemProperties key")
    }
    fn is_installed(&self) -> bool {
        let installed = native_framework::native_system_properties::get_boolean("gsid.image_installed", false)
            .expect("constant SystemProperties key");
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "DynamicSystemService",
            &format!("isInstalled(): {installed}"));
        installed
    }
    /// The original host performs ServiceManager.addService after constructing this owner.
    fn binder(self: &Arc<Self>) -> SpIBinder {
        let binder = Binder::new(ServiceBinder(self.clone())).as_binder();
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Arc::from_raw(context.cast::<DynamicSystemService>()));
        }
        assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Arc::into_raw(self.clone()).cast_mut().cast(), (&TABLE as *const Table).cast(), release) },
            "new DynamicSystem Binder must be local");
        binder
    }
}
unsafe extern "C" fn in_use(context: *mut c_void, complete: QueryResult, output: *mut c_void) {
    complete(output, (*context.cast::<DynamicSystemService>()).is_in_use(), StatusRef::OK);
}
unsafe extern "C" fn installed(context: *mut c_void, complete: QueryResult, output: *mut c_void) {
    complete(output, (*context.cast::<DynamicSystemService>()).is_installed(), StatusRef::OK);
}
static TABLE: Table = Table { is_in_use: in_use, is_installed: installed };
struct ServiceBinder(Arc<DynamicSystemService>);
fn endpoint(code: u32) -> Option<Endpoint> {
    let method_name = match code {
        1 => "startInstallation", 2 => "createPartition", 3 => "closePartition",
        4 => "finishInstallation", 5 => "getInstallationProgress", 6 => "abort",
        7 => "isInUse", 8 => "isInstalled", 9 => "isEnabled", 10 => "remove",
        11 => "setEnable", 12 => "setAshmem", 13 => "submitFromAshmem",
        14 => "getAvbPublicKey", 15 => "suggestScratchSize", _ => return None,
    };
    let trace_name = match code {
        7 => Some("AIDL::java::IDynamicSystemService::isInUse::server"),
        8 => Some("AIDL::java::IDynamicSystemService::isInstalled::server"),
        _ => None, // Known unfinished request transactions, never claimed as implemented.
    };
    Some(Endpoint { binder_class: "com.android.server.DynamicSystemService", method_name,
        transaction_code: code as i32, trace_name })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for ServiceBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("DynamicSystemService Binder class") }
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Ok(()) // Original service inherits Binder's empty dump.
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            if !matches!(code, 7 | 8) {
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "DynamicSystemService",
                    &format!("Native IDynamicSystemService transaction {code} not implemented"));
                return Err(StatusCode::UNKNOWN_ERROR);
            }
            // This tree's Java AIDL generator applies enforceNoDataAvail only to methods
            // WITH arguments. These two zero-argument methods ignore trailing data.
            // Both original AIDL methods are RequiresNoPermission; do not introduce a
            // MANAGE_DYNAMIC_SYSTEM check from the client's documentary annotation.
            let value = if code == 7 { self.0.is_in_use() } else { self.0.is_installed() };
            reply.write(&Status::ok())?;
            reply.write(&value)
        })();
        dispatch.finish(data, reply);
        result
    }
}
