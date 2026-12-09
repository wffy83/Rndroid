// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two `mUserAllContext.registerReceiver` calls in ConnectivityService's constructor.
//! Their Binder dispatchers belong to that Context/LoadedApk and run on the original CS Handler.

use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Error as ContextReceiverError, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::Handler;
use native_context_sdk::IntentFilter;

const TAG: &str = "ConnectivityService";
const USER_ADDED: &str = "android.intent.action.USER_ADDED";
const USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const PACKAGE_REPLACED: &str = "android.intent.action.PACKAGE_REPLACED";

struct UserIntentReceiver;
impl NativeBroadcastReceiver for UserIntentReceiver {
    fn on_receive(
        &self,
        _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference,
    ) -> Result<(), ReceiverCallbackError> {
        match delivery.intent.action.as_deref() {
            Some(USER_ADDED | USER_REMOVED) => Err(ReceiverCallbackError::Diagnostic(
                "ConnectivityService UserHandle EXTRA_USER delivery and profile preference effects are unpaired"
                    .to_owned(),
            )),
            action => {
                native_log_wtf::wtf_message(
                    native_log_wtf::SYSTEM,
                    TAG,
                    &format!("received unexpected intent: {action:?}"),
                )
                .map_err(|error| ReceiverCallbackError::Original(error.into_callback_failure()))?;
                Ok(())
            }
        }
    }
}

struct PackageIntentReceiver;
impl NativeBroadcastReceiver for PackageIntentReceiver {
    fn on_receive(
        &self,
        _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference,
    ) -> Result<(), ReceiverCallbackError> {
        match delivery.intent.action.as_deref() {
            Some(PACKAGE_ADDED | PACKAGE_REMOVED | PACKAGE_REPLACED) => {
                Err(ReceiverCallbackError::Diagnostic(
                    "ConnectivityService onPackageChanged OEM preference/cache effects are unpaired"
                        .to_owned(),
                ))
            }
            action => {
                native_log_wtf::wtf_message(
                    native_log_wtf::SYSTEM,
                    TAG,
                    &format!("received unexpected intent: {action:?}"),
                )
                .map_err(|error| ReceiverCallbackError::Original(error.into_callback_failure()))?;
                Ok(())
            }
        }
    }
}

/// Both original receiver objects on the one User.ALL Context. A caller must
/// retain this value with ConnectivityService; dropping a temporary cannot erase either AMS
/// registration, because the Context's LoadedApk owns each dispatcher until explicit cleanup.
pub struct ConstructorReceivers {
    _all_users_context: NativeApplicationContext,
    _user_object: NativeBroadcastReceiverObject,
    _package_object: NativeBroadcastReceiverObject,
}

impl ConstructorReceivers {
    /// Registers user add/remove first, then package add/remove/replace with package URI scheme.
    /// Each failure leaves earlier accepted AMS registrations in place, matching the constructor.
    pub fn register(
        context: &NativeApplicationContext,
        handler: &Handler,
    ) -> Result<Self, ContextReceiverError> {
        let all_users_context = context.create_system_context_for_all_users()?;

        let mut user_filter = IntentFilter::default();
        user_filter.add_action(USER_ADDED);
        user_filter.add_action(USER_REMOVED);
        let user_object = NativeBroadcastReceiverObject::new(
            "android.net.connectivity.com.android.server.ConnectivityService$4", Box::new(UserIntentReceiver));
        let _sticky = all_users_context.register_receiver(&user_object, ReceiverRegistrationSpec {
            filter: user_filter,
            required_permission: None,
            flags: 0,
        }, Some(handler))?;

        let mut package_filter = IntentFilter::default();
        package_filter.add_action(PACKAGE_ADDED);
        package_filter.add_action(PACKAGE_REMOVED);
        package_filter.add_action(PACKAGE_REPLACED);
        package_filter.add_data_scheme("package");
        let package_object = NativeBroadcastReceiverObject::new(
            "android.net.connectivity.com.android.server.ConnectivityService$5", Box::new(PackageIntentReceiver));
        let _sticky = all_users_context.register_receiver(&package_object, ReceiverRegistrationSpec {
            filter: package_filter,
            required_permission: None,
            flags: 0,
        }, Some(handler))?;

        Ok(Self {
            _all_users_context: all_users_context,
            _user_object: user_object,
            _package_object: package_object,
        })
    }
}
