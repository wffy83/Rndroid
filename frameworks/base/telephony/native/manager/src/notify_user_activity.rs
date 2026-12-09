// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TelephonyManager user-activity notification, compiled only into Framework.
//! The APP-facing current-path crate keeps its existing stateless C facade.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::Status;
use native_telephony_query_aidl::aidl::com::android::internal::telephony::ITelephony::ITelephony;

/// Original TelephonyManager.notifyUserActivity, using getITelephony's same
/// nullable cache and the original oneway call. Only RemoteException is caught.
pub fn notify_user_activity() -> Result<(), native_handler_runtime::CallbackFailure> {
    use native_binder_death::failure::status_to_callback_failure;
    let result = (|| {
        let Some(service) = crate::native_telephony_service_handles::phone_service_original()?
            else { return Ok(()); };
        if !service.is_remote() {
            use native_telephony_query_aidl::aidl::com::android::internal::telephony::
                ITelephony::BnTelephony;
            let local: binder::binder_impl::Binder<BnTelephony> = service.try_into()
                .map_err(|_| Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("ITelephony local interface from another image is not paired")))
                .map_err(status_to_callback_failure)?;
            return local.userActivity().map_err(status_to_callback_failure);
        }
        // Original API-34 offset 286, ONEWAY and no reply/remote descriptor probe.
        // Unversioned Java AIDL ignores transact(false); do not add a rejection.
        let descriptor: Vec<u16> = "com.android.internal.telephony.ITelephony".to_utf16_vec();
        native_binder_death::proxy::transact_with_descriptor(&service, &descriptor,
            binder::binder_impl::FIRST_CALL_TRANSACTION + 286,
            binder::binder_impl::FLAG_ONEWAY, false, |_data| Ok(()))
            .map_err(status_to_callback_failure)?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(()),
        Err(original) if native_binder_death::is_remote_callback_failure(&original) => {
            // This borrowed projection releases its temporary acquisition before
            // returning; original retains the same Throwable/code through Log.w.
            let readout = native_throwable_sdk::borrowed_readout(&original)
                .ok_or_else(|| original.clone())?;
            let description = unsafe { readout.root().and_then(|root| root.description.as_ref()) }
                .ok_or_else(|| original.clone())?;
            let message = description.nullable_message().map_err(|code| {
                if code == 2 { native_throwable_sdk::out_of_memory_failure() }
                else { original.clone() }
            })?;
            let mut text: Vec<u16> = "notifyUserActivity exception: ".to_utf16_vec();
            match message { Some(message) => text.extend_from_slice(message),
                None => text.extend("null".encode_utf16()) }
            // Java Log.w, MAIN buffer, without printing an additional Throwable.
            native_log_println::println_buffer(0, 5,
                &"TelephonyManager".to_utf16_vec(), &text);
            Ok(())
        }
        Err(original) => Err(original),
    }
}

