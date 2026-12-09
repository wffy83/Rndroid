// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/statusbar/TileRequestTracker.java
// Copyright (C) 2021 The Android Open Source Project

//! Original TileRequestTracker state and constructor-owned uninstall receiver.
use native_framework::native_activity_thread_runtime::{self as runtime, BroadcastDelivery,
    BroadcastPendingResult, NativeBroadcastReceiver, NativeBroadcastReceiverBinding,
    NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{IntentFilter, Utf16ComponentName};
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const CLASS: &str = "com.android.server.statusbar.TileRequestTracker$1";
#[derive(Default)]
struct Fields {
    tracking: BTreeMap<i32, BTreeMap<Utf16ComponentName, i32>>,
    remove: Vec<Utf16ComponentName>,
}
/// Same original tracker, not a package cache or a new uninstall authority.
pub struct TileRequestTracker {
    context: Arc<NativeApplicationContext>,
    monitor: Monitor,
    fields: Mutex<Fields>,
    receiver: Mutex<Option<NativeBroadcastReceiverBinding>>,
}
impl TileRequestTracker {
    /// Registers both original actions and package scheme, as UserHandle.ALL,
    /// without permission or a replacement Handler. Failure does not unregister
    /// a dispatcher/filter already accepted by the original Context owner.
    pub fn new(context: Arc<NativeApplicationContext>) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { context, monitor: Monitor::new(),
            fields: Mutex::new(Fields::default()), receiver: Mutex::new(None) });
        let object = NativeBroadcastReceiverObject::new_with_class(CLASS,
            Box::new(UninstallReceiver(Arc::clone(&owner))));
        *owner.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = object.resident_binding();
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.PACKAGE_REMOVED");
        filter.add_action("android.intent.action.PACKAGE_DATA_CLEARED");
        filter.add_data_scheme("package");
        let registered = runtime::platform_receiver_in_context(&owner.context, &object, None)?;
        registered.register_filter(ReceiverRegistrationSpec { filter,
            package_name: owner.context.package_name(),
            feature_id: owner.context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("{CLASS}@{}", object.identity_hash_code())),
            required_permission: None, user_id: -1, flags: 0 })
            .map_err(runtime::ContextReceiverError::into_callback_failure)?;
        Ok(owner)
    }
    /// Original per-user/component three-denial threshold.
    pub fn should_be_denied(&self, user: i32, component: &Utf16ComponentName) -> bool {
        let _monitor = self.monitor.enter();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .tracking.get(&user).and_then(|entries| entries.get(component)).copied().unwrap_or(0) >= 3
    }
    /// Original increment, including Java int wrap; no persistence or new limit.
    pub fn add_denial(&self, user: i32, component: Utf16ComponentName) {
        let _monitor = self.monitor.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = fields.tracking.entry(user).or_default().entry(component).or_default();
        *count = count.wrapping_add(1);
    }
    /// Original delete retains the existing per-user SparseArrayMap container.
    pub fn reset_requests(&self, user: i32, component: &Utf16ComponentName) {
        let _monitor = self.monitor.enter();
        let _ = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .tracking.get_mut(&user).and_then(|entries| entries.remove(component));
    }
    fn uninstall(&self, delivery: &BroadcastDelivery) -> Result<(), CallbackFailure> {
        if delivery.intent.extra_replacing.unwrap_or(false) { return Ok(()); }
        // Original getData/getEncodedSchemeSpecificPart precedes hasExtra(UID).
        // Intent's existing nullable URI spelling is authoritative; this pure
        // StringUri component projection does not use IntentFilter's decoded SSP.
        let raw = delivery.intent.data_uri.as_ref().ok_or_else(
            native_framework::native_throwable_sdk::null_pointer_failure)?;
        let uri = native_framework::native_uri::StringUri::parse(raw);
        let package = uri.encoded_scheme_specific_part();
        let Some(uid) = delivery.intent.extra_uid else { return Ok(()); };
        let user = uid / 100_000;
        let _monitor = self.monitor.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.remove.clear();
        let matches: Vec<_> = fields.tracking.get(&user).into_iter().flat_map(|entries| entries.keys())
            .filter(|component| component.package_utf16() == package).cloned().collect();
        fields.remove.extend(matches);
        // The original scratch ArraySet remains populated after deletion, until
        // the next receiver clears it; do not turn this into a temporary filter.
        let remove = fields.remove.clone();
        if let Some(entries) = fields.tracking.get_mut(&user) {
            for component in remove { entries.remove(&component); }
        }
        Ok(())
    }
}
struct UninstallReceiver(Arc<TileRequestTracker>);
impl NativeBroadcastReceiver for UninstallReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> { self.0.uninstall(delivery).map_err(Into::into) }
}
