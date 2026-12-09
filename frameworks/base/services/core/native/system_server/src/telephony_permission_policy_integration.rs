// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionPolicy's original Context -> TelephonyManager -> RegistryManager carrier path.
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextTelephonyManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use crate::native_permission_manager::permission_policy::{
    PermissionPolicyCarrierPrivilegesObserver, PermissionPolicyTelephonyAuthority,
};
use native_framework::native_telephony_manager_current_path::NativeTelephonyManagerCurrentPath;
use native_framework::native_telephony_registry_manager::{CarrierCallback, CarrierEventView};
use std::sync::{Arc, Mutex, MutexGuard};
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(|error| error.into_inner()) }
pub(crate) struct PermissionPolicyTelephonyCurrentPath {
    manager: Arc<NativeTelephonyManagerCurrentPath>,
    context: NativeApplicationContext,
    telephony: Mutex<Option<NativeContextTelephonyManager>>,
    main_handler: Handler,
    callbacks: Mutex<Vec<CarrierCallback>>,
}
impl PermissionPolicyTelephonyCurrentPath {
    pub(crate) fn new(manager: Arc<NativeTelephonyManagerCurrentPath>, context: NativeApplicationContext,
        main_handler: Handler) -> Self {
        Self { manager, context, telephony: Mutex::new(None), main_handler, callbacks: Mutex::new(Vec::new()) }
    }
    fn init_telephony_manager_if_needed(&self) -> Result<Option<NativeContextTelephonyManager>, String> {
        if let Some(manager) = lock(&self.telephony).clone() { return Ok(Some(manager)); }
        let manager = self.context.telephony_manager().map_err(|error| error.to_string())?;
        *lock(&self.telephony) = manager.clone(); Ok(manager)
    }
}
impl PermissionPolicyTelephonyAuthority for PermissionPolicyTelephonyCurrentPath {
    fn register_permission_policy_carrier_callbacks(&self, observer: Arc<dyn PermissionPolicyCarrierPrivilegesObserver>) -> Result<(), String> {
        let Some(telephony) = self.init_telephony_manager_if_needed()? else { return Ok(()); };
        let count = telephony.active_modem_count()?;
        for slot in 0..count {
            let observer = observer.clone();
            let callback = native_framework::create_carrier_callback(move |event| match event {
                CarrierEventView::Privileges(packages, uids) => {
                    // Already on Context's main executor via the original Framework wrapper.
                    // Do not post twice or clear identity again in this consumer.
                    let uids = uids.iter().map(|uid| *uid as u32).collect::<Vec<_>>();
                    observer.on_carrier_privileges_changed(slot, packages, &uids)
                        .map_err(|error| CallbackFailure::from_boxed(error.into()))
                },
                CarrierEventView::Service(..) => Ok(()), // Original inherited default, still scheduled.
            });
            // Original list insertion precedes register, even when the latter fails.
            lock(&self.callbacks).push(callback.clone());
            telephony.register_carrier_privileges_callback(slot, self.main_handler.clone(), &callback)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    fn unregister_permission_policy_carrier_callbacks(&self) -> Result<(), String> {
        let Some(telephony) = self.init_telephony_manager_if_needed()? else { return Ok(()); };
        let mut index = 0;
        loop {
            let callback = lock(&self.callbacks).get(index).cloned();
            let Some(callback) = callback else { break; };
            telephony.unregister_carrier_privileges_callback(&callback).map_err(|error| error.to_string())?;
            index += 1;
        }
        // Failures leave the entire original list, including already-processed callbacks.
        lock(&self.callbacks).clear(); Ok(())
    }
    fn carrier_service_package_for_logical_slot(&self, slot: i32) -> Result<Option<String>, String> {
        self.manager.carrier_service_package_for_logical_slot(slot).map_err(|error| error.to_string())
    }
}
