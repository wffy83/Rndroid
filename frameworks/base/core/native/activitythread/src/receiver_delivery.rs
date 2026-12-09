// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original received Intent carrier for LoadedApk.Args and manifest ReceiverData.
//! Each delivery owns its own allocation; the shared language fields do not merge
//! dispatcher/result authorities or create a second Intent/cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::BroadcastDelivery;
use crate::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue};
use crate::native_bundle_object::BundleReference;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::ParcelledIntent;
use native_application_abi::Reference;
use std::{ffi::c_void, sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}}};

pub(super) struct RegisteredReceiverArgs {
    // Original result/sender fields. Its Intent value is moved into the one
    // received owner below, not left as a second mutable Intent allocation.
    pub delivery: BroadcastDelivery,
    pub intent: Arc<Mutex<ParcelledIntent>>,
    // Same received Bundle's process-entry policy. Owner-specific DTO payloads
    // remain with their original reader, not reinterpreted as a Bundle Parcel.
    // This state accompanies the actual callback and any retained Intent lease.
    extras_defusable: AtomicBool,
    sdk_extras: OnceLock<Option<BundleReference>>,
}

impl RegisteredReceiverArgs {
    pub fn is_protected_broadcast(&self) -> Result<bool, CallbackFailure> {
        if !crate::native_strictmode_runtime::NativeStrictMode::vm_detection_enabled(
            crate::native_strictmode_runtime::DETECT_VM_UNSAFE_INTENT_LAUNCH)
                .map_err(CallbackFailure::new)? { return Ok(false); }
        let pm = crate::native_package_client::NativePackageClient::process_package_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let action = super::lock_unpoisoned(&self.intent).value.action.as_ref()
            .map(|text| text.to_utf16_vec());
        match crate::native_package_client::NativePackageClient::is_protected_broadcast_on(
            &pm, action.as_deref()) {
            Ok(protected) => Ok(protected),
            Err(status) if native_binder_death::is_remote_aidl_exception_status(&status) => Ok(false),
            Err(status) => Err(native_binder_death::failure::status_to_callback_failure(status)),
        }
    }

    pub fn prepare_manifest(&self, info: &super::ReceiverInfo, context: &super::NativeApplicationContext)
        -> Result<(), CallbackFailure> {
        // Original component protection short-circuits the separate live
        // isProtectedBroadcast evaluation. Attribution follows both predicates.
        let protected = super::service_delivery::is_protected_component(
            info.exported, info.permission.as_deref())? || self.is_protected_broadcast()?;
        let source = context.attribution_source()?;
        self.prepare(|intent| intent.prepare_to_enter_process(protected, &source))
    }

    pub fn callback_delivery(self: &Arc<Self>) -> BroadcastDelivery {
        let mut delivery = self.delivery.clone();
        delivery.intent = super::lock_unpoisoned(&self.intent).value.clone();
        // The actual callback receives the SAME prepared owner lifetime. This
        // outward projection is never stored back into its resident Args.
        delivery.received_state = Some(native_context_sdk_abi::ReceivedIntentState {
            object: unsafe { native_application_abi::SharedReference::from_owned(self.reference()) },
            local_flags: super::lock_unpoisoned(&self.intent).local_flags,
            extras_defusable: self.extras_defusable(),
            has_extras: super::registered_intent_has_extras(&delivery.intent)
                || !self.delivery.owner_payload.is_empty(),
            has_owner_payload: !self.delivery.owner_payload.is_empty(),
        });
        delivery
    }

    pub(super) fn reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_intent, release_intent, INTENT_REFERENCE_CLASS.identity()) }
    }

    pub fn received(mut delivery: BroadcastDelivery) -> Result<Self, CallbackFailure> {
        let value = std::mem::take(&mut delivery.intent);
        // These original DTO entries have already been unmarshalled on the Binder
        // thread. Reconstruct their one destination Bundle with its original
        // owner, before Args is posted; setDefusable remains at the H callback.
        let mut entries = Vec::new();
        macro_rules! scalar {
            ($field:ident, $key:literal, $kind:ident) => {
                if let Some(entry) = value.$field {
                    entries.push(BundleWriteEntry { key: $key,
                        value: BundleWriteValue::$kind(entry) });
                }
            };
        }
        macro_rules! string {
            ($field:ident, $key:literal) => {
                if let Some(entry) = value.$field.as_deref() {
                    entries.push(BundleWriteEntry { key: $key,
                        value: BundleWriteValue::String(Some(entry)) });
                }
            };
        }
        macro_rules! nullable_string {
            ($field:ident, $key:literal) => {
                if let Some(entry) = value.$field.as_ref() {
                    entries.push(BundleWriteEntry { key: $key,
                        value: BundleWriteValue::String(entry.as_deref()) });
                }
            };
        }
        scalar!(client_label, "android.intent.extra.client_label", Integer);
        if let Some(intent) = value.client_intent.as_ref() {
            entries.push(BundleWriteEntry { key: "android.intent.extra.client_intent",
                value: BundleWriteValue::BinderParcelable {
                    class_name: "android.app.PendingIntent", binder: intent } });
        }
        scalar!(alarm_count, "android.intent.extra.ALARM_COUNT", Integer);
        scalar!(reboot_nowait, "nowait", Integer);
        string!(time_zone, "time-zone");
        scalar!(extra_uid, "android.intent.extra.UID", Integer);
        scalar!(extra_user_handle, "android.intent.extra.user_handle", Integer);
        scalar!(extra_replacing, "android.intent.extra.REPLACING", Boolean);
        scalar!(extra_removed_for_all_users, "android.intent.extra.REMOVED_FOR_ALL_USERS", Boolean);
        scalar!(extra_dock_state, "android.intent.extra.DOCK_STATE", Integer);
        scalar!(extra_hdmi_plugged_state, "state", Boolean);
        nullable_string!(extra_phone_state, "state");
        scalar!(extra_distraction_restrictions, "android.intent.extra.distraction_restrictions", Integer);
        nullable_string!(extra_setting_name, "setting_name");
        nullable_string!(extra_setting_new_value, "new_value");
        scalar!(extra_setting_restored_from_sdk_int, "restored_from_sdk_int", Integer);
        scalar!(extra_subscription_index, "android.telephony.extra.SUBSCRIPTION_INDEX", Integer);
        scalar!(extra_slot_index, "android.telephony.extra.SLOT_INDEX", Integer);
        scalar!(extra_device_type, "deviceType", Integer);
        scalar!(extra_is_active, "isActive", Boolean);
        scalar!(extra_realtime_ns, "tsNanos", Long);
        string!(extra_start_reason, "android.intent.extra.EXTRA_START_REASON");
        string!(extra_text, "android.intent.extra.TEXT");
        scalar!(extra_time, "time", Long);
        string!(extra_key, "key");
        scalar!(extra_user_id, "userId", Integer);
        string!(extra_automatic_zen_rule_id, "android.app.extra.AUTOMATIC_ZEN_RULE_ID");
        scalar!(extra_automatic_zen_rule_status, "android.app.extra.AUTOMATIC_ZEN_RULE_STATUS", Integer);
        string!(extra_input_method_id, "input_method_id");
        nullable_string!(extra_changed_component_name, "android.intent.extra.changed_component_name");
        scalar!(extra_dont_kill_app, "android.intent.extra.DONT_KILL_APP", Boolean);
        nullable_string!(extra_reason, "android.intent.extra.REASON");
        nullable_string!(extra_account_name, "authAccount");
        nullable_string!(extra_account_type, "accountType");
        if let Some(alarm) = keyguard_alarm_extras(value.action.as_deref(), &delivery.owner_payload)? {
            for key in ["seq", "android.intent.extra.USER_ID"] {
                if alarm.contains_key(Some(key))? {
                    entries.push(BundleWriteEntry { key, value: BundleWriteValue::Integer(alarm.get_int(key, 0)?) });
                }
            }
        }
        let extras = if entries.is_empty() { None } else {
            Some(Bundle::from_typed_entries(&entries).map_err(CallbackFailure::new)?)
        };
        drop(entries);
        // H_VOLUME_BROADCAST carries the original lazy StorageVolume Bundle. Do not flatten
        // it into scalar metadata or erase the Parcelable before the actual APP read.
        let storage_extras = crate::native_storage_listener_client::volume_broadcast_extras(
            value.action.as_deref(), &delivery.owner_payload)?;
        let battery_extras = battery_broadcast_extras(value.action.as_deref(), &delivery.owner_payload)?;
        let overlay_extras = if value.action.as_deref() == Some("android.intent.action.OVERLAY_CHANGED")
            && !delivery.owner_payload.is_empty() {
            intent_extras_from_payload(value.action.as_deref(), &delivery.owner_payload)?
        } else { None };
        let extras = storage_extras.or(battery_extras).or(overlay_extras).or(extras);
        Ok(Self { delivery, intent: Arc::new(Mutex::new(ParcelledIntent {
            value, extras, originated_from_parcel: true, local_flags: 1 << 1,
            ..Default::default()
        })), extras_defusable: AtomicBool::new(false), sdk_extras: OnceLock::new() })
    }

    pub fn prepare(&self, prepare: impl FnOnce(&mut ParcelledIntent)
        -> Result<(), crate::native_intent::ProcessEntryError>)
        -> Result<(), CallbackFailure> {
        // Intent.prepareToEnterProcess sets Bundle defusable before touching
        // selector/ClipData/user URI or Bluetooth values. The original typed
        // DTOs/owner bytes stay intact; normal registered ingress has none of
        // those nested Intent fields and does not read its extra values here.
        self.extras_defusable.store(true, Ordering::Relaxed);
        let mut intent = super::lock_unpoisoned(&self.intent);
        prepare(&mut intent).map_err(prepare_error)?;
        if intent.value.action.as_deref().map_or(false, |action|
            action.starts_with("android.bluetooth.")) && !self.delivery.owner_payload.is_empty() {
            // A Bluetooth owner payload cannot be treated as absent DEVICE.
            // This branch needs its real owner, not a global ingress rejection.
            return Err(unpaired("registered Bluetooth owner Bundle process entry"));
        }
        Ok(())
    }

    pub fn extras_defusable(&self) -> bool {
        self.extras_defusable.load(Ordering::Relaxed)
    }
}

// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
unsafe extern "C" fn retain_intent(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<RegisteredReceiverArgs>());
}

// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
unsafe extern "C" fn release_intent(owner: *const c_void) {
    drop(Arc::from_raw(owner.cast::<RegisteredReceiverArgs>()));
}

unsafe fn with_extras<T>(
    reference: *const Reference, key: *const u8, len: usize,
    read: impl FnOnce(Option<&BundleReference>, &str) -> Result<T, CallbackFailure>,
) -> Result<T, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(INTENT_REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let args = &*reference.as_ptr().cast::<RegisteredReceiverArgs>();
    let bundle = args.sdk_extras.get_or_init(|| super::lock_unpoisoned(&args.intent).extras.clone()
        .map(BundleReference::from_parcelled));
    let key = if len == 0 { "" } else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(key, len)) };
    read(bundle.as_ref(), key)
}

/// # Safety
/// Same retained Context-issued Intent and UTF-8 key through return.
// API: M:android.content.Intent#getIntExtra(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_received_intent_get_int_extra(
    reference: *const Reference, key: *const u8, len: usize, fallback: i32, result: *mut i32,
) -> *mut c_void {
    with_extras(reference, key, len, |bundle, key| {
        let value = bundle.map(|bundle| bundle.get_int(key, fallback)).transpose()?.unwrap_or(fallback);
        result.write(value);
        Ok(())
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same retained Context-issued Intent and UTF-8 key through return.
// API: M:android.content.Intent#getBooleanExtra(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_received_intent_get_boolean_extra(
    reference: *const Reference, key: *const u8, len: usize, fallback: bool, result: *mut bool,
) -> *mut c_void {
    with_extras(reference, key, len, |bundle, key| {
        let value = bundle.map(|bundle| bundle.get_boolean(key, fallback)).transpose()?.unwrap_or(fallback);
        result.write(value);
        Ok(())
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same retained Context-issued Intent and UTF-8 key; sink borrows the original result.
// API: M:android.content.Intent#getStringExtra(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_received_intent_get_string_extra(
    reference: *const Reference, key: *const u8, len: usize, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void,
) -> *mut c_void {
    match with_extras(reference, key, len, |bundle, key| {
        bundle.map(|bundle| bundle.get_string_nullable(Some(key))).transpose().map(Option::flatten)
    }) {
        Ok(Some(value)) => receive(output, value.as_ptr(), value.len(), true),
        Ok(None) => receive(output, std::ptr::null(), 0, false),
        Err(failure) => failure.into_owned_handle(),
    }
}

fn battery_broadcast_extras(action: Option<&str>, payload: &[u8]) -> Result<Option<Bundle>, CallbackFailure> {
    if action != Some("android.intent.action.BATTERY_CHANGED") || payload.is_empty() {
        return Ok(None);
    }
    let battery = crate::native_battery_broadcast_payload::BatteryChangedExtras::decode(payload)
        .map_err(CallbackFailure::new)?;
    use BundleWriteValue::{Boolean, Integer, String as Text};
    let entries = [
        ("seq", Integer(battery.sequence)),
        ("status", Integer(battery.status)),
        ("health", Integer(battery.health)),
        ("present", Boolean(battery.present)),
        ("level", Integer(battery.level)),
        ("battery_low", Boolean(battery.battery_low)),
        ("scale", Integer(battery.scale)),
        ("icon-small", Integer(battery.icon_small)),
        ("plugged", Integer(battery.plugged)),
        ("voltage", Integer(battery.voltage)),
        ("temperature", Integer(battery.temperature)),
        ("technology", Text(Some(&battery.technology))),
        ("invalid_charger", Integer(battery.invalid_charger)),
        ("max_charging_current", Integer(battery.max_charging_current)),
        ("max_charging_voltage", Integer(battery.max_charging_voltage)),
        ("charge_counter", Integer(battery.charge_counter)),
        ("android.os.extra.CYCLE_COUNT", Integer(battery.cycle_count)),
        ("android.os.extra.CHARGING_STATUS", Integer(battery.charging_status)),
    ].map(|(key, value)| BundleWriteEntry { key, value });
    Bundle::from_typed_entries(&entries).map(Some).map_err(CallbackFailure::new)
}

fn keyguard_alarm_extras(action: Option<&str>, payload: &[u8]) -> Result<Option<Bundle>, CallbackFailure> {
    const DELAYED_KEYGUARD: &str = "com.android.internal.policy.impl.PhoneWindowManager.DELAYED_KEYGUARD";
    const DELAYED_PROFILE: &str = "com.android.internal.policy.impl.PhoneWindowManager.DELAYED_LOCK";
    if !matches!(action, Some(DELAYED_KEYGUARD | DELAYED_PROFILE)) || payload.is_empty() {
        return Ok(None);
    }
    // PendingIntent owns the original Intent Parcel for these protected alarms.
    intent_extras_from_payload(action, payload)
}

fn intent_extras_from_payload(action: Option<&str>, payload: &[u8]) -> Result<Option<Bundle>, CallbackFailure> {
    use binder::{binder_impl::Parcel, Parcelable};
    let mut parcel = Parcel::unmarshal(payload)
        .map_err(|status| native_binder_death::failure::status_to_callback_failure(status.into()))?;
    let mut intent = ParcelledIntent::default();
    intent.read_from_parcel(&parcel.borrowed())
        .map_err(|status| native_binder_death::failure::status_to_callback_failure(status.into()))?;
    if intent.value.action.as_deref() != action {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Intent payload does not match the delivered broadcast action".to_utf16_vec())));
    }
    Ok(intent.extras)
}

pub(super) fn prepare_error(error: crate::native_intent::ProcessEntryError) -> CallbackFailure {
    match error {
        crate::native_intent::ProcessEntryError::Original(failure) => failure,
        crate::native_intent::ProcessEntryError::Parcel(status) =>
            native_binder_death::failure::status_to_callback_failure(status.into()),
        error => CallbackFailure::new(error),
    }
}

fn unpaired(detail: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("Native {detail} is not paired")))
}

static INTENT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
