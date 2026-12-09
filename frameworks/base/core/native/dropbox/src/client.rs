// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl's DropBoxManager Binder endpoint. The Context owns cache/fetch policy; this
//! client retains only the resolved service interface, as the original manager constructor does.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use binder::unstable_api::{AIBinder, AsNative};
use std::ffi::c_void;
use std::ptr::NonNull;

const DESCRIPTOR: &str = "com.android.internal.os.IDropBoxManagerService";
const ADD_DATA: u32 = 1;
/// The original DropBoxManager text-entry flag; `addText` uses UTF-8 bytes with this bit.
pub const IS_TEXT: i32 = 2;

extern "C" {
    fn native_dropbox_manager_local(service: *mut AIBinder, output: *mut *mut c_void) -> i32;
    fn native_dropbox_manager_local_release(manager: *mut c_void);
    fn native_dropbox_manager_local_add_data(manager: *const c_void,
        tag: *const u16, tag_length: usize, data: *const u8, data_length: usize, flags: i32,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize));
}

enum Service {
    Local(NonNull<c_void>),
    Remote(SpIBinder),
}

/// The original `DropBoxManager` retains an `IDropBoxManagerService` returned by
/// `Stub.asInterface`: a local interface invokes the owner directly, a remote one transacts.
pub struct DropBoxManager(Service);
unsafe impl Send for DropBoxManager {}
unsafe impl Sync for DropBoxManager {}

impl DropBoxManager {
    /// Constructs from the exact Binder returned by ContextImpl's `getServiceOrThrow` fetch.
    /// A same-process Binder selects its generated local interface, not an onTransact proxy.
    pub fn from_binder(mut binder: SpIBinder) -> binder::Result<Self> {
        let mut local = std::ptr::null_mut();
        let result = unsafe { native_dropbox_manager_local(binder.as_native_mut(), &mut local) };
        if result != 0 {
            return Err(binder::Status::from_raw_transaction_error(result, 0));
        }
        Ok(Self(match NonNull::new(local) {
            Some(local) => Service::Local(local),
            None => Service::Remote(binder),
        }))
    }

    /// One original `IDropBoxManagerService.addData` call. The Context-facing manager applies
    /// the Java method's target-SDK/RemoteException catch after this result, not this endpoint.
    pub fn add_data(&self, tag: &str, bytes: &[u8], flags: i32) -> binder::Result<()> {
        match &self.0 {
            Service::Local(local) => {
                unsafe extern "C" fn receive(output: *mut c_void, exception: i32,
                    transaction: i32, specific: i32, message: *const u8, length: usize) {
                    let text = if length == 0 { &[] } else {
                        std::slice::from_raw_parts(message, length)
                    };
                    let result = if exception == 0 { Ok(()) } else {
                        Err(native_binder_death::proxy::project_native_aidl_status(
                            binder::Status::from_ndk_fields(exception, transaction, specific,
                                Some(&String::from_utf8_lossy(text)), None)))
                    };
                    *output.cast::<Option<binder::Result<()>>>() = Some(result);
                }
                let tag: Vec<u16> = tag.to_utf16_vec();
                let mut result = None;
                unsafe { native_dropbox_manager_local_add_data(local.as_ptr(),
                    tag.as_ptr(), tag.len(), bytes.as_ptr(), bytes.len(), flags,
                    (&mut result as *mut Option<binder::Result<()>>).cast(), receive); }
                result.expect("synchronous local DropBoxManager addData")
            }
            Service::Remote(service) => {
                let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                let reply = native_binder_death::proxy::transact_with_descriptor(service,
                    &descriptor, ADD_DATA, 0, true, |mut request| {
                        request.write(tag)?;
                        request.write(bytes)?;
                        request.write(&flags)
                    })?.parcel.expect("synchronous DropBox addData reply");
                native_binder_death::proxy::read_native_aidl_exception(reply.borrowed_ref())
            }
        }
    }

}

impl Drop for DropBoxManager {
    fn drop(&mut self) {
        if let Service::Local(local) = &self.0 {
            unsafe { native_dropbox_manager_local_release(local.as_ptr()) };
        }
    }
}
