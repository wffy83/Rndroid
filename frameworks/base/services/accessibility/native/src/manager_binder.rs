// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IAccessibilityManager transactions used by the Framework window and client paths.
use super::{AccessibilityManagerService, Caller, Result, ui_automation::ServiceInfo};
use binder::{
    StatusCode,
    binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, InterfaceClass, Remotable, TransactionCode},
};
use native_framework::{
    native_accessibility_manager::{AccessibilityEvent, WindowAttributes},
    native_binder_death::proxy::{self, read_int, read_strong_binder},
    native_binder_failure_sdk::{enforce_no_data_avail, recover_callback_failure, status_to_callback_failure},
    native_framework_binder_dispatch_client::{self as trace_dispatch, Endpoint, Transaction},
};
use std::{ffi::c_void, sync::{Arc, Once}};

pub(super) struct ManagerBinder(pub(super) Arc<AccessibilityManagerService>);

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    macro_rules! selected {
        ($($code:literal => $name:literal),+ $(,)?) => {
            match code.checked_sub(FIRST_CALL_TRANSACTION)? {
                $($code => ($name, concat!("AIDL::java::IAccessibilityManager::", $name, "::server")),)+
                _ => return None,
            }
        };
    }
    let (method_name, trace_name) = selected! {
        0 => "interrupt",
        1 => "sendAccessibilityEvent",
        2 => "addClient",
        3 => "removeClient",
        4 => "getInstalledAccessibilityServiceList",
        5 => "getEnabledAccessibilityServiceList",
        6 => "addAccessibilityInteractionConnection",
        7 => "removeAccessibilityInteractionConnection",
        9 => "registerUiTestAutomationService",
        10 => "unregisterUiTestAutomationService",
        11 => "getWindowToken",
        17 => "getAccessibilityWindowId",
        18 => "getRecommendedTimeoutMillis",
        22 => "associateEmbeddedHierarchy",
        23 => "disassociateEmbeddedHierarchy",
        24 => "getFocusStrokeWidth",
        25 => "getFocusColor",
        30 => "setAccessibilityWindowAttributes",
    };
    Some(Endpoint { binder_class: "com.android.server.accessibility.AccessibilityManagerService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}

// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| trace_dispatch::preopen(entry, flags))
}

impl Remotable for ManagerBinder {
    fn get_descriptor() -> &'static str { "android.view.accessibility.IAccessibilityManager" }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            trace_dispatch::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IAccessibilityManager Binder class") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> std::result::Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut transaction = Transaction::enter(entry)?;
        if let Err(original) = self.dispatch(code - FIRST_CALL_TRANSACTION, data, reply) {
            // The original Binder session decides one-way reporting and synchronous reply recovery.
            match unsafe { recover_callback_failure(transaction.platform_session(), original, reply) } {
                Ok(result) => result?,
                Err(original) => std::panic::panic_any(original),
            }
        }
        transaction.finish(data, reply);
        Ok(())
    }

    fn on_dump(&self, output: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> {
        self.0.dump(output).map_err(|_| StatusCode::UNKNOWN_ERROR)
    }
}

fn required<T>(argument: Option<T>) -> Result<T> {
    argument.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn write<T: binder::binder_impl::Serialize + ?Sized>(reply: &mut BorrowedParcel<'_>, value: &T)
    -> Result<()> {
    proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
    reply.write(value).map_err(|status| status_to_callback_failure(status.into()))
}

fn write_success(reply: &mut BorrowedParcel<'_>) -> Result<()> {
    proxy::write_no_exception(reply).map_err(status_to_callback_failure)
}

impl ManagerBinder {
    fn dispatch(&self, offset: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<()> {
        let owner = &self.0;
        match offset {
            0 => {
                let user = read_int(data);
                enforce_no_data_avail(data)?;
                owner.interrupt(user)
            }
            1 => {
                let event = (read_int(data) != 0).then(|| AccessibilityEvent::read_from_parcel(data)).transpose()?;
                let user = read_int(data);
                enforce_no_data_avail(data)?;
                owner.send_event(required(event)?, user)
            }
            2 | 3 => {
                let client = read_strong_binder(data);
                let user = read_int(data);
                enforce_no_data_avail(data)?;
                if offset == 2 { write(reply, &owner.add_client(client, user)?) }
                else { write(reply, &i32::from(owner.remove_client(client.as_ref(), user)?)) }
            }
            4 | 5 => {
                let feedback = (offset == 5).then(|| read_int(data));
                let user = read_int(data);
                enforce_no_data_avail(data)?;
                let infos = match feedback {
                    Some(mask) => owner.enabled_service_infos(mask, user)?,
                    None => owner.installed_service_infos(user)?,
                };
                write_success(reply)?;
                let size = i32::try_from(infos.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                let write_int = |reply: &mut BorrowedParcel<'_>, value| {
                    proxy::write_int(reply, value).map_err(status_to_callback_failure)
                };
                write_int(reply, size)?;
                for (info, resolve) in infos {
                    write_int(reply, 1)?;
                    info.write(reply, Some(&resolve))?;
                }
                Ok(())
            }
            6 => {
                let window = read_strong_binder(data);
                let leash = read_strong_binder(data);
                let connection = read_strong_binder(data);
                let package = proxy::read_string16_original(data)?;
                let user = read_int(data);
                enforce_no_data_avail(data)?;
                write(reply, &owner.windows.add_interaction_connection(
                    required(window)?, required(leash)?, required(connection)?, package, user)?)
            }
            7 => {
                let window = read_strong_binder(data);
                enforce_no_data_avail(data)?;
                owner.windows.remove_interaction_connection(&required(window)?)?;
                write_success(reply)
            }
            9 => {
                let token = read_strong_binder(data);
                let client = read_strong_binder(data);
                let info = (read_int(data) != 0).then(|| ServiceInfo::read(data)).transpose()?;
                let _user = read_int(data);
                let flags = read_int(data);
                enforce_no_data_avail(data)?;
                owner.security.enforce_calling_permission(Caller::capture(),
                    "android.permission.RETRIEVE_WINDOW_CONTENT", "registerUiTestAutomationService")?;
                owner.register_automation(token, client, info, flags)?;
                write_success(reply)
            }
            10 => {
                let client = read_strong_binder(data);
                enforce_no_data_avail(data)?;
                owner.unregister_automation(client.as_ref())?;
                write_success(reply)
            }
            11 => {
                let id = read_int(data);
                let user = read_int(data);
                enforce_no_data_avail(data)?;
                let token = owner.window_token(id, user)?;
                write_success(reply)?;
                proxy::write_strong_binder(reply, token.as_ref()).map_err(status_to_callback_failure)
            }
            17 => {
                let token = read_strong_binder(data);
                enforce_no_data_avail(data)?;
                write(reply, &owner.window_id(token.as_ref())?)
            }
            18 => write(reply, &owner.recommended_timeout()),
            22 => {
                let host = read_strong_binder(data);
                let embedded = read_strong_binder(data);
                enforce_no_data_avail(data)?;
                let _monitor = owner.monitor.enter();
                owner.windows.associate_embedded_hierarchy_locked(required(host)?, required(embedded)?);
                write_success(reply)
            }
            23 => {
                let token = read_strong_binder(data);
                enforce_no_data_avail(data)?;
                let _monitor = owner.monitor.enter();
                owner.windows.disassociate_embedded_hierarchy_locked(&required(token)?);
                write_success(reply)
            }
            24 => write(reply, &owner.focus_appearance().focus_width),
            25 => write(reply, &owner.focus_appearance().focus_color),
            30 => {
                let display = read_int(data);
                let window = read_int(data);
                let user = read_int(data);
                let attributes = (read_int(data) != 0).then(|| WindowAttributes::read_from_parcel(data)).transpose()?;
                enforce_no_data_avail(data)?;
                owner.windows.set_window_attributes(display, window, user, attributes)
            }
            _ => unreachable!("selected IAccessibilityManager transaction"),
        }
    }
}
