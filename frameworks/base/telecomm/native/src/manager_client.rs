// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless query client of the original process-shared TelecomManager, not a Telecom owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_telecom_manager_client;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_telecom_manager::abi;
#[cfg(not(native_framework_libcore))]
mod abi;
mod manager_context;
pub use manager_context::TelecomManager;
use abi::{Account, Receive, Status, Text};
pub use native_binder_death::BinderFailure;
pub use crate::native_intent::Utf16ComponentName;
use std::ffi::c_void;

/// Original PhoneAccountHandle query value. UTF-16 and a nullable id are retained losslessly.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhoneAccountHandle {
    /// ComponentName constructor requires a non-null package.
    pub package: Vec<u16>,
    /// ComponentName constructor requires a non-null class.
    pub class: Vec<u16>,
    /// PhoneAccountHandle does not reject a null account id.
    pub id: Option<Vec<u16>>,
    /// Original UserHandle identifier, not the querying user or subscription id.
    pub user: i32,
}
extern "C" {
    fn native_telecom_manager_sim_query(for_user: bool, id: i32, package: *const u16,
        length: usize, receive: Receive, context: *mut c_void);
    fn native_telecom_manager_get_default_phone_app(
        receive: abi::ComponentReceive, output: *mut c_void) -> *mut c_void;
    fn native_telecom_manager_is_in_managed_call(context: *const native_application_abi::Context,
        output: *mut bool) -> *mut c_void;
    fn native_telecom_manager_is_in_self_managed_call(package: *const u16, length: usize,
        user: i32, context: *const native_application_abi::Context, output: *mut bool) -> *mut c_void;
}

impl TelecomManager {
    /// Original default/system dialer package read using this manager's selected Context.
    pub fn dialer_package(&self, context: &native_application_abi::Context, system: bool)
        -> std::result::Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_telecom_manager_dialer_package(context: *const native_application_abi::Context,
            system: bool, output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void; }
        // API: M:android.telecom.TelecomManager#getDefaultDialerPackage(), M:android.telecom.TelecomManager#getSystemDialerPackage()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize) {
            *output.cast::<Option<Vec<u16>>>() = if text.is_null() { None }
                else { Some(std::slice::from_raw_parts(text, length).to_vec()) };
        }
        let mut value = None;
        let failure = unsafe { native_telecom_manager_dialer_package(context, system,
            (&mut value as *mut Option<Vec<u16>>).cast(), receive) };
        if failure.is_null() { Ok(value) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original public READ_PHONE_STATE query. Neither selected Context getter runs when the
    /// real process-shared service lookup returns null.
    pub fn is_in_managed_call(&self, context: &native_application_abi::Context)
        -> std::result::Result<bool, native_handler_runtime::CallbackFailure> {
        let mut result = false;
        let failure = unsafe { native_telecom_manager_is_in_managed_call(context, &mut result) };
        if failure.is_null() { Ok(result) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Original @hide READ_PRIVILEGED_PHONE_STATE query. The package/user arguments preserve
    /// the original posting UID's UserHandle; only the service-present branch reads opPackage.
    pub fn is_in_self_managed_call(&self, package: &str, user: i32,
        context: &native_application_abi::Context)
        -> std::result::Result<bool, native_handler_runtime::CallbackFailure> {
        let package: Vec<u16> = package.to_utf16_vec();
        let mut result = false;
        let failure = unsafe { native_telecom_manager_is_in_self_managed_call(
            package.as_ptr(), package.len(), user, context, &mut result) };
        if failure.is_null() { Ok(result) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original full ComponentName query through the same process-shared TelecomManager DSO.
    /// Does not use this selected Context to create another service/cache/selection authority.
    pub fn get_default_phone_app(&self)
        -> std::result::Result<Option<Utf16ComponentName>, native_handler_runtime::CallbackFailure> {
        // API: M:android.telecom.TelecomManager#getDefaultPhoneApp()
        unsafe extern "C" fn receive(output: *mut c_void, value: *const abi::Component) {
            *output.cast::<Option<Option<Utf16ComponentName>>>() = Some(value.as_ref().map(|value|
                Utf16ComponentName::from_utf16(text(&value.package).expect("ComponentName package"),
                    text(&value.class).expect("ComponentName class"))));
        }
        let mut result: Option<Option<Utf16ComponentName>> = None;
        let failure = unsafe { native_telecom_manager_get_default_phone_app(receive,
            (&mut result as *mut Option<Option<Utf16ComponentName>>).cast()) };
        if failure.is_null() { Ok(result.expect("synchronous TelecomManager ComponentName result")) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
}
unsafe fn text(value: &Text) -> Option<Vec<u16>> {
    value.present.then(|| if value.length == 0 { Vec::new() }
        else { std::slice::from_raw_parts(value.data, value.length).to_vec() })
}
type Result = std::result::Result<Option<PhoneAccountHandle>, BinderFailure>;
unsafe extern "C" fn received(context: *mut c_void, status: *const Status, account: *const Account) {
    let result = if (*status).exception != 0 { Err((*status).failure()) }
    else if account.is_null() { Ok(None) }
    else {
        let account = &*account;
        Ok(Some(PhoneAccountHandle { package: text(&account.package).expect("validated ComponentName"),
            class: text(&account.class).expect("validated ComponentName"),
            id: text(&account.id), user: account.user }))
    };
    *context.cast::<Option<Result>>() = Some(result);
}
fn query(calling_package: &str, for_user: bool, id: i32) -> Result {
    let package: Vec<u16> = calling_package.to_utf16_vec();
    let mut result: Option<Result> = None;
    // SAFETY: all inputs and the destination remain live throughout the synchronous callback;
    // received copies the DSO's borrowed strings into this client's allocation domain.
    unsafe { native_telecom_manager_sim_query(for_user, id, package.as_ptr(), package.len(),
        received, (&mut result as *mut Option<Result>).cast()); }
    result.expect("synchronous TelecomManager result")
}
/// getSimCallManager(userId), including its original RemoteException-to-null boundary.
pub fn sim_call_manager_for_user(calling_package: &str, user: i32) -> Result {
    query(calling_package, true, user)
}
/// getSimCallManagerForSubscription(subscriptionId); selection stays in TelecomServiceImpl.
pub fn sim_call_manager_for_subscription(calling_package: &str, subscription: i32) -> Result {
    query(calling_package, false, subscription)
}
