// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Service-only projections for the existing Account typed-AIDL contract.
use native_framework::native_account_client::native_account_service_aidl;

pub use native_framework::native_account_wire_types::wire::{
    account_from_aidl, account_to_aidl, query_from_aidl,
    bundle_from_aidl, bundle_to_aidl, authenticator_request_from_aidl,
    authenticator_request_to_aidl, intent_to_aidl, unsigned,
    MUTATION_ADD_EXPLICIT, MUTATION_REMOVE_EXPLICIT, MUTATION_RENAME,
    MUTATION_GET_PASSWORD, MUTATION_SET_PASSWORD, MUTATION_GET_USER_DATA,
    MUTATION_SET_USER_DATA, MUTATION_PEEK_AUTH_TOKEN, MUTATION_SET_AUTH_TOKEN,
    MUTATION_INVALIDATE_AUTH_TOKEN, MUTATION_SET_VISIBILITY, MUTATION_ADD_SHARED,
    MUTATION_REMOVE_SHARED, MUTATION_RENAME_SHARED, MUTATION_GET_PREVIOUS_NAME,
    MUTATION_ACCOUNT_AUTHENTICATED,
};
use native_framework::native_account_wire_types::wire as shared;
use crate::native_account_state::{AuthenticatorServiceDescription, AuthenticatorResult};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorDescription::NativeAuthenticatorDescription as AidlAuthenticatorDescription;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorResult::NativeAuthenticatorResult as AidlAuthenticatorResult;

/// Project the original resolved service component into the existing wire description.
pub fn description_to_aidl(
    value: &AuthenticatorServiceDescription,
) -> Result<AidlAuthenticatorDescription, String> {
    let description = native_framework::native_account_framework_values::AuthenticatorDescription {
        account_type: value.account_type.clone(),
        package_name: value.package_name.clone(),
        label_id: value.label_id,
        icon_id: value.icon_id,
        small_icon_id: value.small_icon_id,
        account_preferences_id: value.account_preferences_id,
        custom_tokens: value.custom_tokens,
    };
    shared::description_to_aidl(&description, &value.class_name, value.uid)
}

/// Decode success payload only; Binder callback captures the real sender at its original point.
pub fn authenticator_result_from_aidl(
    value: &AidlAuthenticatorResult,
) -> Result<AuthenticatorResult, String> {
    shared::authenticator_result_from_aidl(value).map(|payload| AuthenticatorResult {
        payload,
        responder_uid: None,
    })
}

/// Encode the original success payload without the service-local Binder identity.
pub fn authenticator_result_to_aidl(value: &AuthenticatorResult) -> AidlAuthenticatorResult {
    shared::authenticator_result_to_aidl(&value.payload)
}
