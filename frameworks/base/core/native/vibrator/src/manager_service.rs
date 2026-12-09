// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Stub.asInterface query path, with local C ABI and remote Framework proxy.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_framework_binder_client::LocalInterface;
use crate::native_vibrator_manager_abi::{DESCRIPTOR, ManagerTable, StatusRef};
use std::ffi::c_void;

pub(super) struct Service { binder: SpIBinder, local: Option<LocalInterface> }
impl Service {
    pub(super) fn vibrate(&self, uid: i32, display: i32, package: Option<&str>,
        effect: &crate::native_vibration_effect::combined::CombinedVibration, reason: Option<&str>,
        attributes: &crate::native_vibration_attributes::VibrationAttributes, token: &SpIBinder,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy;
        let package = package.map(|value| value.to_utf16_vec());
        let reason = reason.map(|value| value.to_utf16_vec());
        let reply = proxy::transact_with_descriptor_typed(&self.binder, &DESCRIPTOR.to_utf16_vec(),
            7, 0, true, |mut data| {
                proxy::write_int(&mut data, uid)?;
                proxy::write_int(&mut data, display)?;
                proxy::write_string16(&mut data, package.as_deref())?;
                proxy::write_int(&mut data, 1)?; // non-null CombinedVibration
                super::playback_wire::write_combined(&mut data, effect)?;
                proxy::write_int(&mut data, 1)?; // non-null VibrationAttributes
                proxy::write_int(&mut data, attributes.usage())?;
                proxy::write_int(&mut data, attributes.original_audio_usage())?;
                proxy::write_int(&mut data, attributes.flags())?;
                proxy::write_string16(&mut data, reason.as_deref())?;
                proxy::write_strong_binder(&mut data, Some(token))
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous original IVibratorManagerService.vibrate reply");
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(|error| error.failure)
    }
    pub(super) fn cancel(&self, usage_filter: i32, token: &SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // There is no allocating cancel-capable local table in the existing
        // service. Invoke its actual original Binder rather than manufacture a
        // success or interpret the existing info/ids table as another layout.
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 8, 0, true, |mut data| {
                native_binder_death::proxy::write_int(&mut data, usage_filter)?;
                native_binder_death::proxy::write_strong_binder(&mut data, Some(token))
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "IVibratorManagerService cancelVibrate reply absent")))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(|error| error.failure)
    }
    pub(super) fn info(&self, id: i32) -> binder::Result<Option<crate::native_vibrator_info::InfoLease>> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void,
                info: *const crate::native_vibrator_info::InfoLease, status: StatusRef) {
                *output.cast::<Option<binder::Result<Option<crate::native_vibrator_info::InfoLease>>>>() =
                    Some(status.copy_result().map(|()| info.as_ref().cloned()));
            }
            let mut result = None;
            unsafe { (local.table::<ManagerTable>().info)(local.context(), id, receive,
                (&mut result as *mut Option<binder::Result<Option<crate::native_vibrator_info::InfoLease>>>).cast()); }
            return result.expect("synchronous local vibrator info");
        }
        // Current NMS consumer and its published service share system_server. Remote info
        // wire is not yet paired; do not turn this Native gap into a null/unsupported device.
        Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some("Native remote IVibratorManagerService.getVibratorInfo is not paired")))
    }
    pub(super) fn as_interface(binder: Option<SpIBinder>) -> Option<Self> {
        let binder = binder?;
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Some(Self { binder, local })
    }
    pub(super) fn ids(&self) -> binder::Result<Option<Vec<i32>>> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, ids: *const i32, count: usize,
                present: bool, status: StatusRef) {
                *output.cast::<Option<binder::Result<Option<Vec<i32>>>>>() =
                    Some(status.copy_result().map(|()| if present {
                        Some(std::slice::from_raw_parts(ids, count).to_vec())
                    } else { None }));
            }
            let mut result: Option<binder::Result<Option<Vec<i32>>>> = None;
            unsafe { (local.table::<ManagerTable>().ids)(local.context(), receive,
                (&mut result as *mut Option<binder::Result<Option<Vec<i32>>>>).cast()); }
            return result.expect("synchronous local vibrator ids");
        }
        let reply = native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 1, 0, true, |_| Ok(()))?
            .parcel.expect("synchronous vibrator ids reply");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::create_int_array(reply.borrowed_ref()))
    }
}
