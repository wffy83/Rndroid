// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_void;
use std::ptr::NonNull;

pub(in crate::usb_port_current_path) const STATUS_SUCCESS: i32 = 0;
pub(in crate::usb_port_current_path) const STATUS_FUNCTIONS_APPLIED: i32 = 2;
pub(in crate::usb_port_current_path) const HAL_NOT_DECLARED: i32 = 3;

#[repr(C)]
pub(in crate::usb_port_current_path) struct Callbacks {
    pub(in crate::usb_port_current_path) context: *mut c_void,
    pub(in crate::usb_port_current_path) current_functions: unsafe extern "C" fn(*mut c_void, i64, i32, i64),
    pub(in crate::usb_port_current_path) set_functions: unsafe extern "C" fn(*mut c_void, i64, i32, i64, u8),
    pub(in crate::usb_port_current_path) service_died: unsafe extern "C" fn(*mut c_void),
    pub(in crate::usb_port_current_path) release_context: unsafe extern "C" fn(*mut c_void),
}

extern "C" {
    fn native_usb_gadget_connect(callbacks: Callbacks, out_status: *mut i32) -> *mut c_void;
    fn native_usb_gadget_release(connection: *mut c_void);
    fn native_usb_gadget_get_current_functions(connection: *mut c_void, transaction_id: i64)
        -> i32;
    fn native_usb_gadget_set_current_functions(
        connection: *mut c_void,
        functions: i64,
        timeout_millis: i64,
        transaction_id: i64,
        request: i64,
        charging: u8,
    ) -> i32;
}

pub(in crate::usb_port_current_path) struct GadgetConnection(NonNull<c_void>);

unsafe impl Send for GadgetConnection {}
unsafe impl Sync for GadgetConnection {}

impl GadgetConnection {
    pub(in crate::usb_port_current_path) unsafe fn connect(callbacks: Callbacks) -> Result<Option<Self>, String> {
        let mut status = 0;
        let connection = native_usb_gadget_connect(callbacks, &mut status);
        match (NonNull::new(connection), status) {
            (Some(connection), 0) => Ok(Some(Self(connection))),
            (None, HAL_NOT_DECLARED) => Ok(None),
            (None, status) => Err(format!(
                "USB Gadget AIDL connection failed with status {status}"
            )),
            (Some(connection), status) => {
                native_usb_gadget_release(connection.as_ptr());
                Err(format!(
                    "USB Gadget AIDL returned handle with status {status}"
                ))
            }
        }
    }

    pub(in crate::usb_port_current_path) fn get_current_functions(&self, transaction_id: i64) -> Result<(), String> {
        let status =
            unsafe { native_usb_gadget_get_current_functions(self.0.as_ptr(), transaction_id) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "getCurrentUsbFunctions failed with status {status}"
            ))
        }
    }

    pub(in crate::usb_port_current_path) fn set_current_functions(
        &self,
        functions: i64,
        timeout_millis: i64,
        transaction_id: i64,
        request: u64,
        charging: bool,
    ) -> Result<(), String> {
        let status = unsafe {
            native_usb_gadget_set_current_functions(
                self.0.as_ptr(),
                functions,
                timeout_millis,
                transaction_id,
                request as i64,
                u8::from(charging),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "setCurrentUsbFunctions failed with status {status}"
            ))
        }
    }
}

impl Drop for GadgetConnection {
    fn drop(&mut self) {
        unsafe { native_usb_gadget_release(self.0.as_ptr()) }
    }
}
