// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DevicePolicyEngine.removePoliciesForAdmin and its original per-policy live suffix.
//! The caller owns the existing DPMS monitor. Short state borrows never span a foreign owner;
//! failure preserves the already-applied policy/effect prefix, rather than committing a clone.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::*;
use native_binder_process::BinderCallingIdentity;

impl DevicePolicyAuthority {
    pub(super) fn remove_registered_engine_policies_for_admin(&self, admin: &EnforcingAdmin,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        let _monitor = self.monitor.enter();
        let global = lock_state(self).engine.global.keys().cloned().collect::<Vec<_>>();
        for key in global {
            let contains = lock_state(self).engine.global.get(&key)
                .map_or(false, |policy| policy.policies.iter().any(|entry| &entry.admin == admin));
            if contains { self.remove_registered_global_policy(&key, admin, receiver, dispatch)?; }
        }
        // SparseArray user iteration is live; each user's key set is copied before callbacks.
        let mut index = 0;
        loop {
            let user = lock_state(self).engine.local.keys().nth(index).copied();
            let Some(user) = user else { break; };
            let keys = lock_state(self).engine.local[&user].keys().cloned().collect::<Vec<_>>();
            for key in keys {
                let contains = lock_state(self).engine.local.get(&user).and_then(|policies| policies.get(&key))
                    .map_or(false, |policy| policy.policies.iter().any(|entry| &entry.admin == admin));
                if contains { self.remove_registered_local_policy(&key, admin, user, receiver, dispatch)?; }
            }
            index += 1;
        }
        // An orphan enforcing-admin record without policies is an exact no-op in AOSP.
        Ok(())
    }

    fn remove_registered_global_policy(&self, key: &str, admin: &EnforcingAdmin,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        let (identifier, argument) = policy::split_engine_storage_key(key);
        let definition = removal_definition(&identifier)?;
        let changed = {
            let mut state = lock_state(self);
            let policy = state.engine.global.get_mut(key).ok_or_else(||
                DevicePolicyError::IllegalState("Global removal PolicyState vanished".to_owned()))?;
            let old = policy.resolved.clone();
            policy.remove(admin);
            policy.resolved = resolved_policy_value(definition, policy.policies.clone());
            old != policy.resolved
        };
        if changed {
            self.dispatch_removed_engine_value(&identifier, argument.as_deref(), USER_NULL, true, dispatch)?;
            let effects = policy_changed_effects(lock_state(self).engine.global.get(key), admin, key, USER_NULL);
            for effect in effects { dispatch(effect)?; }
            let _identity = BinderCallingIdentity::clear();
            receiver.policy_state_changed(-1)?;
        }
        if !definition.global_only() {
            let mut index = 0;
            loop {
                let user = lock_state(self).engine.local.keys().nth(index).copied();
                let Some(user) = user else { break; };
                let changed = refresh_removed_local_resolution(&mut lock_state(self), key, user, definition);
                if changed {
                    self.dispatch_removed_engine_value(&identifier, argument.as_deref(), user, false, dispatch)?;
                    let effects = policy_changed_effects(lock_state(self).engine.local.get(&user)
                        .and_then(|policies| policies.get(key)), admin, key, user);
                    for effect in effects { dispatch(effect)?; }
                }
                index += 1;
            }
        }
        dispatch(cleared_result(admin, key, USER_NULL, true))?;
        {
            let mut state = lock_state(self);
            if state.engine.global.get(key).map_or(false, |policy| policy.policies.is_empty()) {
                state.engine.global.remove(key);
            }
        }
        self.finish_registered_policy_remove(admin, dispatch)?;
        self.write_registered_engine()
    }

    fn remove_registered_local_policy(&self, key: &str, admin: &EnforcingAdmin, user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        let (identifier, argument) = policy::split_engine_storage_key(key);
        let definition = removal_definition(&identifier)?;
        let changed = {
            let mut state = lock_state(self);
            let Some(policy) = state.engine.local.get_mut(&user).and_then(|policies| policies.get_mut(key))
                else { return Ok(()); };
            let removed = policy.remove(admin);
            if definition.non_coexistable() || !removed { false }
            else { refresh_removed_local_resolution(&mut state, key, user, definition) }
        };
        if definition.non_coexistable() {
            // The original setter removes this admin then enforces null even if other entries
            // remain. It has no changed/clear-result broadcasts or inheritance recursion.
            let mut value = resolved_engine_policy(&lock_state(self), &identifier, argument.as_deref(), user, false);
            value.value = None;
            dispatch(DevicePolicyEffect::EnginePolicy(value))?;
        } else {
            if changed {
                self.dispatch_removed_engine_value(&identifier, argument.as_deref(), user, false, dispatch)?;
                let effects = {
                    let state = lock_state(self);
                    let mut effects = policy_changed_effects(state.engine.local.get(&user)
                        .and_then(|policies| policies.get(key)), admin, key, user);
                    effects.extend(policy_changed_effects(state.engine.global.get(key), admin, key, user));
                    effects
                };
                for effect in effects { dispatch(effect)?; }
                let _identity = BinderCallingIdentity::clear();
                receiver.policy_state_changed(user)?;
            }
            dispatch(cleared_result(admin, key, user, false))?;
        }
        {
            let mut state = lock_state(self);
            if let Some(policies) = state.engine.local.get_mut(&user) {
                if policies.get(key).map_or(false, |policy| policy.policies.is_empty()) { policies.remove(key); }
            }
        }
        if definition.non_coexistable() {
            let effect = register_engine_enforcing_admin(&mut lock_state(self), admin);
            if let Some(effect) = effect { dispatch(effect)?; }
        } else {
            self.finish_registered_policy_remove(admin, dispatch)?;
        }
        self.write_registered_engine()?;
        if !definition.non_coexistable() && definition.inheritable() {
            let _identity = BinderCallingIdentity::clear();
            for child in self.users.inheriting_profiles_of(user)? {
                self.remove_registered_local_policy(key, admin, child, receiver, dispatch)?;
            }
        }
        Ok(())
    }

    fn dispatch_removed_engine_value(&self, identifier: &str, argument: Option<&str>, user: UserId,
        global: bool, dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        let policy = resolved_engine_policy(&lock_state(self), identifier, argument, user, global);
        dispatch(DevicePolicyEffect::EnginePolicy(policy))
    }

    fn finish_registered_policy_remove(&self, admin: &EnforcingAdmin,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        let effect = unregister_engine_enforcing_admin(&mut lock_state(self), admin);
        if let Some(effect) = effect { dispatch(effect)?; }
        Ok(())
    }

    fn write_registered_engine(&self) -> Result<(), DevicePolicyUserStartFailure> {
        let engine = lock_state(self).engine.clone();
        self.store.write_removed_admin_engine(&engine)?;
        Ok(())
    }
}

fn removal_definition(identifier: &str) -> Result<policy::EngineDefinition, DevicePolicyError> {
    policy::engine_definition(identifier).ok_or_else(||
        DevicePolicyError::IllegalState(format!("Unknown persisted policy definition {identifier}")))
}

fn refresh_removed_local_resolution(state: &mut AuthorityState, key: &str, user: UserId,
    definition: policy::EngineDefinition) -> bool {
    let mut entries = state.engine.global.get(key).map(|policy| policy.policies.clone()).unwrap_or_default();
    let Some(policy) = state.engine.local.get_mut(&user).and_then(|policies| policies.get_mut(key)) else { return false; };
    for local in &policy.policies {
        if let Some(index) = entries.iter().position(|entry| entry.admin == local.admin) {
            entries[index] = local.clone();
        } else {
            entries.push(local.clone());
        }
    }
    let old = policy.resolved.clone();
    policy.resolved = resolved_policy_value(definition, entries);
    old != policy.resolved
}

fn cleared_result(admin: &EnforcingAdmin, key: &str, user: UserId, global: bool) -> DevicePolicyEffect {
    DevicePolicyEffect::PolicyUpdate(DevicePolicyUpdate {
        kind: POLICY_UPDATE_SET_RESULT, result: POLICY_UPDATE_RESULT_POLICY_CLEARED,
        user_id: admin.user_id, target_user_id: user, global, policy_key: key.to_owned(),
        admin_package_name: admin.package_name.clone(), admin: admin.component.clone(),
    })
}
