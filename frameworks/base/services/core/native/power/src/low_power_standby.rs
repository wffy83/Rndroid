// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_power::model::{
    LowPowerStandbyPolicy,
    UidAllowedReasons, PER_USER_RANGE,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct LowPowerStandbyState {
    pub supported: bool,
    pub enabled_by_default: bool,
    pub enabled: bool,
    pub active: bool,
    pub interactive: bool,
    pub last_interactive_elapsed_millis: i64,
    pub standby_timeout_millis: i64,
    pub device_idle: bool,
    pub idle_since_non_interactive: bool,
    pub active_during_maintenance: bool,
    pub force_active: bool,
    pub custom_policy_enabled: bool,
    pub standby_ports_enabled: bool,
    pub policy: Option<LowPowerStandbyPolicy>,
    pub uid_allowed_reasons: UidAllowedReasons,
}

impl LowPowerStandbyState {
    pub fn new(supported: bool, enabled_by_default: bool, standby_timeout_millis: i64) -> Self {
        Self {
            supported,
            enabled_by_default,
            enabled: supported && enabled_by_default,
            active: false,
            interactive: true,
            last_interactive_elapsed_millis: 0,
            standby_timeout_millis: standby_timeout_millis.max(0),
            device_idle: false,
            idle_since_non_interactive: false,
            active_during_maintenance: false,
            force_active: false,
            custom_policy_enabled: false,
            standby_ports_enabled: false,
            policy: None,
            uid_allowed_reasons: BTreeMap::new(),
        }
    }

    pub fn effective_policy(&self) -> Option<LowPowerStandbyPolicy> {
        if !self.supported {
            None
        } else if self.custom_policy_enabled {
            Some(self.policy.clone().unwrap_or_default())
        } else {
            Some(LowPowerStandbyPolicy::default())
        }
    }

    pub fn recompute_active(&mut self, now_elapsed_millis: i64) -> Option<bool> {
        let timeout_expired = now_elapsed_millis - self.last_interactive_elapsed_millis
            >= self.standby_timeout_millis;
        let maintenance = self.idle_since_non_interactive && !self.device_idle;
        let active = self.force_active
            || (self.enabled
                && !self.interactive
                && timeout_expired
                && (!maintenance || self.active_during_maintenance));
        if active == self.active {
            None
        } else {
            self.active = active;
            Some(active)
        }
    }

    pub fn add_allowed_reason(&mut self, uid: u32, reason: u32) -> bool {
        if !self.supported || reason == 0 {
            return false;
        }
        let reasons = self.uid_allowed_reasons.entry(uid).or_default();
        let old = *reasons;
        *reasons |= reason;
        old != *reasons
    }

    pub fn remove_allowed_reason(&mut self, uid: u32, reason: u32) -> bool {
        let Some(reasons) = self.uid_allowed_reasons.get_mut(&uid) else {
            return false;
        };
        let old = *reasons;
        *reasons &= !reason;
        if *reasons == 0 {
            self.uid_allowed_reasons.remove(&uid);
        }
        old & reason != 0
    }

    pub fn allowlist(&self, users: &[u32], exempt_app_ids: &BTreeSet<u32>) -> Vec<u32> {
        let Some(policy) = self.effective_policy() else {
            return Vec::new();
        };
        let mut result = BTreeSet::new();
        for (&uid, &reasons) in &self.uid_allowed_reasons {
            if reasons & policy.allowed_reasons != 0 {
                result.insert(uid);
            }
        }
        for &app_id in exempt_app_ids {
            for &user_id in users {
                result.insert(user_id.saturating_mul(PER_USER_RANGE) + app_id);
            }
        }
        result.into_iter().collect()
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maintenance_window_deactivates_after_idle_was_seen() {
        let mut state = LowPowerStandbyState::new(true, true, 100);
        // Decision-state regression only. Production delivery belongs to the Controller's
        // registered broadcast receiver, not an inline PMS wake/sleep/idle callback.
        state.interactive = false;
        assert_eq!(state.recompute_active(100), Some(true));
        state.device_idle = true;
        state.idle_since_non_interactive = true;
        assert_eq!(state.recompute_active(110), None);
        state.device_idle = false;
        assert_eq!(state.recompute_active(120), Some(false));
        state.active_during_maintenance = true;
        assert_eq!(state.recompute_active(120), Some(true));
    }

    #[test]
    fn allowlist_expands_exempt_app_id_for_every_user() {
        let state = LowPowerStandbyState::new(true, true, 0);
        let result = state.allowlist(&[0, 10], &BTreeSet::from([12_345]));
        assert_eq!(result, vec![12_345, 1_012_345]);
    }
}
