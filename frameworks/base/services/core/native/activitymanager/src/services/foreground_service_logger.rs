// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::ServiceId;
use native_framework::native_intent::ComponentName;
use std::collections::BTreeMap;

const API_TYPE_CAMERA: i32 = 1;
const API_TYPE_BLUETOOTH: i32 = 2;
const API_TYPE_LOCATION: i32 = 3;
const API_TYPE_MEDIA_PLAYBACK: i32 = 4;
const API_TYPE_AUDIO: i32 = 5;
const API_TYPE_MICROPHONE: i32 = 6;
const API_TYPE_PHONE_CALL: i32 = 7;
const API_TYPE_USB: i32 = 8;
const API_TYPE_CDM: i32 = 9;

pub(super) const API_STATE_BEGIN_WITH_FGS: i32 = 1;
pub(super) const API_STATE_END_WITH_FGS: i32 = 2;
pub(super) const API_STATE_END_WITHOUT_FGS: i32 = 3;

#[derive(Clone, Copy)]
struct ApiRecord {
    timestamp_millis: i64,
}

#[derive(Default)]
struct UidState {
    open_calls: BTreeMap<i32, ApiRecord>,
    closed_calls: BTreeMap<i32, ApiRecord>,
    opened_without_fgs_count: BTreeMap<i32, i32>,
    open_with_fgs_count: BTreeMap<i32, i32>,
    running_fgs: BTreeMap<i32, Vec<(ComponentName, ServiceId)>>,
    last_fgs_timestamp_millis: BTreeMap<i32, i64>,
    first_fgs_timestamp_millis: BTreeMap<i32, i64>,
}

#[derive(Clone, Copy)]
pub(super) enum ApiEventTarget {
    Service(ServiceId),
    NoForegroundService { uid: i32 },
}

#[derive(Clone, Copy)]
pub(super) struct ApiEventRequest {
    pub(super) target: ApiEventTarget,
    pub(super) api_state: i32,
    pub(super) api_type: i32,
    pub(super) timestamp_millis: i64,
    pub(super) first_fgs_timestamp_millis: Option<i64>,
    pub(super) last_fgs_timestamp_millis: Option<i64>,
}

#[derive(Default)]
pub(super) struct ForegroundServiceTypeLoggerState {
    uids: BTreeMap<i32, UidState>,
}

impl ForegroundServiceTypeLoggerState {
    pub(super) fn foreground_service_started(
        &mut self,
        uid: i32,
        service_id: ServiceId,
        component: &ComponentName,
        foreground_service_type: u32,
        now_millis: i64,
    ) -> Vec<ApiEventRequest> {
        let uid_state = self.uids.entry(uid).or_default();
        let mut found = Vec::new();
        for api_type in api_types_for_fgs_type(foreground_service_type) {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                uid_state.running_fgs.entry(api_type)
            {
                entry.insert(Vec::new());
                uid_state
                    .first_fgs_timestamp_millis
                    .insert(api_type, now_millis);
            }
            let running = uid_state
                .running_fgs
                .get_mut(&api_type)
                .expect("new foreground-service type disappeared");
            if let Some((_, existing)) = running
                .iter_mut()
                .find(|(running_component, _)| running_component == component)
            {
                *existing = service_id;
            } else {
                running.push((component.clone(), service_id));
            }

            if let Some(call) = uid_state.open_calls.remove(&api_type) {
                let opened_without = uid_state
                    .opened_without_fgs_count
                    .get(&api_type)
                    .copied()
                    .unwrap_or(0);
                uid_state
                    .open_with_fgs_count
                    .insert(api_type, opened_without);
                uid_state.opened_without_fgs_count.insert(api_type, 0);
                found.push((api_type, call.timestamp_millis));
            }
        }
        found
            .into_iter()
            .map(|(api_type, timestamp_millis)| {
                service_event_request(
                    uid_state,
                    service_id,
                    API_STATE_BEGIN_WITH_FGS,
                    api_type,
                    timestamp_millis,
                )
            })
            .collect()
    }

    pub(super) fn foreground_service_stopped(
        &mut self,
        uid: i32,
        service_id: ServiceId,
        component: &ComponentName,
        foreground_service_type: u32,
        now_millis: i64,
    ) -> Vec<ApiEventRequest> {
        let Some(uid_state) = self.uids.get_mut(&uid) else {
            log::warn!(
                "FGS stop logged with no start for uid={uid}, package={}",
                component.package_name()
            );
            return Vec::new();
        };
        let mut found = Vec::new();
        for api_type in api_types_for_fgs_type(foreground_service_type) {
            let Some(open_with_fgs_count) = uid_state.open_with_fgs_count.get(&api_type).copied()
            else {
                // Android 14 continues before removing the running record in this case. Retain
                // that ordering, including the resulting association, instead of repairing it.
                log::warn!(
                    "FGS API logger has no open-call count for uid={uid}, type={api_type}, package={}",
                    component.package_name()
                );
                continue;
            };
            if open_with_fgs_count == 0 {
                if let Some(call) = uid_state.closed_calls.remove(&api_type) {
                    found.push((api_type, call.timestamp_millis));
                }
            }

            let Some(running) = uid_state.running_fgs.get_mut(&api_type) else {
                log::warn!(
                    "FGS API logger cannot find running uid={uid}, type={api_type}, package={}",
                    component.package_name()
                );
                continue;
            };
            if let Some(index) = running
                .iter()
                .position(|(running_component, _)| running_component == component)
            {
                running.remove(index);
            }
            if running.is_empty() {
                uid_state.running_fgs.remove(&api_type);
                uid_state
                    .last_fgs_timestamp_millis
                    .insert(api_type, now_millis);
            }
        }
        found
            .into_iter()
            .map(|(api_type, timestamp_millis)| {
                service_event_request(
                    uid_state,
                    service_id,
                    API_STATE_END_WITH_FGS,
                    api_type,
                    timestamp_millis,
                )
            })
            .collect()
    }

    pub(super) fn api_begin(
        &mut self,
        api_type: i32,
        uid: i32,
        _pid: i32,
        now_millis: i64,
    ) -> Vec<ApiEventRequest> {
        let uid_state = self.uids.entry(uid).or_default();
        if !uid_state.running_fgs.contains_key(&api_type) {
            let opened_without = uid_state
                .opened_without_fgs_count
                .entry(api_type)
                .or_insert(0);
            if !uid_state.open_calls.contains_key(&api_type) || *opened_without == 0 {
                uid_state.open_calls.insert(
                    api_type,
                    ApiRecord {
                        timestamp_millis: now_millis,
                    },
                );
            }
            *opened_without = opened_without.saturating_add(1);
            return Vec::new();
        }

        let open_count = uid_state.open_with_fgs_count.entry(api_type).or_insert(0);
        *open_count = open_count.saturating_add(1);
        if *open_count != 1 {
            return Vec::new();
        }
        uid_state
            .running_fgs
            .get(&api_type)
            .into_iter()
            .flatten()
            .map(|(_, service_id)| {
                service_event_request(
                    uid_state,
                    *service_id,
                    API_STATE_BEGIN_WITH_FGS,
                    api_type,
                    now_millis,
                )
            })
            .collect()
    }

    pub(super) fn api_end(
        &mut self,
        api_type: i32,
        uid: i32,
        _pid: i32,
        now_millis: i64,
    ) -> Vec<ApiEventRequest> {
        let Some(uid_state) = self.uids.get_mut(&uid) else {
            log::warn!("FGS API end called before begin for uid={uid}, type={api_type}");
            return Vec::new();
        };
        if let Some(open_with_fgs_count) = uid_state.open_with_fgs_count.get_mut(&api_type) {
            if *open_with_fgs_count != 0 {
                *open_with_fgs_count -= 1;
            }
            if !uid_state.running_fgs.contains_key(&api_type) && *open_with_fgs_count == 0 {
                uid_state.open_with_fgs_count.remove(&api_type);
                return vec![ApiEventRequest {
                    target: ApiEventTarget::NoForegroundService { uid },
                    api_state: API_STATE_END_WITHOUT_FGS,
                    api_type,
                    timestamp_millis: now_millis,
                    first_fgs_timestamp_millis: None,
                    last_fgs_timestamp_millis: uid_state
                        .last_fgs_timestamp_millis
                        .get(&api_type)
                        .copied(),
                }];
            }
        }

        let opened_without = uid_state
            .opened_without_fgs_count
            .entry(api_type)
            .or_insert(0);
        if *opened_without != 0 {
            *opened_without -= 1;
            return Vec::new();
        }
        uid_state.closed_calls.insert(
            api_type,
            ApiRecord {
                timestamp_millis: now_millis,
            },
        );
        Vec::new()
    }

    pub(super) fn api_state_changed(
        &mut self,
        api_type: i32,
        uid: i32,
        _pid: i32,
        api_state: i32,
        now_millis: i64,
    ) -> Result<Vec<ApiEventRequest>, String> {
        let uid_state = self.uids.get(&uid).ok_or_else(|| {
            format!("FGS API state change called before uid state exists: uid={uid}")
        })?;
        Ok(uid_state
            .running_fgs
            .get(&api_type)
            .into_iter()
            .flatten()
            .map(|(_, service_id)| {
                service_event_request(uid_state, *service_id, api_state, api_type, now_millis)
            })
            .collect())
    }
}

fn service_event_request(
    uid_state: &UidState,
    service_id: ServiceId,
    api_state: i32,
    api_type: i32,
    timestamp_millis: i64,
) -> ApiEventRequest {
    ApiEventRequest {
        target: ApiEventTarget::Service(service_id),
        api_state,
        api_type,
        timestamp_millis,
        first_fgs_timestamp_millis: uid_state.first_fgs_timestamp_millis.get(&api_type).copied(),
        last_fgs_timestamp_millis: uid_state.last_fgs_timestamp_millis.get(&api_type).copied(),
    }
}

fn api_types_for_fgs_type(foreground_service_type: u32) -> Vec<i32> {
    let mut types = Vec::with_capacity(9);
    if foreground_service_type & super::FOREGROUND_SERVICE_TYPE_CAMERA != 0 {
        types.push(API_TYPE_CAMERA);
    }
    if foreground_service_type & super::FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE != 0 {
        types.push(API_TYPE_BLUETOOTH);
        types.push(API_TYPE_USB);
        types.push(API_TYPE_CDM);
    }
    if foreground_service_type & super::FOREGROUND_SERVICE_TYPE_LOCATION != 0 {
        types.push(API_TYPE_LOCATION);
    }
    if foreground_service_type & super::FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK != 0 {
        types.push(API_TYPE_AUDIO);
        types.push(API_TYPE_MEDIA_PLAYBACK);
    }
    if foreground_service_type & super::FOREGROUND_SERVICE_TYPE_MICROPHONE != 0 {
        types.push(API_TYPE_MICROPHONE);
    }
    if foreground_service_type & super::FOREGROUND_SERVICE_TYPE_PHONE_CALL != 0 {
        types.push(API_TYPE_PHONE_CALL);
    }
    types
}
