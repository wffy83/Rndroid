// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed query results across TelecomManager's process-shared DSO boundary.
use std::ffi::c_void;

#[repr(C)]
pub struct Text {
    pub data: *const u16,
    pub length: usize,
    pub present: bool,
}
#[repr(C)]
pub struct Account {
    pub package: Text,
    pub class: Text,
    pub id: Text,
    pub user: i32,
}
#[repr(C)]
pub struct Status {
    pub exception: i32,
    pub transaction: i32,
    pub service: i32,
    pub message: *const u8,
    pub message_length: usize,
}
impl Status {
    #[cfg(any(feature = "owner", native_framework_libcore))]
    pub fn ok() -> Self {
        Self { exception: 0, transaction: 0, service: 0,
            message: std::ptr::null(), message_length: 0 }
    }
    #[cfg(any(feature = "owner", native_framework_libcore))]
    pub fn from_failure(error: &native_binder_death::BinderFailure) -> Self {
        Self { exception: error.exception_code, transaction: error.transaction_error,
            service: error.service_specific_error, message: error.message.as_ptr(),
            message_length: error.message.len() }
    }
    /// Copies a status into the receiving allocation domain.
    /// # Safety
    /// The paired transport must keep the message live for message_length bytes.
    pub unsafe fn failure(&self) -> native_binder_death::BinderFailure {
        let message = if self.message_length == 0 { &[] }
            else { std::slice::from_raw_parts(self.message, self.message_length) };
        native_binder_death::BinderFailure { exception_code: self.exception,
            transaction_error: self.transaction, service_specific_error: self.service,
            message: String::from_utf8_lossy(message).into_owned() }
    }
}
pub type Receive = unsafe extern "C" fn(*mut c_void, *const Status, *const Account);

/// Borrowed complete ComponentName, live only during the synchronous API result callback.
#[repr(C)]
pub struct Component {
    pub package: Text,
    pub class: Text,
}
pub type ComponentReceive = unsafe extern "C" fn(*mut c_void, *const Component);
