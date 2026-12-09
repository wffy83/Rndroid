// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService.systemReady on the one published service: original caller check,
//! Handler ordering, and unbounded PermissionMonitor completion wait.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::connectivity_resources::{ConnectivityResourceValues, ConnectivityResources};
use crate::constructor_tail::ConnectivityServiceProduction;
use crate::dns_resolver_callback::DnsResolverCallback;
use crate::handler_messages;
use crate::network_request_info::NetworkRequestInfo;
use crate::request_authority::RequestAuthority;
use crate::request_dispatch::RequestEvents;
use crate::request_map::AppRequestLookup;
use native_settings_int_sdk::NativeSettingsIntClient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::CallbackFailure;
use native_network_request_client::NetworkRequest;
use native_context_sdk::ConditionVariable;
use std::io;
use std::sync::Arc;

const SYSTEM_UID: i32 = 1000;
const EVENT_CONFIGURE_ALWAYS_ON_NETWORKS: i32 = 30;
const EVENT_MOBILE_DATA_PREFERRED_UIDS_CHANGED: i32 = 54;
const TETHERING_NAMESPACE: &str = "tethering";
const TETHERING_MODULE: &str = "com.android.tethering";

impl ConnectivityServiceProduction {
    /// SystemServer invokes this after publication and before NPMS's original latch wait.
    pub fn system_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if binder::ThreadState::get_calling_uid() as i32 != SYSTEM_UID {
            return Err(CallbackFailure::new(binder::Status::new_exception_str(
                binder::ExceptionCode::SECURITY, Some("Calling Uid is not system uid."))));
        }
        let prefix = &self.previous.previous.prefix;
        let enabled = native_net_device_config_utils_client::is_feature_enabled(
            &prefix.context, &self.device_config, TETHERING_NAMESPACE,
            "no_rematch_all_requests_on_register", TETHERING_MODULE, false)
            .map_err(CallbackFailure::new)?;
        prefix.flags.set_from_system_ready(enabled);

        // Same CS Handler. A callback exception precedes ConditionVariable.open, so the
        // original unbounded wait below remains unopened; enqueue alone is not readiness.
        let complete = Arc::new(ConditionVariable::new());
        let monitor = prefix.permission_monitor.clone();
        let settings = self.settings.clone();
        let finish = complete.clone();
        handler_messages::post(&prefix.handler, move || {
            monitor.start_monitoring(&settings)?;
            finish.open();
            Ok(())
        }).map_err(CallbackFailure::new)?;

        self.previous.previous.proxy.load_global_proxy(&self.settings)?;
        let dns = DnsResolverCallback::new(prefix.handler.clone(),
            self.previous.previous.networks.clone());
        *self.dns_callback.lock().unwrap_or_else(|error| error.into_inner()) = Some(dns.clone());
        if let Err(status) = dns.register(&prefix.dns_resolver) {
            if status.exception_code() == binder::ExceptionCode::NONE {
                // A non-Exception transport carrier cannot enter Java's catch(Exception).
                return Err(CallbackFailure::new(status));
            }
            native_log_output::error(native_log_output::MAIN, "ConnectivityService",
                &format!("Error registering DnsResolver unsolicited event callback: {status}"));
        }

        // mInitialBroadcast is null from construction: no earlier Native producer calls the
        // original sendStickyBroadcast path. This field is still the same service's ready bit.
        *self.system_ready.lock().unwrap_or_else(|error| error.into_inner()) = true;

        let context = prefix.context.clone();
        let settings = self.settings.clone();
        let resources = prefix.resources.clone();
        let requests = prefix.requests.clone();
        let request_events = self.request_events.clone();
        handler_messages::send(&prefix.handler, EVENT_CONFIGURE_ALWAYS_ON_NETWORKS,
            move || configure_always_on_networks(&context, &settings,
                &resources, &requests, &request_events)).map_err(CallbackFailure::new)?;

        let preferred = self.settings.secure_string_for_user(
            "mobile_data_preferred_uids", prefix.context.registration_user_id())?;
        if let Some(value) = preferred.as_deref().filter(|value| !value.is_empty()) {
            // The original ArraySet parser throws for malformed decimal elements before send.
            let uids = parse_mobile_data_preferred_uids(value)?;
            if !uids.is_empty() {
                handler_messages::send(&prefix.handler, EVENT_MOBILE_DATA_PREFERRED_UIDS_CHANGED,
                    move || update_mobile_data_preferred_uids(&uids))
                    .map_err(CallbackFailure::new)?;
            }
        }

        crate::bpf_pull::register(&prefix.context, prefix.bpf.clone())?;
        complete.block();
        Ok(())
    }

}

// Event 30 carries only the original fields it reads. The complete service also owns a
// Handler-confined DSCP tracker; sending Arc<ConnectivityServiceProduction> would falsely
// require that tracker's native handle to be Sync across the producer and Handler threads.
fn configure_always_on_networks(
    context: &NativeApplicationContext,
    settings: &NativeSettingsIntClient,
    resources: &ConnectivityResources,
    requests: &RequestAuthority,
    request_events: &RequestEvents,
) -> Result<(), CallbackFailure> {
    let mobile = settings.global("mobile_data_always_on", 1)? != 0;
    let wifi = settings.global("wifi_always_requested", 0)? != 0;
    let selected = resources.get().map_err(crate::connectivity_resources::ConnectivityResourcesError::into_callback_failure)?;
    let vehicle = ConnectivityResourceValues::new(&selected)
        .boolean(crate::resource_ids::CONFIG_VEHICLEINTERNALNETWORKALWAYSREQUESTED)
        .map_err(crate::connectivity_resources::ConnectivityResourcesError::into_callback_failure)?;
    let (mobile_request, wifi_request, vehicle_request) = requests.transport_defaults();
    for (request, enabled) in [(mobile_request, mobile), (wifi_request, wifi),
        (vehicle_request, vehicle)] {
        handle_always_on_network_request(context, requests, request_events, request, enabled)?;
    }
    Ok(())
}

fn handle_always_on_network_request(
    context: &NativeApplicationContext,
    requests: &RequestAuthority,
    request_events: &RequestEvents,
    request: &NetworkRequest,
    enabled: bool,
) -> Result<(), CallbackFailure> {
    let registered = !matches!(requests.map().get_for_app(request, SYSTEM_UID),
        AppRequestLookup::Missing);
    if enabled == registered { return Ok(()); }
    if enabled {
        let nri = NetworkRequestInfo::new(context, requests.counters(), request.clone(),
            SYSTEM_UID, None, None, 1, None, i32::MAX, None, None)
            .map_err(CallbackFailure::new)?;
        request_events.register_on_handler(nri)
    } else {
        request_events.release_on_handler(request.clone())
    }
}

fn update_mobile_data_preferred_uids(_uids: &[i32]) -> Result<(), CallbackFailure> {
    Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
        "ConnectivityService mobile data preferred UID netd rules are unpaired")))
}

fn uid_number_format_failure(input: &str) -> CallbackFailure {
    let message = format!("For input string: \"{input}\"");
    let failure = native_throwable_sdk::number_format_message(
        Some(&message.to_utf16_vec()));
    native_binder_failure_sdk::status_to_callback_failure(
        native_binder_failure_sdk::callback_failure_to_status(failure))
}

/// ConnectivitySettingsManager's String.split(";") then ArraySet<Integer>. Since
/// Integer.hashCode is the signed integer itself, iteration is ascending signed order.
fn parse_mobile_data_preferred_uids(text: &str) -> Result<Vec<i32>, CallbackFailure> {
    let mut parts: Vec<&str> = text.split(';').collect();
    while parts.last() == Some(&"") { parts.pop(); }
    let mut values = Vec::with_capacity(parts.len());
    for part in parts {
        let units = part.to_utf16_vec();
        let value = native_decimal_parse::i32_from_utf16(&units)
            .ok_or_else(|| uid_number_format_failure(part))?;
        values.push(value);
    }
    values.sort_unstable();
    values.dedup();
    Ok(values)
}
