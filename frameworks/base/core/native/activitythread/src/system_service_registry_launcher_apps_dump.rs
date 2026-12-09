// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherApps.registerDumpCallback/unRegisterDumpCallback API body.
//! This child uses the declaring manager's constructor-captured SAME mService.
use super::NativeContextLauncherApps;
use binder::Strong;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_idump_callback_aidl::aidl::android::window::IDumpCallback::IDumpCallback;

fn callback(logical: Option<&Reference>) -> Result<Option<Strong<dyn IDumpCallback>>, CallbackFailure> {
    let Some(logical) = logical else { return Ok(None); };
    let peer = crate::native_framework_binder::binder_from_logical(logical)?;
    peer.into_interface::<dyn IDumpCallback>()
        .map(Some).map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))
}
impl NativeContextLauncherApps {
    pub(crate) fn register_dump_callback_original(&self, logical: Option<&Reference>) -> Result<(), CallbackFailure> {
        // Null mService fails before Stub.asBinder/native-peer materialization.
        let service = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callback = callback(logical)?;
        service.register_dump_callback(callback.as_ref()).map_err(|status|
            native_binder_death::remote_exception::rethrow_callback_failure_as_runtime_exception(
                native_binder_failure_sdk::status_to_callback_failure(status)))
    }
    pub(crate) fn unregister_dump_callback_original(&self, logical: Option<&Reference>) -> Result<(), CallbackFailure> {
        let service = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callback = callback(logical)?;
        service.unregister_dump_callback(callback.as_ref()).map_err(|status|
            native_binder_death::remote_exception::rethrow_callback_failure_as_runtime_exception(
                native_binder_failure_sdk::status_to_callback_failure(status)))
    }
}
