// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The NMS-selected INetd proxy and its original generated AIDL status fields.
use binder::SpIBinder;
use std::error::Error;
use std::ffi::c_void;
use std::fmt;

#[derive(Clone)]
pub struct Netd {
    binder: SpIBinder,
}
impl Netd {
    pub fn new(binder: SpIBinder) -> Self {
        Self { binder }
    }
    fn call(
        &self,
        operation: i32,
        first: i32,
        second: i32,
        bytes: i64,
        name: &str,
    ) -> Result<bool, NetdCallError> {
        let mut answer = false;
        let mut exception = 0;
        let mut service_error = 0;
        let mut transport_status = 0;
        let mut description = String::new();
        unsafe {
            native_network_management_netd_call(
                self.binder.as_raw().cast(),
                operation,
                first,
                second,
                bytes,
                name.as_ptr(),
                name.len(),
                &mut answer,
                &mut exception,
                &mut service_error,
                &mut transport_status,
                (&mut description as *mut String).cast(),
                describe,
            );
        }
        if exception == 0 {
            Ok(answer)
        } else {
            Err(NetdCallError {
                exception,
                service_error,
                transport_status,
                description,
            })
        }
    }
    pub fn bandwidth_enable_data_saver(&self, enabled: bool) -> Result<bool, NetdCallError> {
        self.call(1, i32::from(enabled), 0, 0, "")
    }
    pub fn firewall_set_type(&self, kind: i32) -> Result<(), NetdCallError> {
        self.call(2, kind, 0, 0, "").map(|_| ())
    }
    pub fn bandwidth_set_interface_quota(
        &self,
        interface: &str,
        bytes: i64,
    ) -> Result<(), NetdCallError> {
        self.call(5, 0, 0, bytes, interface).map(|_| ())
    }
    pub fn bandwidth_remove_interface_quota(&self, interface: &str) -> Result<(), NetdCallError> {
        self.call(6, 0, 0, 0, interface).map(|_| ())
    }
    pub fn strict_uid_cleartext_penalty(
        &self,
        uid: i32,
        penalty: i32,
    ) -> Result<(), NetdCallError> {
        self.call(10, uid, penalty, 0, "").map(|_| ())
    }
}

#[derive(Debug)]
pub struct NetdCallError {
    exception: i32,
    service_error: i32,
    transport_status: i32,
    description: String,
}
impl NetdCallError {
    /// Preserve original generated proxy status, including service/transport numbers.
    pub fn status(&self) -> binder::Status {
        binder::Status::from_ndk_fields(
            self.exception,
            self.transport_status,
            self.service_error,
            Some(&self.description),
            None,
        )
    }
    /// Original NMS setDataSaverModeEnabled catches RemoteException and returns false.
    pub fn is_remote_exception(&self) -> bool {
        self.exception == -129
    }
}
impl fmt::Display for NetdCallError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            output,
            "INetd exception={} service={} transport={}: {}",
            self.exception, self.service_error, self.transport_status, self.description
        )
    }
}
impl Error for NetdCallError {}

unsafe extern "C" fn describe(context: *mut c_void, bytes: *const u8, length: usize) {
    *context.cast::<String>() =
        String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned();
}
extern "C" {
    #[allow(clippy::too_many_arguments)] // Original generated INetd parameter/status set.
    fn native_network_management_netd_call(
        netd: *mut c_void,
        operation: i32,
        first: i32,
        second: i32,
        bytes: i64,
        name: *const u8,
        name_length: usize,
        result: *mut bool,
        exception: *mut i32,
        service_error: *mut i32,
        transport_status: *mut i32,
        description_context: *mut c_void,
        describe: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
}
