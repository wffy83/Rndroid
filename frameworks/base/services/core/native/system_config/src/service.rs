// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

//! API-34 SystemConfigService: the original core-service Binder and its reached query path.
//!
//! The immutable SystemConfig generation is shared with Package/User/Permission. This Binder
//! owns no second XML snapshot and is published at the original startCoreServices slot.

use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, Status, StatusCode};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_system_service::SystemService;
use std::ffi::c_void;
use std::sync::{Arc, Once};

use crate::native_system_config::SystemConfig;
use native_framework::native_system_config_manager::{SystemConfigLocal, DESCRIPTOR};

const READ_CARRIER_APP_INFO: &str = "android.permission.READ_CARRIER_APP_INFO";
const GET_RUNTIME_PERMISSIONS: &str = "android.permission.GET_RUNTIME_PERMISSIONS";
const QUERY_ALL_PACKAGES: &str = "android.permission.QUERY_ALL_PACKAGES";

/// SystemConfigService's SystemServiceManager registration and Binder publication.
pub struct SystemConfigLifecycle {
    binder: Binder<SystemConfigBinder>,
}

impl SystemConfigLifecycle {
    /// Retains the process-wide SystemConfig instance and the original system Context.
    pub fn new(owner: Arc<SystemConfig>, context: NativeApplicationContext) -> Arc<Self> {
        let endpoint = Arc::new(SystemConfigEndpoint { owner, context });
        let binder = Binder::new(SystemConfigBinder(endpoint.clone()));
        assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(
            &binder.as_binder(), DESCRIPTOR, Arc::into_raw(endpoint).cast_mut().cast(),
            (&LOCAL as *const SystemConfigLocal).cast(), release_local,
        ) }, "ISystemConfig local interface attaches to its original Binder");
        Arc::new(Self { binder })
    }
}

impl SystemService for SystemConfigLifecycle {
    fn name(&self) -> &'static str {
        "com.android.server.SystemConfigService"
    }

    fn on_start(&self) -> Result<(), String> {
        native_framework::native_framework_service_manager::add_service(
            "system_config",
            self.binder.as_binder(),
        )
        .map_err(|error| error.to_string())
    }
}

struct SystemConfigEndpoint {
    owner: Arc<SystemConfig>,
    context: NativeApplicationContext,
}
struct SystemConfigBinder(Arc<SystemConfigEndpoint>);
impl SystemConfigEndpoint {
    fn system_permission_uids(&self, permission: Option<&str>) -> binder::Result<Vec<i32>> {
        self.context.enforce_calling_or_self_permission(GET_RUNTIME_PERMISSIONS,
            Some("getSystemPermissionUids requires GET_RUNTIME_PERMISSIONS"))?;
        Ok(self.owner.permissions().system_permissions().iter()
            .filter(|(_, permissions)| permission.map_or(false, |name| permissions.contains(name)))
            .map(|(uid, _)| *uid as i32).collect())
    }
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<SystemConfigEndpoint>()));
}
unsafe fn system_permission_uids(
    context: *mut c_void,
    permission: Option<&str>,
) -> binder::Result<Vec<i32>> {
    let endpoint = unsafe { &*context.cast::<SystemConfigEndpoint>() };
    endpoint.system_permission_uids(permission)
}
static LOCAL: SystemConfigLocal = SystemConfigLocal { system_permission_uids };

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method_name = match code {
        1 => "getDisabledUntilUsedPreinstalledCarrierApps",
        2 => "getDisabledUntilUsedPreinstalledCarrierAssociatedApps",
        3 => "getDisabledUntilUsedPreinstalledCarrierAssociatedAppEntries",
        4 => "getSystemPermissionUids",
        5 => "getEnabledComponentOverrides",
        6 => "getDefaultVrComponents",
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.SystemConfigService$1",
        method_name,
        transaction_code: code as i32,
        trace_name: None,
    })
}

extern "C" fn before_header(
    code: u32,
    _input: *const c_void,
    _output: *mut c_void,
    flags: u32,
    _context: *mut c_void,
) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| {
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags)
    })
}

impl Remotable for SystemConfigBinder {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("SystemConfig Binder class initialized") }
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            // The Java AIDL Stub checks trailing data only for methods with an input argument.
            let argument: Option<String> = if code == 4 || code == 5 {
                let argument = match data.read() {
                    Ok(argument) => argument,
                    Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                };
                if data.get_data_position() != data.get_data_size() {
                    return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                }
                argument
            } else {
                None
            };

            if matches!(code, 2 | 3 | 5) {
                // These methods are not on the reached boot consumer path. A known method must
                // fail visibly until its original map/override owner data and Parcel are paired;
                // UNKNOWN_TRANSACTION could make an unversioned Java proxy accept an empty reply.
                let status = Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("Native SystemConfig carrier-associated/component-override query is unfinished"));
                return dispatch.recover_service_failure(&status, reply);
            }

            if code == 4 {
                let uids = match self.0.system_permission_uids(argument.as_deref()) {
                    Ok(uids) => uids,
                    Err(error) => return dispatch.recover_service_failure(&error, reply),
                };
                reply.write(&Status::ok())?;
                reply.write(&uids)?;
                return Ok(());
            }

            let permission = match code {
                1 => (
                    READ_CARRIER_APP_INFO,
                    "getDisabledUntilUsedPreInstalledCarrierApps requires READ_CARRIER_APP_INFO",
                ),
                6 => (
                    QUERY_ALL_PACKAGES,
                    "Caller must hold android.permission.QUERY_ALL_PACKAGES",
                ),
                _ => unreachable!("all known SystemConfig transactions classified"),
            };
            if let Err(error) = self
                .0
                .context
                .enforce_calling_or_self_permission(permission.0, Some(permission.1))
            {
                return dispatch.recover_service_failure(&error, reply);
            }

            reply.write(&Status::ok())?;
            match code {
                1 => {
                    let apps = self
                        .0
                        .owner
                        .disabled_until_used_preinstalled_carrier_apps_in_array_set_order();
                    reply.write(&(apps.len() as i32))?;
                    for app in apps {
                        reply.write(app)?;
                    }
                }
                6 => {
                    let components = self.0.owner.default_vr_components();
                    reply.write(&(components.len() as i32))?;
                    for component in components {
                        reply.write(&1i32)?; // Java writeTypedList element present.
                        reply.write(component.package_name())?;
                        reply.write(component.class_name())?;
                    }
                }
                _ => unreachable!("all implemented SystemConfig transactions classified"),
            }
            Ok(())
        })();
        dispatch.finish(data, reply);
        result
    }
}
