// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager-owned DeviceIdle allowlist state and `ActivityManagerInternal` projection.
//!
//! DeviceIdle owns exemption membership. AMS retains the arrays it receives, the foreground-
//! service temporary admission records, and the active-UID/OOM consequences, matching API 34.

#![allow(missing_docs)]

use super::broadcast::{
    BroadcastTemporaryAllowlistRequest, BroadcastTemporaryAllowlistSource,
    BroadcastDeliveryGroupPolicy, BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority,
    BroadcastRequest, BroadcastResult, FLAG_RECEIVER_REGISTERED_ONLY,
};
use super::fgs_temp_allowlist::FgsTempAllowList;
use super::oom_adjuster::OomAdjusterAuthority;
use super::services::ServiceDeviceIdleAllowlistSource;
use super::SharedActivityManagerState;
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_framework::native_intent::Intent;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const PER_USER_RANGE: i32 = 100_000;
const USER_SYSTEM: i32 = 0;
const ACTION_POWER_SAVE_TEMP_WHITELIST_CHANGED: &str =
    "android.os.action.POWER_SAVE_TEMP_WHITELIST_CHANGED";
pub const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;
pub const REASON_SYSTEM_ALLOW_LISTED: i32 = 300;
pub const REASON_ALARM_MANAGER_ALARM_CLOCK: i32 = 301;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FgsTempAllowListItem {
    pub duration_millis: i64,
    pub reason_code: i32,
    pub reason: Option<String>,
    pub calling_uid: i32,
}

#[derive(Default)]
struct State {
    all_app_ids: Vec<i32>,
    except_idle_app_ids: Vec<i32>,
    temporary_app_ids: Vec<i32>,
}

/// AMS's original pending temporary allowlist entry, kept until its UI Handler pushes it.
pub struct PendingTempAllowlist {
    pub target_uid: i32,
    pub duration_millis: i64,
    pub tag: Option<String>,
    pub allowlist_type: i32,
    pub reason_code: i32,
    pub calling_uid: i32,
}

/// Separate synchronized SparseArray owned by AMS, not DeviceIdle's installed allowlist.
#[derive(Clone, Default)]
pub struct PendingTempAllowlists {
    entries: Arc<Mutex<BTreeMap<i32, Arc<PendingTempAllowlist>>>>,
}

impl PendingTempAllowlists {
    pub fn contains_uid(&self, uid: i32) -> bool { lock_unpoisoned(&self.entries).contains_key(&uid) }

    pub fn put(&self, entry: Arc<PendingTempAllowlist>) {
        lock_unpoisoned(&self.entries).insert(entry.target_uid, entry);
    }

    fn snapshot(&self) -> Vec<Arc<PendingTempAllowlist>> {
        lock_unpoisoned(&self.entries).values().cloned().collect()
    }

    pub fn remove_if_same(&self, entry: &Arc<PendingTempAllowlist>) -> bool {
        let mut entries = lock_unpoisoned(&self.entries);
        if entries.get(&entry.target_uid).map_or(false, |current| Arc::ptr_eq(current, entry)) {
            entries.remove(&entry.target_uid);
            true
        } else { false }
    }
}

/// The original nullable AMS.mLocalDeviceIdleController, captured at systemReady.
#[cfg(native_services_image)]
pub type ActivityManagerDeviceIdle =
    crate::native_device_idle::NativeDeviceIdleVerificationAllowlistLocalService;

#[cfg(not(native_services_image))]
pub type ActivityManagerDeviceIdle = dyn ActivityManagerDeviceIdleInternal;

/// The original LocalService contract in standalone reference builds.
#[cfg(not(native_services_image))]
pub trait ActivityManagerDeviceIdleInternal: Send + Sync {
    fn temp_allowlist_type(&self, reason: i32, default_type: i32) -> Result<i32, CallbackFailure>;
    fn add_power_save_temp_allowlist_app_direct(&self, entry: &PendingTempAllowlist)
        -> Result<(), CallbackFailure>;
}

struct TemporaryAllowlistState {
    ams: SharedActivityManagerState,
    process_lock: Arc<parking_lot::ReentrantMutex<()>>,
    pending: PendingTempAllowlists,
    // Inward projection of the SAME reference strongly retained by AMS's
    // BootLifecycle field. DeviceIdle itself owns an AMS callback, so another
    // resident strong edge here would introduce a native two-owner cycle.
    local: Mutex<Option<Weak<ActivityManagerDeviceIdle>>>,
}

impl TemporaryAllowlistState {
    fn local(&self) -> Result<Option<Arc<ActivityManagerDeviceIdle>>, CallbackFailure> {
        let local = lock_unpoisoned(&self.local).clone();
        match local {
            None => Ok(None),
            Some(local) => local.upgrade().map(Some).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                    "AMS captured DeviceIdle reference lost its original lifecycle root"))),
        }
    }

    fn push(&self) -> Result<(), CallbackFailure> {
        // Keep each SAME PendingTempAllowlist object resident while DeviceIdle is
        // invoked without AMS/mProcLock; replacement requests may arrive meanwhile.
        let pending = {
            let _ams = self.ams.lock_owner();
            let _process = self.process_lock.lock();
            self.pending.snapshot()
        };
        let local = self.local()?;
        if let Some(local) = local {
            for entry in &pending {
                #[cfg(native_services_image)]
                let _ = local.add_power_save_temp_allowlist_app_direct(
                    crate::native_device_idle::DirectTemporaryAllowlistRequest {
                        calling_uid: entry.calling_uid,
                        uid: entry.target_uid,
                        duration_millis: entry.duration_millis,
                        temp_allowlist_type: entry.allowlist_type,
                        sync: true,
                        reason_code: entry.reason_code,
                        reason: entry.tag.clone(),
                    },
                ).map_err(|error| match error.downcast::<CallbackFailure>() {
                    Ok(error) => *error,
                    Err(error) => CallbackFailure::from_boxed(error),
                })?;
                #[cfg(not(native_services_image))]
                local.add_power_save_temp_allowlist_app_direct(entry)?;
            }
        }
        let _ams = self.ams.lock_owner();
        let _process = self.process_lock.lock();
        for entry in pending { self.pending.remove_if_same(&entry); }
        Ok(())
    }
}

struct PushTemporaryAllowlist;
struct TemporaryAllowlistMessage {
    owner: Arc<TemporaryAllowlistState>,
    // Handler MSG68 is an independent escape, not the resident inward edge.
    _source: Option<Arc<ActivityManagerDeviceIdle>>,
}
impl TypedEventDispatcher<TemporaryAllowlistMessage> for PushTemporaryAllowlist {
    fn dispatch(&self, _message: TemporaryAllowlistMessage) {
        unreachable!("AMS UiHandler temporary allowlist uses fallible dispatch")
    }
    fn try_dispatch(&self, message: TemporaryAllowlistMessage) -> Result<(), CallbackFailure> {
        // MSG68 retains the same DeviceIdle service until after the AMS projection returns.
        message.owner.push()
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The exact AMS-local state reached by `ActivityManagerInternal` DeviceIdle callbacks.
#[derive(Clone)]
pub struct ActivityManagerDeviceIdleAuthority {
    state: Arc<Mutex<State>>,
    fgs_start_temp_allowlist: Arc<FgsTempAllowList<FgsTempAllowListItem>>,
    oom_adjuster: Arc<OomAdjusterAuthority>,
    temporary: Arc<TemporaryAllowlistState>,
    push_temporary: TypedHandler<TemporaryAllowlistMessage>,
}

impl ActivityManagerDeviceIdleAuthority {
    pub fn new(oom_adjuster: Arc<OomAdjusterAuthority>, ams: SharedActivityManagerState,
        process_lock: Arc<parking_lot::ReentrantMutex<()>>, ui_handler: &Handler,
        pending: PendingTempAllowlists) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            fgs_start_temp_allowlist: Arc::new(FgsTempAllowList::new()),
            oom_adjuster,
            temporary: Arc::new(TemporaryAllowlistState {
                ams, process_lock, pending, local: Mutex::new(None),
            }),
            push_temporary: ui_handler.typed(Arc::new(PushTemporaryAllowlist)),
        }
    }

    /// Assignment at AMS.systemReady's original LocalServices capture point.
    pub fn set_local_device_idle_controller(&self,
        local: Arc<ActivityManagerDeviceIdle>) {
        let previous = {
            let mut slot = lock_unpoisoned(&self.temporary.local);
            slot.replace(Arc::downgrade(&local))
        };
        drop(previous);
    }

    /// Original tempAllowlistUidLocked: AMS then mProcLock cover the complete prefix.
    pub fn temp_allowlist_uid(&self, target_uid: i32, duration: i64, reason_code: i32,
        reason: Option<String>, default_type: i32, calling_uid: i32)
        -> Result<(), CallbackFailure> {
        let _ams = self.temporary.ams.lock_owner();
        let _process = self.temporary.process_lock.lock();
        let local = self.temporary.local()?;
        let allowlist_type = match local.as_ref() {
            Some(local) => {
                let result = local.temp_allowlist_type(reason_code, default_type);
                #[cfg(native_services_image)]
                let result = result.map_err(|error| CallbackFailure::from_boxed(error.into()));
                result?
            }
            None => default_type,
        };
        if allowlist_type == -1 { return Ok(()); }
        self.temporary.pending.put(Arc::new(PendingTempAllowlist {
            target_uid, duration_millis: duration, tag: reason.clone(),
            allowlist_type, reason_code, calling_uid,
        }));
        self.oom_adjuster.set_uid_temp_allowlist_state(target_uid, true)?;
        match self.push_temporary.send(TemporaryAllowlistMessage {
                owner: self.temporary.clone(), _source: local,
            },
            MessageOptions { what: 68, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => (),
            Err(HandlerError::CallbackFailed(error)) => return Err(error),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        if allowlist_type == TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED {
            self.fgs_start_temp_allowlist.add(target_uid, duration, FgsTempAllowListItem {
                duration_millis: duration, reason_code, reason, calling_uid,
            });
        }
        Ok(())
    }

    /// API-34 `ActivityManagerInternal.setDeviceIdleAllowlist`.
    pub fn set_device_idle_allowlist(
        &self,
        all_app_ids: &[i32],
        except_idle_app_ids: &[i32],
    ) -> Result<(), String> {
        validate_sorted_app_ids(all_app_ids)?;
        validate_sorted_app_ids(except_idle_app_ids)?;
        let mut state = self.lock_state();
        state.all_app_ids = all_app_ids.to_vec();
        state.except_idle_app_ids = except_idle_app_ids.to_vec();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    /// API-34 `ActivityManagerInternal.updateDeviceIdleTempAllowlist`.
    pub fn update_device_idle_temp_allowlist(
        &self,
        complete_app_ids: Option<&[i32]>,
        changing_uid: i32,
        adding: bool,
        duration_millis: i64,
        allowlist_type: i32,
        reason_code: i32,
        reason: Option<&str>,
        calling_uid: i32,
    ) -> Result<(), CallbackFailure> {
        let _ams = self.temporary.ams.lock_owner();
        let _process = self.temporary.process_lock.lock();
        if let Some(app_ids) = complete_app_ids {
            self.lock_state().temporary_app_ids = app_ids.to_vec();
        }
        if adding {
            if allowlist_type == TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED {
                self.fgs_start_temp_allowlist.add(
                    changing_uid,
                    duration_millis,
                    FgsTempAllowListItem {
                        duration_millis,
                        reason_code,
                        reason: reason.map(str::to_owned),
                        calling_uid,
                    },
                );
            }
        } else {
            self.fgs_start_temp_allowlist.remove_uid(changing_uid);
        }
        self.oom_adjuster
            .set_app_id_temp_allowlist_state(changing_uid, adding)?;
        Ok(())
    }

    /// AMS's combined permanent/temporary DeviceIdle membership query.
    pub fn is_on_device_idle_allowlist(&self, uid: i32, allow_except_idle_too: bool) -> bool {
        let app_id = uid % PER_USER_RANGE;
        let state = self.lock_state();
        let permanent = if allow_except_idle_too {
            &state.except_idle_app_ids
        } else {
            &state.all_app_ids
        };
        permanent.binary_search(&app_id).is_ok()
            || state.temporary_app_ids.binary_search(&app_id).is_ok()
    }

    /// ProcessList's first UidRecord reads only AMS.mDeviceIdleTempAllowlist, not permanent IDs.
    pub fn is_temporary_app_id_allowlisted(&self, uid: i32) -> bool {
        let app_id = uid % PER_USER_RANGE;
        self.lock_state().temporary_app_ids.binary_search(&app_id).is_ok()
    }

    /// ProcessList removes the original AMS mFgsStartTempAllowList UID after the final process.
    pub fn remove_fgs_start_temp_allowlist_uid(&self, application_uid: i32) {
        self.fgs_start_temp_allowlist.remove_uid(application_uid);
    }

    /// AMS's `isAllowlistedForFgsStartLOSP`, retaining the originating reason record.
    pub fn fgs_start_allowlist_item(&self, uid: i32) -> Option<FgsTempAllowListItem> {
        let app_id = uid % PER_USER_RANGE;
        if self
            .lock_state()
            .except_idle_app_ids
            .binary_search(&app_id)
            .is_ok()
        {
            return Some(FgsTempAllowListItem {
                duration_millis: i64::MAX,
                reason_code: REASON_SYSTEM_ALLOW_LISTED,
                reason: Some(String::new()),
                calling_uid: -1,
            });
        }
        self.fgs_start_temp_allowlist.get(uid).map(|(_, item)| item)
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl ServiceDeviceIdleAllowlistSource for ActivityManagerDeviceIdleAuthority {
    fn fgs_start_allowlist_item(&self, uid: u32) -> Option<FgsTempAllowListItem> {
        i32::try_from(uid)
            .ok()
            .and_then(|uid| self.fgs_start_allowlist_item(uid))
    }
}

impl BroadcastTemporaryAllowlistSource for ActivityManagerDeviceIdleAuthority {
    fn apply_temporary_allowlist(&self, request: BroadcastTemporaryAllowlistRequest)
        -> Result<(), CallbackFailure> {
        if request.allowlist_type ==
            native_framework::native_power_exemption_manager::TEMPORARY_ALLOW_LIST_TYPE_APP_FREEZING_DELAYED {
            // This separate, non-boot option invokes CachedAppOptimizer.unfreezeTemporarily.
            // Do not replace that behavior by granting a power/FGS exemption.
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Broadcast APP_FREEZING_DELAYED original CachedAppOptimizer receiver is unpaired")));
        }
        self.temp_allowlist_uid(request.target_uid as i32, request.duration_millis as i64,
            request.reason_code, request.reason, request.allowlist_type, request.calling_uid as i32)
    }
}

/// Narrow AMS/BroadcastQueue projection used by DeviceIdle's changed notification.
#[derive(Clone)]
pub struct ActivityManagerDeviceIdleBroadcastProjection {
    broadcasts: BroadcastQueueAuthority,
}

impl ActivityManagerDeviceIdleBroadcastProjection {
    pub fn new(broadcasts: BroadcastQueueAuthority) -> Self {
        Self { broadcasts }
    }

    /// API-34 registered-only, most-recent, defer-until-active system-user broadcast.
    pub fn power_save_temp_allowlist_changed(&self) -> Result<(), String> {
        self.broadcasts
            .send_broadcast_from_system_server(BroadcastRequest {
                intent: Intent {
                    action: Some(ACTION_POWER_SAVE_TEMP_WHITELIST_CHANGED.to_owned()),
                    flags: FLAG_RECEIVER_REGISTERED_ONLY,
                    ..Intent::default()
                },
                payload: BroadcastPayload::default(),
                payload_filter: None,
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: BroadcastOptions {
                    defer_until_active: true,
                    delivery_group_policy: BroadcastDeliveryGroupPolicy::MostRecent,
                    ..BroadcastOptions::default()
                },
                result_to: None,
                initial_result: BroadcastResult::default(),
                ordered: false,
                sticky: false,
                user_id: USER_SYSTEM,
                timeout_exempt: false,
                share_identity: false,
                background_start_privileges:
                    super::background_start::BackgroundStartPrivileges::None,
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

fn validate_sorted_app_ids(app_ids: &[i32]) -> Result<(), String> {
    if app_ids
        .iter()
        .any(|app_id| *app_id < 0 || *app_id >= PER_USER_RANGE)
    {
        return Err("DeviceIdle allowlist contains an invalid appId".to_owned());
    }
    if app_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err("DeviceIdle allowlist appIds are not strictly sorted".to_owned());
    }
    Ok(())
}
