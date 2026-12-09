// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original IKeyguardService lifecycle transactions. No service state
//! is retained here; asInterface returns the true local object or its Binder proxy.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_keyguard_client::{IKeyguardStateCallback, IKeyguardDrawnCallback, IKeyguardExitCallback, KeyguardCallFailure};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_bundle_object_client::Bundle;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
const DESCRIPTOR: &str = "com.android.internal.policy.IKeyguardService";

/// The original service interface for the reached binding/recovery lifecycle.
/// Other operations need their original argument/receiver before being admitted.
pub trait IKeyguardService: Interface {
    /// Original setOccluded, transaction 1, oneway.
    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<(), KeyguardCallFailure>;
    /// Original addStateMonitorCallback, transaction 2, oneway.
    fn add_state_monitor_callback(&self, callback: Option<Strong<dyn IKeyguardStateCallback>>) -> Result<(), KeyguardCallFailure>;
    /// Original verifyUnlock, transaction 3, oneway.
    fn verify_unlock(&self, callback: Option<Strong<dyn IKeyguardExitCallback>>) -> Result<(), KeyguardCallFailure>;
    /// Original dismiss(null, null), transaction 4, reached by the activity flag path.
    /// Nonnull callback/message capabilities are not claimed by this selected projection.
    fn dismiss_without_callback(&self) -> Result<(), KeyguardCallFailure>;
    /// Original onDreamingStarted, transaction 5, oneway.
    fn on_dreaming_started(&self) -> Result<(), KeyguardCallFailure>;
    /// Original onDreamingStopped, transaction 6, oneway.
    fn on_dreaming_stopped(&self) -> Result<(), KeyguardCallFailure>;
    /// Original onStartedGoingToSleep, transaction 7, oneway.
    fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), KeyguardCallFailure>;
    /// Original onFinishedGoingToSleep, transaction 8, oneway.
    fn on_finished_going_to_sleep(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure>;
    /// Original onStartedWakingUp, transaction 9, oneway.
    fn on_started_waking_up(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure>;
    /// Original onFinishedWakingUp, transaction 10, oneway.
    fn on_finished_waking_up(&self) -> Result<(), KeyguardCallFailure>;
    /// Original onScreenTurningOn, transaction 11, oneway.
    fn on_screen_turning_on(&self, callback: Option<Strong<dyn IKeyguardDrawnCallback>>) -> Result<(), KeyguardCallFailure>;
    /// Original onScreenTurnedOn, transaction 12, oneway.
    fn on_screen_turned_on(&self) -> Result<(), KeyguardCallFailure>;
    /// Original onScreenTurningOff, transaction 13, oneway.
    fn on_screen_turning_off(&self) -> Result<(), KeyguardCallFailure>;
    /// Original onScreenTurnedOff, transaction 14, oneway.
    fn on_screen_turned_off(&self) -> Result<(), KeyguardCallFailure>;
    /// Original setKeyguardEnabled, transaction 15, oneway.
    fn set_keyguard_enabled(&self, enabled: bool) -> Result<(), KeyguardCallFailure>;
    /// Original onSystemReady, transaction 16, oneway.
    fn on_system_ready(&self) -> Result<(), KeyguardCallFailure>;
    /// Original doKeyguardTimeout, transaction 17, oneway.
    fn do_keyguard_timeout(&self, options: Option<Bundle>) -> Result<(), KeyguardCallFailure>;
    /// Original setSwitchingUser, transaction 18, oneway.
    fn set_switching_user(&self, switching: bool) -> Result<(), KeyguardCallFailure>;
    /// Original setCurrentUser, transaction 19, oneway.
    fn set_current_user(&self, user: i32) -> Result<(), KeyguardCallFailure>;
    /// Original onBootCompleted, transaction 20, oneway.
    fn on_boot_completed(&self) -> Result<(), KeyguardCallFailure>;
    /// Original startKeyguardExitAnimation, transaction 21, oneway.
    fn start_keyguard_exit_animation(&self, start_time: i64, fadeout_duration: i64)
        -> Result<(), KeyguardCallFailure>;
}
declare_binder_interface! {
    IKeyguardService[DESCRIPTOR] {
        native: BnKeyguardService(on_transact), proxy: BpKeyguardService {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IKeyguardService for Binder<BnKeyguardService> {
    fn verify_unlock(&self, callback: Option<Strong<dyn IKeyguardExitCallback>>) -> Result<(), KeyguardCallFailure> {
        self.0.verify_unlock(callback)
    }
    fn start_keyguard_exit_animation(&self, start_time: i64, fadeout_duration: i64)
        -> Result<(), KeyguardCallFailure> {
        self.0.start_keyguard_exit_animation(start_time, fadeout_duration)
    }
    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<(), KeyguardCallFailure> {
        self.0.set_occluded(occluded, animate)
    }
    fn add_state_monitor_callback(&self, callback: Option<Strong<dyn IKeyguardStateCallback>>) -> Result<(), KeyguardCallFailure> {
        self.0.add_state_monitor_callback(callback)
    }
    fn dismiss_without_callback(&self) -> Result<(), KeyguardCallFailure> {
        self.0.dismiss_without_callback()
    }
    fn on_dreaming_started(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_dreaming_started()
    }
    fn on_dreaming_stopped(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_dreaming_stopped()
    }
    fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), KeyguardCallFailure> {
        self.0.on_started_going_to_sleep(reason)
    }
    fn on_finished_going_to_sleep(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure> {
        self.0.on_finished_going_to_sleep(reason, camera_gesture)
    }
    fn on_started_waking_up(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure> {
        self.0.on_started_waking_up(reason, camera_gesture)
    }
    fn on_finished_waking_up(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_finished_waking_up()
    }
    fn on_screen_turning_on(&self, callback: Option<Strong<dyn IKeyguardDrawnCallback>>) -> Result<(), KeyguardCallFailure> {
        self.0.on_screen_turning_on(callback)
    }
    fn on_screen_turned_on(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_screen_turned_on()
    }
    fn on_screen_turning_off(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_screen_turning_off()
    }
    fn on_screen_turned_off(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_screen_turned_off()
    }
    fn set_keyguard_enabled(&self, enabled: bool) -> Result<(), KeyguardCallFailure> {
        self.0.set_keyguard_enabled(enabled)
    }
    fn on_system_ready(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_system_ready()
    }
    fn do_keyguard_timeout(&self, options: Option<Bundle>) -> Result<(), KeyguardCallFailure> {
        self.0.do_keyguard_timeout(options)
    }
    fn set_switching_user(&self, switching: bool) -> Result<(), KeyguardCallFailure> {
        self.0.set_switching_user(switching)
    }
    fn set_current_user(&self, user: i32) -> Result<(), KeyguardCallFailure> {
        self.0.set_current_user(user)
    }
    fn on_boot_completed(&self) -> Result<(), KeyguardCallFailure> {
        self.0.on_boot_completed()
    }
}

struct RootedService<T: IKeyguardService + 'static>(T);
impl<T: IKeyguardService + 'static> native_binder_constructor_sdk::BinderImplementation for RootedService<T> {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        if endpoint(code).is_none() { return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)); }
        dispatch_body(&self.0, code, data, reply).map(|()| Ok(()))
    }
}
impl BnKeyguardService {
    /// Same Service Binder, with a resident Framework outer Application/code lease.
    /// Service/state must keep only a weak inward reference to the returned Binder.
    pub fn new_binder_rooted<T: IKeyguardService + 'static>(service: T,
        features: binder::BinderFeatures, source: &native_application_abi::Reference)
        -> Result<SpIBinder, CallbackFailure> {
        let methods: Vec<native_binder_constructor_sdk::TransactionMetadata> =
            (FIRST_CALL_TRANSACTION..FIRST_CALL_TRANSACTION + 21)
                .filter_map(endpoint).map(|entry| native_binder_constructor_sdk::TransactionMetadata {
                    code: entry.transaction_code as u32, method_name: entry.method_name,
                    trace_name: entry.trace_name.unwrap_or(""),
                }).collect();
        native_binder_constructor_sdk::new_attached_rooted(RootedService(service), features,
            source, DESCRIPTOR, "com.android.systemui.keyguard.KeyguardService$1", &methods)
    }
}
impl IKeyguardService for BpKeyguardService {
    fn do_keyguard_timeout(&self, options: Option<Bundle>) -> Result<(), KeyguardCallFailure> {
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 16, FLAG_ONEWAY, false,
            |mut data| {
                native_binder_failure_sdk::write_int(&mut data, i32::from(options.is_some()))?;
                if let Some(options) = options.as_ref() {
                    Bundle::write_nullable_typed(&mut data, Some(options))?;
                }
                Ok(())
            })?;
        Ok(())
    }

    fn verify_unlock(&self, callback: Option<Strong<dyn IKeyguardExitCallback>>)
        -> Result<(), KeyguardCallFailure> {
        let binder = callback.as_ref().map(|callback| callback.as_binder());
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 2, FLAG_ONEWAY, false, |mut data|
                native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref()))?;
        Ok(())
    }

    fn start_keyguard_exit_animation(&self, start_time: i64, fadeout_duration: i64)
        -> Result<(), KeyguardCallFailure> {
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 20, FLAG_ONEWAY, false, |mut data| {
                native_binder_death::proxy::write_long(&mut data, start_time)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_death::proxy::write_long(&mut data, fadeout_duration)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            })?;
        Ok(())
    }

    fn dismiss_without_callback(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 3,
            FLAG_ONEWAY, false, |mut data| {
                native_binder_failure_sdk::write_strong_binder(&mut data, None)?;
                // AIDL's nullable CharSequence presence marker; null does not invoke CREATOR.
                native_binder_death::proxy::write_int(&mut data, 0)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                Ok(())
            }).map_err(KeyguardCallFailure::from)?;
        drop(reply);
        Ok(())
    }
    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(occluded))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, i32::from(animate))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn add_state_monitor_callback(&self, callback: Option<Strong<dyn IKeyguardStateCallback>>) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 1,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_failure_sdk::write_strong_binder(&mut data, callback.as_ref().map(|value| value.as_binder()).as_ref())?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_dreaming_started(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 4,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_dreaming_stopped(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 5,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 6,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, reason)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_finished_going_to_sleep(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 7,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, reason)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, i32::from(camera_gesture))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_started_waking_up(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 8,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, reason)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, i32::from(camera_gesture))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_finished_waking_up(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 9,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_screen_turning_on(&self, callback: Option<Strong<dyn IKeyguardDrawnCallback>>) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 10,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_failure_sdk::write_strong_binder(&mut data, callback.as_ref().map(|value| value.as_binder()).as_ref())?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_screen_turned_on(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 11,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_screen_turning_off(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 12,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_screen_turned_off(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 13,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn set_keyguard_enabled(&self, enabled: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 14,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(enabled))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_system_ready(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 15,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn set_switching_user(&self, switching: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 17,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(switching))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn set_current_user(&self, user: i32) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 18,
            FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
    fn on_boot_completed(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 19,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
}
/// Original Stub.asInterface retains the exact local implementation if present.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IKeyguardService>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IKeyguardService>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpKeyguardService::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => "setOccluded",
        1 => "addStateMonitorCallback",
        2 => "verifyUnlock",
        3 => "dismiss",
        4 => "onDreamingStarted",
        5 => "onDreamingStopped",
        6 => "onStartedGoingToSleep",
        7 => "onFinishedGoingToSleep",
        8 => "onStartedWakingUp",
        9 => "onFinishedWakingUp",
        10 => "onScreenTurningOn",
        11 => "onScreenTurnedOn",
        12 => "onScreenTurningOff",
        13 => "onScreenTurnedOff",
        14 => "setKeyguardEnabled",
        15 => "onSystemReady",
        16 => "doKeyguardTimeout",
        17 => "setSwitchingUser",
        18 => "setCurrentUser",
        19 => "onBootCompleted",
        20 => "startKeyguardExitAnimation",
        _ => return None,
    };
    let trace_name = match code - FIRST_CALL_TRANSACTION {
        0 => "AIDL::java::IKeyguardService::setOccluded::server",
        1 => "AIDL::java::IKeyguardService::addStateMonitorCallback::server",
        2 => "AIDL::java::IKeyguardService::verifyUnlock::server",
        3 => "AIDL::java::IKeyguardService::dismiss::server",
        4 => "AIDL::java::IKeyguardService::onDreamingStarted::server",
        5 => "AIDL::java::IKeyguardService::onDreamingStopped::server",
        6 => "AIDL::java::IKeyguardService::onStartedGoingToSleep::server",
        7 => "AIDL::java::IKeyguardService::onFinishedGoingToSleep::server",
        8 => "AIDL::java::IKeyguardService::onStartedWakingUp::server",
        9 => "AIDL::java::IKeyguardService::onFinishedWakingUp::server",
        10 => "AIDL::java::IKeyguardService::onScreenTurningOn::server",
        11 => "AIDL::java::IKeyguardService::onScreenTurnedOn::server",
        12 => "AIDL::java::IKeyguardService::onScreenTurningOff::server",
        13 => "AIDL::java::IKeyguardService::onScreenTurnedOff::server",
        14 => "AIDL::java::IKeyguardService::setKeyguardEnabled::server",
        15 => "AIDL::java::IKeyguardService::onSystemReady::server",
        16 => "AIDL::java::IKeyguardService::doKeyguardTimeout::server",
        17 => "AIDL::java::IKeyguardService::setSwitchingUser::server",
        18 => "AIDL::java::IKeyguardService::setCurrentUser::server",
        19 => "AIDL::java::IKeyguardService::onBootCompleted::server",
        20 => "AIDL::java::IKeyguardService::startKeyguardExitAnimation::server",
        _ => unreachable!("selected method"),
    };
    Some(Endpoint { binder_class: "com.android.systemui.keyguard.KeyguardService$1",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn dispatch_body(service: &dyn IKeyguardService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    let _ = reply; // All selected original IKeyguardService methods are oneway.
    (|| {
        match code - FIRST_CALL_TRANSACTION {
            0 => {
                let occluded = native_binder_death::proxy::read_int(data) != 0;
                let animate = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.set_occluded(occluded, animate).map_err(|error| error.failure)
            }
            1 => {
                let callback = native_binder_death::proxy::read_strong_binder(data)
                    .map(crate::native_keyguard_client::state_callback_from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.add_state_monitor_callback(callback).map_err(|error| error.failure)
            }
            2 => {
                let callback = native_binder_death::proxy::read_strong_binder(data)
                    .map(crate::native_keyguard_client::exit_callback_from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.verify_unlock(callback).map_err(|error| error.failure)
            }
            3 => {
                let callback = native_binder_death::proxy::read_strong_binder(data);
                let message_present = native_binder_death::proxy::read_int(data) != 0;
                if callback.is_some() || message_present {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "Keyguard dismiss nonnull callback/CharSequence is outside the selected activity-flag projection")));
                }
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.dismiss_without_callback().map_err(|error| error.failure)
            }
            4 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_dreaming_started().map_err(|error| error.failure)
            }
            5 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_dreaming_stopped().map_err(|error| error.failure)
            }
            6 => {
                let reason = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.on_started_going_to_sleep(reason).map_err(|error| error.failure)
            }
            7 => {
                let reason = native_binder_death::proxy::read_int(data);
                let camera_gesture = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.on_finished_going_to_sleep(reason, camera_gesture).map_err(|error| error.failure)
            }
            8 => {
                let reason = native_binder_death::proxy::read_int(data);
                let camera_gesture = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.on_started_waking_up(reason, camera_gesture).map_err(|error| error.failure)
            }
            9 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_finished_waking_up().map_err(|error| error.failure)
            }
            10 => {
                let callback = native_binder_death::proxy::read_strong_binder(data)
                    .map(crate::native_keyguard_client::drawn_callback_from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.on_screen_turning_on(callback).map_err(|error| error.failure)
            }
            11 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_screen_turned_on().map_err(|error| error.failure)
            }
            12 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_screen_turning_off().map_err(|error| error.failure)
            }
            13 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_screen_turned_off().map_err(|error| error.failure)
            }
            14 => {
                let enabled = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.set_keyguard_enabled(enabled).map_err(|error| error.failure)
            }
            15 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_system_ready().map_err(|error| error.failure)
            }
            16 => {
                let options = if native_binder_death::proxy::read_int(data) != 0 {
                    Bundle::read_nullable_original(data)?
                } else { None };
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.do_keyguard_timeout(options).map_err(|error| error.failure)
            }
            17 => {
                let switching = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.set_switching_user(switching).map_err(|error| error.failure)
            }
            18 => {
                let user = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.set_current_user(user).map_err(|error| error.failure)
            }
            19 => {

                // Java AIDL emits no enforceNoDataAvail for no-argument methods.
                service.on_boot_completed().map_err(|error| error.failure)
            }
            20 => {
                let start_time = native_binder_death::proxy::read_long(data);
                let fadeout_duration = native_binder_death::proxy::read_long(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.start_keyguard_exit_animation(start_time, fadeout_duration).map_err(|error| error.failure)
            }
            _ => unreachable!("endpoint already selected the original transaction"),
        }
    })()

}
fn on_transact(service: &dyn IKeyguardService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = dispatch_body(service, code, data, reply);
    if let Err(failure) = result { return crate::native_keyguard_client::recover_failure(&mut dispatch, failure, data, reply); }
    dispatch.finish(data, reply); Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
