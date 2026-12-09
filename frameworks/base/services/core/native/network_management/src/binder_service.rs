// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached INetworkManagementService methods against the one NMS owner and its original locks.
use super::{lock, Core, TraceGuard, NETWORK_SETTINGS};
use binder::{ExceptionCode, Interface, SpIBinder, Status};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_network_management_client::NetworkManagementPolicy;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) struct NetworkManagementBinder(pub(super) Arc<Core>);
impl Interface for NetworkManagementBinder {}
impl NetworkManagementPolicy for NetworkManagementBinder {
    fn register_observer(&self, observer: SpIBinder) -> binder::Result<()> {
        self.0.check_network_stack()?;
        let _ = self.0.observers.register(observer)?;
        Ok(())
    }
    fn unregister_observer(&self, observer: SpIBinder) -> binder::Result<()> {
        self.0.check_network_stack()?;
        let _ = self.0.observers.unregister(&observer)?;
        Ok(())
    }
    fn set_interface_quota(&self, interface: &str, bytes: i64) -> binder::Result<()> {
        self.0.check_network_stack()?;
        let _quota = self.0.quota_monitor.enter();
        if lock(&self.0.state).quotas.contains_key(interface) {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some(&format!("iface {interface} already has quota")),
            ));
        }
        self.0
            .netd()?
            .bandwidth_set_interface_quota(interface, bytes)
            .map_err(super::illegal_state)?;
        lock(&self.0.state)
            .quotas
            .insert(interface.to_owned(), bytes);
        // The constructor's sole NetdTetheringStatsProvider.setInterfaceQuota is the original
        // no-op; a later external provider registration is not silently represented here.
        Ok(())
    }
    fn remove_interface_quota(&self, interface: &str) -> binder::Result<()> {
        self.0.check_network_stack()?;
        let _quota = self.0.quota_monitor.enter();
        if lock(&self.0.state).quotas.remove(interface).is_none() {
            return Ok(());
        }
        lock(&self.0.state).alerts.remove(interface);
        // Original state removal happens before the netd RPC and is not rolled back on failure.
        self.0
            .netd()?
            .bandwidth_remove_interface_quota(interface)
            .map_err(super::illegal_state)
    }
    fn set_uid_on_metered_network_denylist(&self, uid: i32, enabled: bool) -> binder::Result<()> {
        set_uid_metered(&self.0, uid, false, enabled)
    }
    fn set_uid_on_metered_network_allowlist(&self, uid: i32, enabled: bool) -> binder::Result<()> {
        set_uid_metered(&self.0, uid, true, enabled)
    }
    fn set_data_saver_mode_enabled(&self, enabled: bool) -> binder::Result<bool> {
        set_data_saver(&self.0, enabled)
    }
    fn set_uid_cleartext_network_policy(&self, uid: i32, policy: i32) -> binder::Result<()> {
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        if caller != uid {
            self.0.check_network_stack()?;
        }
        let _quota = self.0.quota_monitor.enter();
        let old = lock(&self.0.state)
            .cleartext
            .get(&uid)
            .copied()
            .unwrap_or(0);
        if old == policy {
            return Ok(());
        }
        if !lock(&self.0.state).strict_enabled {
            lock(&self.0.state).cleartext.insert(uid, policy);
            return Ok(());
        }
        if old != 0 && policy != 0 {
            apply_cleartext(&self.0, uid, 0)?;
        }
        apply_cleartext(&self.0, uid, policy)
    }
    fn is_bandwidth_control_enabled(&self) -> binder::Result<bool> {
        // API-34 NMS literally returns true, after real service construction/publication.
        Ok(true)
    }
    fn set_firewall_enabled(&self, enabled: bool) -> binder::Result<()> {
        set_firewall_enabled(&self.0, enabled)
    }
    fn set_firewall_uid_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()> {
        self.0.enforce_system_uid()?;
        let _quota = self.0.quota_monitor.enter();
        if update_firewall_rule(&self.0, chain, uid, rule)? {
            let manager = connectivity_manager(&self.0)?;
            manager
                .set_uid_firewall_rule(chain, uid, rule)
                .map_err(super::illegal_state)?;
        }
        Ok(())
    }
    fn set_firewall_uid_rules(
        &self,
        chain: i32,
        uids: &[i32],
        rules: &[i32],
    ) -> binder::Result<()> {
        self.0.enforce_system_uid()?;
        let _quota = self.0.quota_monitor.enter();
        let mut requested = BTreeMap::new();
        {
            // The original keeps mRulesLock continuously for the batch, including its
            // reverse-index writes/removals; update_firewall_rule reenters this Monitor.
            let _rules = self.0.rules_monitor.enter();
            let previous = lock(&self.0.state)
                .firewall_rules
                .get(&chain)
                .cloned()
                .unwrap_or_default();
            for index in (0..uids.len()).rev() {
                let rule = rules.get(index).copied().ok_or_else(|| {
                    Status::new_exception_str(
                        ExceptionCode::BAD_PARCELABLE,
                        Some("setFirewallUidRules rules array shorter than uids"),
                    )
                })?;
                let uid = uids[index];
                update_firewall_rule(&self.0, chain, uid, rule)?;
                requested.insert(uid, rule);
            }
            for uid in previous.keys().rev() {
                if !requested.contains_key(uid) {
                    update_firewall_rule(&self.0, chain, *uid, 0)?;
                }
            }
        }
        // Original CM.replaceFirewallChain executes under mQuotaLock after mRulesLock release,
        // even for an empty array. Its RuntimeException is warned and otherwise swallowed.
        let manager = connectivity_manager(&self.0)?;
        if let Err(error) = manager.replace_firewall_chain(chain, uids) {
            if error.exception_code() == ExceptionCode::NONE {
                return Err(error);
            }
            native_framework::native_log_output::warning(
                native_framework::native_log_output::MAIN,
                "NetworkManagement",
                &format!("Error flushing firewall chain {chain}: {error}"),
            );
        }
        Ok(())
    }
    fn set_firewall_chain_enabled(&self, chain: i32, enabled: bool) -> binder::Result<()> {
        self.0.enforce_system_uid()?;
        let _quota = self.0.quota_monitor.enter();
        {
            let _rules = self.0.rules_monitor.enter();
            let mut state = lock(&self.0.state);
            if state.firewall_chains.get(&chain).copied().unwrap_or(false) == enabled {
                return Ok(());
            }
            state.firewall_chains.insert(chain, enabled);
        }
        // Original writes mFirewallChainStates before validating the child chain.
        if !matches!(chain, 1..=5) {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Bad child chain: {chain}")),
            ));
        }
        let manager = connectivity_manager(&self.0)?;
        manager
            .set_firewall_chain_enabled(chain, enabled)
            .map_err(super::illegal_state)
    }
}

pub(super) fn set_uid_metered(
    core: &Core,
    uid: i32,
    allowlist: bool,
    enabled: bool,
) -> binder::Result<()> {
    core.check_network_stack()?;
    let _quota = core.quota_monitor.enter();
    let old = {
        let _rules = core.rules_monitor.enter();
        let state = lock(&core.state);
        let list = if allowlist {
            &state.allow_metered
        } else {
            &state.deny_metered
        };
        list.get(&uid).copied().unwrap_or(false)
    };
    if old == enabled {
        return Ok(());
    }
    let _trace = TraceGuard::begin("inetd bandwidth");
    let manager = connectivity_manager(core)?;
    let result = if allowlist {
        manager.update_metered_network_allow_list(uid, enabled)
    } else {
        manager.update_metered_network_deny_list(uid, enabled)
    };
    result.map_err(super::illegal_state)?;
    {
        let _rules = core.rules_monitor.enter();
        let mut state = lock(&core.state);
        let list = if allowlist {
            &mut state.allow_metered
        } else {
            &mut state.deny_metered
        };
        if enabled {
            list.insert(uid, true);
        } else {
            list.remove(&uid);
        }
    }
    Ok(())
}

fn connectivity_manager(
    core: &Core,
) -> binder::Result<native_framework::native_context_impl::NativeContextConnectivityManager> {
    core.context
        .connectivity_manager()
        .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?
        .ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("Context.getSystemService(ConnectivityManager.class) returned null"),
            )
        })
}

pub(super) fn set_data_saver(core: &Core, enabled: bool) -> binder::Result<bool> {
    let caller = BinderTransactionContext::capture();
    core.context.permission_enforcer()?.enforce_permission(
        NETWORK_SETTINGS,
        caller.calling_pid(),
        caller.calling_uid() as i32,
    )?;
    let _quota = core.quota_monitor.enter();
    if lock(&core.state).data_saver == enabled {
        return Ok(true);
    }
    let _trace = TraceGuard::begin("bandwidthEnableDataSaver");
    match core.netd()?.bandwidth_enable_data_saver(enabled) {
        Ok(changed) => {
            if changed {
                lock(&core.state).data_saver = enabled;
            } else {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::MAIN,
                    "NetworkManagement",
                    &format!("setDataSaverMode({enabled}): netd command silently failed"),
                );
            }
            Ok(changed)
        }
        Err(error) if error.is_remote_exception() => {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::MAIN,
                "NetworkManagement",
                &format!("setDataSaverMode({enabled}): netd command failed {error}"),
            );
            Ok(false)
        }
        Err(error) => Err(error.status()),
    }
}

fn apply_cleartext(core: &Core, uid: i32, policy: i32) -> binder::Result<()> {
    let penalty = match policy {
        0 => 1,
        1 => 2,
        2 => 3,
        _ => {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Unknown policy {policy}")),
            ))
        }
    };
    core.netd()?
        .strict_uid_cleartext_penalty(uid, penalty)
        .map_err(super::illegal_state)?;
    lock(&core.state).cleartext.insert(uid, policy);
    Ok(())
}

pub(super) fn set_firewall_enabled(core: &Core, enabled: bool) -> binder::Result<()> {
    core.enforce_system_uid()?;
    core.netd()?
        .firewall_set_type(if enabled { 0 } else { 1 })
        .map_err(super::illegal_state)?;
    lock(&core.state).firewall_enabled = enabled;
    Ok(())
}

fn update_firewall_rule(core: &Core, chain: i32, uid: i32, rule: i32) -> binder::Result<bool> {
    let _rules = core.rules_monitor.enter();
    let mut state = lock(&core.state);
    if !matches!(chain, 0..=5) {
        return Err(Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT,
            Some(&format!("Unknown chain:{chain}")),
        ));
    }
    let old = state
        .firewall_rules
        .get(&chain)
        .and_then(|rules| rules.get(&uid))
        .copied()
        .unwrap_or(0);
    if old == rule {
        return Ok(false);
    }
    let allowlist = if chain == 0 {
        state.firewall_enabled
    } else {
        chain != 2
    };
    let old_name = if allowlist { old == 1 } else { old != 2 };
    let new_name = if allowlist { rule == 1 } else { rule != 2 };
    let rules = state.firewall_rules.entry(chain).or_default();
    if rule == 0 {
        rules.remove(&uid);
    } else {
        rules.insert(uid, rule);
    }
    Ok(old_name != new_name)
}
