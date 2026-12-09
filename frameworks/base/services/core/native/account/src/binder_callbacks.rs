// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Account callback/death and authenticator Binder adapters.

use crate::native_account_service::wire;
use native_framework::native_account_client::native_account_service_aidl;
use binder::{
    BinderFeatures, DeathRecipient, IBinder, Interface, SpIBinder, Strong,
};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountAuthenticator::INativeAccountAuthenticator;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountAuthenticatorResponse::{
    BnNativeAccountAuthenticatorResponse, INativeAccountAuthenticatorResponse,
};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountResponse::INativeAccountResponse;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorResult::NativeAuthenticatorResult;
use crate::native_account_state::{
    AccountAuthenticator, AccountAuthenticatorCallback, AccountAuthority,
    AccountResponse, AuthenticatorRequest, AuthenticatorResult,
    ERROR_CODE_INVALID_RESPONSE,
};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub struct BinderAccountResponse {
    callback: Strong<dyn INativeAccountResponse>,
    authority: Weak<AccountAuthority>,
    state: Mutex<ResponseState>,
    death: Mutex<Option<ResponseDeath>>,
}

#[derive(Default)]
struct ResponseState {
    session_id: Option<u64>,
    died: bool,
}

struct ResponseDeath {
    binder: SpIBinder,
    recipient: DeathRecipient,
}

impl BinderAccountResponse {
    pub fn new_linked(
        authority: &Arc<AccountAuthority>,
        callback: Strong<dyn INativeAccountResponse>,
    ) -> Arc<Self> {
        let response = Arc::new(Self {
            callback,
            authority: Arc::downgrade(authority),
            state: Mutex::new(ResponseState::default()),
            death: Mutex::new(None),
        });
        // AccountManagerService treats linkToDeath failure as an already-dead response and does
        // not fail the initiating Binder transaction. `set_session` closes the inserted session
        // before the authenticator binding can escape.
        if response.link().is_err() {
            lock(&response.state).died = true;
        }
        response
    }

    fn link(self: &Arc<Self>) -> binder::Result<()> {
        let mut binder = self.callback.as_binder();
        if !binder.is_remote() {
            return Ok(());
        }
        let weak = Arc::downgrade(self);
        let mut recipient = DeathRecipient::new(move || {
            let Some(response) = weak.upgrade() else {
                return;
            };
            let session_id = {
                let mut state = lock(&response.state);
                state.died = true;
                state.session_id
            };
            if let Some(session_id) = session_id {
                if let Some(authority) = response.authority.upgrade() {
                    authority.response_died(session_id);
                }
            }
        });
        binder.link_to_death(&mut recipient)?;
        *lock(&self.death) = Some(ResponseDeath { binder, recipient });
        Ok(())
    }

    pub fn set_session(&self, session_id: u64) {
        let died = {
            let mut state = lock(&self.state);
            state.session_id = Some(session_id);
            state.died
        };
        if died {
            if let Some(authority) = self.authority.upgrade() {
                authority.response_died(session_id);
            }
        }
    }
}

impl Drop for BinderAccountResponse {
    fn drop(&mut self) {
        let death = self
            .death
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(mut death) = death {
            let died = self
                .state
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .died;
            if !died {
                let _ = death.binder.unlink_to_death(&mut death.recipient);
            }
        }
    }
}

impl AccountResponse for BinderAccountResponse {
    fn on_session_started(&self, session_id: u64) {
        self.set_session(session_id);
    }

    fn on_result(&self, result: AuthenticatorResult) -> Result<(), String> {
        self.callback
            .r#onResult(&wire::authenticator_result_to_aidl(&result))
            .map_err(|error| format!("Account result callback failed: {error:?}"))
    }

    fn on_error(&self, error_code: i32, error_message: &str) -> Result<(), String> {
        self.callback
            .r#onError(error_code, error_message)
            .map_err(|error| format!("Account error callback failed: {error:?}"))
    }
}

/// Binder-backed endpoint injected after the D03 owner performs the explicit service bind.
pub struct BinderAuthenticatorEndpoint {
    service: Strong<dyn INativeAccountAuthenticator>,
}

impl BinderAuthenticatorEndpoint {
    pub fn new(service: Strong<dyn INativeAccountAuthenticator>) -> Self {
        Self { service }
    }
}

impl AccountAuthenticator for BinderAuthenticatorEndpoint {
    fn execute(
        &self,
        request: AuthenticatorRequest,
        response: Arc<dyn AccountAuthenticatorCallback>,
    ) -> Result<(), String> {
        let request = wire::authenticator_request_to_aidl(&request)?;
        let callback = BnNativeAccountAuthenticatorResponse::new_binder(
            BinderAuthenticatorResponse { response },
            BinderFeatures::default(),
        );
        self.service
            .r#execute(&request, &callback)
            .map_err(|error| format!("Account authenticator execute failed: {error:?}"))
    }
}

struct BinderAuthenticatorResponse {
    response: Arc<dyn AccountAuthenticatorCallback>,
}

impl Interface for BinderAuthenticatorResponse {}

impl INativeAccountAuthenticatorResponse for BinderAuthenticatorResponse {
    fn r#onResult(&self, result: &NativeAuthenticatorResult) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let decoded = wire::authenticator_result_from_aidl(result);
        let _identity = BinderCallingIdentity::clear();
        match decoded {
            Ok(mut result) => {
                // AccountManagerService.checkKeyIntent uses Binder.getCallingUid() from this
                // exact authenticator callback transaction. Capture it before clearing identity
                // for Package/D03 calls made while processing the result.
                result.responder_uid = Some(transaction.calling_uid());
                self.response.on_result(result);
            }
            Err(error) => self.response.on_error(ERROR_CODE_INVALID_RESPONSE, error),
        }
        Ok(())
    }

    fn r#onRequestContinued(&self) -> binder::Result<()> {
        let _identity = BinderCallingIdentity::clear();
        self.response.on_request_continued();
        Ok(())
    }

    fn r#onError(&self, error_code: i32, error_message: &str) -> binder::Result<()> {
        let _identity = BinderCallingIdentity::clear();
        self.response.on_error(error_code, error_message.to_owned());
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
