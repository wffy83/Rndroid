// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManager.isDemoUser on the same cached manager and the original User authority.
use native_handler_runtime::CallbackFailure;
impl super::NativeContextUserManager {
    /// UserHandleAware Context-user selection precedes the RPC. Only its original
    /// checked RemoteException receives rethrowFromSystemServer.
    pub fn is_demo_user(&self) -> Result<bool, CallbackFailure> {
        let user = self.context_user_if_appropriate()?;
        self.fields.service.isDemoUser(user).map_err(|status| {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            native_binder_death::failure::status_to_callback_failure(status)
        })
    }
}
