// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/JobStatus.java
// Copyright (C) 2014 The Android Open Source Project

//! Mutable JobStatus state shared by the JobStore entry and all StateControllers.
//!
//! Controllers enter JobSchedulerService.mLock before changing this state. The Rust mutex only
//! protects a short field borrow; it must never remain held across a LocalService or callback.

use native_framework::native_job_info::JobInfo;

impl crate::native_job_store::StoredJob {
    /// Original JobStatus.toShortString. Clone views retain the SAME runtime
    /// allocation already used as JobStatus's identity by JobSet's ArraySet order.
    pub(crate) fn to_short_string(&self) -> String {
        let identity = ((std::sync::Arc::as_ptr(&self.runtime) as usize >> 3) & 0x7fff_ffff) as u32;
        let mut value = format!("{identity:x}");
        if let Some(namespace) = &self.key.namespace {
            value.push_str(&format!(" {{{namespace}}}"));
        }
        value.push_str(" #");
        value.push_str(&native_framework::native_user_handle::format_uid(self.key.calling_uid));
        value.push_str(&format!("/{} ", self.info.fields().id));
        value.push_str(self.battery_name().as_deref().unwrap_or("null"));
        value
    }
}

pub(crate) const CHARGING: u32 = 1;
pub(crate) const BATTERY_NOT_LOW: u32 = 1 << 1;
pub(crate) const IDLE: u32 = 1 << 2;
pub(crate) const STORAGE_NOT_LOW: u32 = 1 << 3;
pub(crate) const FLEXIBLE: u32 = 1 << 21;
pub(crate) const BACKGROUND_NOT_RESTRICTED: u32 = 1 << 22;
pub(crate) const PREFETCH: u32 = 1 << 23;
pub(crate) const WITHIN_QUOTA: u32 = 1 << 24;
pub(crate) const DEVICE_NOT_DOZING: u32 = 1 << 25;
pub(crate) const CONTENT_TRIGGER: u32 = 1 << 26;
pub(crate) const TARE_WEALTH: u32 = 1 << 27;
pub(crate) const CONNECTIVITY: u32 = 1 << 28;
pub(crate) const DEADLINE: u32 = 1 << 30;
pub(crate) const TIMING_DELAY: u32 = 1 << 31;

const INTEREST: u32 = CHARGING | BATTERY_NOT_LOW | STORAGE_NOT_LOW | TIMING_DELAY
    | CONNECTIVITY | IDLE | CONTENT_TRIGGER | PREFETCH | FLEXIBLE;
const RESTRICTED: u32 = BATTERY_NOT_LOW | CHARGING | CONNECTIVITY | IDLE;
const EXPEDITED: i32 = 1 << 4;
const USER_INITIATED: i32 = 1 << 5;
const DEMOTED_BY_USER: i32 = 1 << 1;
const DEMOTED_SYSTEM_UIJ: i32 = 1 << 2;

/// Original per-JobStatus mutable constraint, tracking and readiness fields. A restored record
/// has no execution history or dynamic constraints other than its restricted standby bucket.
#[derive(Clone)]
pub(crate) struct JobStatusState {
    pub(crate) required: u32,
    #[allow(dead_code)] // JobStatus dump/getPreferredConstraintFlags reader is outside this entry batch.
    pub(crate) preferred: u32,
    pub(crate) dynamic: u32,
    pub(crate) satisfied: u32,
    pub(crate) tracking_controllers: u32,
    pub(crate) uid_active: bool,
    pub(crate) user_bg_restricted: bool,
    /// Set by JobServiceContext only after a real foreground-flag execution starts.
    pub(crate) started_with_foreground_flag: bool,
    pub(crate) started_as_expedited_job: bool,
    pub(crate) started_as_user_initiated_job: bool,
    pub(crate) internal_flags: i32,
    pub(crate) num_failures: i32,
    pub(crate) num_system_stops: i32,
    pub(crate) enqueue_time: i64,
    pub(crate) made_pending: i64,
    pub(crate) made_active: i64,
    pub(crate) first_force_batched_time: i64,
    pub(crate) when_standby_deferred: i64,
    pub(crate) last_evaluated_bias: i32,
    pub(crate) override_state: i32,
    pub(crate) expedited_quota_approved: bool,
    pub(crate) expedited_tare_approved: bool,
    pub(crate) app_has_doze_exemption: bool,
    foreground_flag: bool,
    user_initiated: bool,
    pub(crate) ready_deadline: bool,
    pub(crate) ready_not_dozing: bool,
    pub(crate) ready_not_restricted_in_bg: bool,
    pub(crate) ready_within_quota: bool,
    pub(crate) ready_tare_wealth: bool,
    pub(crate) ready_dynamic: bool,
    pub(crate) reason_ready_to_unready: i32,
    pub(crate) change_index: usize,
    pub(crate) updated_elapsed: [i64; 10],
    pub(crate) status_history: [u32; 10],
    pub(crate) num_required_flexible: u32,
    #[allow(dead_code)] // FlexibilityController's enabled tracked-job adjustment is still gated.
    pub(crate) num_dropped_flexible: u32,
}

impl JobStatusState {
    pub(crate) fn restored(job: &JobInfo, earliest: i64, latest: i64,
        standby_bucket: i32, internal_flags: i32) -> Self {
        let fields = job.fields();
        let mut required = fields.constraints as u32;
        if job.required_network().is_some() { required |= CONNECTIVITY; }
        if earliest != 0 { required |= TIMING_DELAY; }
        if latest != i64::MAX { required |= DEADLINE; }
        if fields.flags & 4 != 0 { required |= PREFETCH; }
        // JobStore does not persist trigger-content URIs. A restored record cannot acquire
        // CONTENT_TRIGGER solely from a stale serialized boolean.
        let preferred = fields.preferred_constraints as u32;
        let num_required_flexible = if preferred != 0 && fields.flags & (EXPEDITED | USER_INITIATED) == 0
            && latest.saturating_sub(earliest) >= 3_600_000 {
            required |= FLEXIBLE;
            preferred.count_ones()
        } else { 0 };
        let dynamic = if standby_bucket == 5 {
            RESTRICTED & if required & CONNECTIVITY != 0 { u32::MAX } else { !CONNECTIVITY }
        } else { 0 };
        let ui_job = fields.flags & USER_INITIATED != 0
            && internal_flags & (DEMOTED_BY_USER | DEMOTED_SYSTEM_UIJ) == 0;
        let foreground_flag = fields.flags & 1 != 0;
        let ready_not_dozing = foreground_flag || ui_job;
        Self { required, preferred, dynamic, satisfied: 0, tracking_controllers: 0,
            uid_active: false, user_bg_restricted: false,
            started_with_foreground_flag: false, started_as_expedited_job: false,
            started_as_user_initiated_job: false, internal_flags,
            num_failures: 0, num_system_stops: 0,
            enqueue_time: 0, made_pending: 0, made_active: 0,
            first_force_batched_time: 0, when_standby_deferred: 0,
            last_evaluated_bias: 0, override_state: 0,
            expedited_quota_approved: false,
            expedited_tare_approved: false, app_has_doze_exemption: false,
            foreground_flag, user_initiated: ui_job,
            ready_deadline: false, ready_not_dozing, ready_not_restricted_in_bg: false,
            ready_within_quota: false, ready_tare_wealth: false, ready_dynamic: false,
            reason_ready_to_unready: 0, change_index: 0,
            updated_elapsed: [0; 10], status_history: [0; 10],
            num_required_flexible, num_dropped_flexible: 0 }
    }

    /// Mutates the same JobStatus fields after the caller has performed the original
    /// pre-change readiness query. mLock serializes this with all controller callbacks.
    pub(crate) fn update_constraint_fields(&mut self, bit: u32, now: i64, value: bool,
        periodic: bool, requested_expedited: bool) {
        if value { self.satisfied |= bit; } else { self.satisfied &= !bit; }
        self.ready_dynamic = self.dynamic != 0
            && self.dynamic == (self.satisfied & self.dynamic);
        self.updated_elapsed[self.change_index] = now;
        self.status_history[self.change_index] = self.satisfied;
        self.change_index = (self.change_index + 1) % self.status_history.len();
        match bit {
            DEADLINE => self.ready_deadline = !periodic && self.required & DEADLINE != 0 && value,
            DEVICE_NOT_DOZING => self.ready_not_dozing = value || self.can_run_in_doze(
                requested_expedited),
            BACKGROUND_NOT_RESTRICTED => self.ready_not_restricted_in_bg = value,
            WITHIN_QUOTA => self.ready_within_quota = value,
            TARE_WEALTH => self.ready_tare_wealth = value,
            _ => {},
        }
    }

    /// The post-update readiness check temporarily satisfies FLEXIBLE for any other bit.
    pub(crate) fn satisfaction_for_change(&self, bit: u32) -> u32 {
        if bit == FLEXIBLE { self.satisfied } else { self.satisfied | FLEXIBLE }
    }

    fn probe_with_constraint(&self, bit: u32) -> Self {
        let mut probe = self.clone();
        match bit {
            BACKGROUND_NOT_RESTRICTED => probe.ready_not_restricted_in_bg = true,
            DEADLINE => probe.ready_deadline = true,
            DEVICE_NOT_DOZING => probe.ready_not_dozing = true,
            TARE_WEALTH => probe.ready_tare_wealth = true,
            WITHIN_QUOTA => probe.ready_within_quota = true,
            _ => {
                probe.satisfied |= bit;
                probe.ready_dynamic = probe.dynamic != 0
                    && probe.dynamic == (probe.satisfied & probe.dynamic);
            },
        }
        probe
    }

    /// The original isReady gate precedes its effective-standby-bucket read.
    pub(crate) fn would_be_ready_gate(&self, bit: u32,
        requested_expedited: bool) -> bool {
        self.probe_with_constraint(bit).ready_gate(requested_expedited)
    }

    /// JobStatus.readinessStatusWithConstraint probes a copy of the same mutable fields.
    /// The original restores every temporary field before returning; cloning avoids exposing
    /// the speculative grant to another controller or callback on the Rust side.
    pub(crate) fn would_be_ready_with(&self, bit: u32, process_present: bool,
        bucket: i32, requested_expedited: bool) -> bool {
        let probe = self.probe_with_constraint(bit);
        probe.is_ready_with(probe.satisfaction_for_change(bit), process_present,
            bucket, requested_expedited)
    }

    /// Applies JobStatus.constraintToStopReason only when the old/new readiness edge changes.
    pub(crate) fn finish_constraint_change(&mut self, bit: u32, before: bool, after: bool) {
        if before && !after { self.reason_ready_to_unready =
            self.constraint_to_stop_reason(bit); }
        else if !before && after { self.reason_ready_to_unready = 0; }
    }

    pub(crate) fn set_expedited_tare_approved(&mut self, approved: bool,
        service_process_present: bool, effective_bucket: i32,
        requested_expedited: bool) -> bool {
        if self.expedited_tare_approved == approved { return false; }
        let was_ready = !approved && self.is_ready(service_process_present, effective_bucket,
            requested_expedited);
        self.expedited_tare_approved = approved;
        self.ready_not_dozing = self.satisfied & DEVICE_NOT_DOZING != 0
            || self.can_run_in_doze(requested_expedited);
        let ready = self.is_ready(service_process_present, effective_bucket,
            requested_expedited);
        if was_ready && !ready { self.reason_ready_to_unready = 10; }
        else if !was_ready && ready { self.reason_ready_to_unready = 0; }
        true
    }

    pub(crate) fn can_run_in_doze(&self, requested_expedited: bool) -> bool {
        self.app_has_doze_exemption || self.foreground_flag || self.user_initiated
            || (requested_expedited && self.expedited_quota_approved
                && self.expedited_tare_approved && self.dynamic & DEVICE_NOT_DOZING == 0)
    }

    pub(crate) fn can_run_in_battery_saver(&self, requested_expedited: bool) -> bool {
        self.internal_flags & 1 != 0 || self.user_initiated
            || (requested_expedited && self.expedited_quota_approved
                && self.expedited_tare_approved
                && self.dynamic & BACKGROUND_NOT_RESTRICTED == 0)
    }

    /// Returns the original battery-saver exemption and foreground-start marker together.
    pub(crate) fn background_state(&self, requested_expedited: bool) -> (bool, bool) {
        (self.can_run_in_battery_saver(requested_expedited),
            self.started_with_foreground_flag)
    }

    #[allow(dead_code)] // Read by the still-gated TARE affordability callback's JobStatus update.
    pub(crate) fn needs_bucket_for_tare_wealth(&self, wealth: bool,
        requested_expedited: bool) -> bool {
        self.may_enter_bucket_test(self.ready_tare_wealth, self.expedited_tare_approved,
            requested_expedited)
            || self.may_enter_bucket_test(wealth, self.expedited_tare_approved,
                requested_expedited)
    }

    pub(crate) fn needs_bucket_for_tare_approval(&self, approved: bool,
        requested_expedited: bool) -> bool {
        self.may_enter_bucket_test(self.ready_tare_wealth, self.expedited_tare_approved,
            requested_expedited)
            || self.may_enter_bucket_test(self.ready_tare_wealth, approved,
                requested_expedited)
    }

    fn may_enter_bucket_test(&self, wealth: bool, tare_approved: bool,
        requested_expedited: bool) -> bool {
        self.ready_dynamic || (self.ready_within_quota && wealth)
            || (requested_expedited && self.expedited_quota_approved && tare_approved)
    }

    pub(crate) fn is_ready(&self, service_process_present: bool, effective_bucket: i32,
        requested_expedited: bool) -> bool {
        self.is_ready_with(self.satisfied, service_process_present, effective_bucket,
            requested_expedited)
    }

    /// Returns false before the effective-bucket query when quota/dynamic/EJ all deny.
    pub(crate) fn ready_gate(&self, requested_expedited: bool) -> bool {
        let expedited = requested_expedited && self.expedited_quota_approved
            && self.expedited_tare_approved;
        !((!self.ready_within_quota || !self.ready_tare_wealth)
            && !self.ready_dynamic && !expedited)
    }

    /// Evaluates the cached implicit and requested constraints with a lazily read bucket.
    pub(crate) fn is_ready_with(&self, satisfied: u32, service_process_present: bool,
        effective_bucket: i32, requested_expedited: bool) -> bool {
        let expedited = requested_expedited && self.expedited_quota_approved
            && self.expedited_tare_approved;
        if ((!self.ready_within_quota || !self.ready_tare_wealth)
            && !self.ready_dynamic && !expedited) || effective_bucket == 4 { return false; }
        self.ready_not_dozing && self.ready_not_restricted_in_bg && service_process_present
            && (self.ready_deadline || (satisfied & INTEREST & self.required)
                == (self.required & INTEREST))
    }

    fn constraint_to_stop_reason(&self, bit: u32) -> i32 {
        match bit {
            BATTERY_NOT_LOW => if self.required & bit != 0 { 5 } else { 12 },
            CHARGING => if self.required & bit != 0 { 6 } else { 12 },
            CONNECTIVITY => 7,
            IDLE => if self.required & bit != 0 { 8 } else { 12 },
            STORAGE_NOT_LOW => 9,
            BACKGROUND_NOT_RESTRICTED => if self.user_bg_restricted { 11 } else { 4 },
            DEVICE_NOT_DOZING => 4,
            PREFETCH => 15,
            TARE_WEALTH | WITHIN_QUOTA => 10,
            _ => 0,
        }
    }
}
