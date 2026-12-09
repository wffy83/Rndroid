// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Private user and quiet-mode state for the original LoaderTask.
use crate::pm::user_cache::UserCache;
use native_context_sdk::UserManager;
use native_handler_runtime::CallbackFailure;
use native_user_handle_sdk::UserHandle;
use std::{collections::HashMap, hash::Hash, sync::{Arc, Mutex, PoisonError}};

pub struct UserManagerState {
    // LoaderCursor retains the map before the original init() populates it.
    pub(super) all_users: Arc<Mutex<HashMap<i64, UserHandle>>>,
    quiet_serials: Mutex<HashMap<i64, bool>>,
    quiet_user_hashes: Mutex<HashMap<i32, bool>>,
}

impl UserManagerState {
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self {
            all_users: Arc::new(Mutex::new(profile_map()?)),
            quiet_serials: Mutex::new(profile_map()?),
            quiet_user_hashes: Mutex::new(profile_map()?),
        })
    }

    pub fn init(&self, cache: &UserCache, manager: &UserManager) -> Result<(), CallbackFailure> {
        for user in manager.user_profile_objects()? {
            let serial = cache.serial_number_for_user_object(&user)?;
            let identifier = user.identifier()?;
            let quiet = manager.is_quiet_mode_enabled(Some(identifier))
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            insert(&mut self.all_users.lock().unwrap_or_else(PoisonError::into_inner), serial, user.clone())?;
            let identity_hash = user.hash_code()?;
            insert(&mut self.quiet_user_hashes.lock().unwrap_or_else(PoisonError::into_inner), identity_hash, quiet)?;
            insert(&mut self.quiet_serials.lock().unwrap_or_else(PoisonError::into_inner), serial, quiet)?;
        }
        Ok(())
    }

    pub fn is_user_quiet_serial(&self, serial: i64) -> Result<bool, CallbackFailure> {
        self.quiet_serials.lock().unwrap_or_else(PoisonError::into_inner).get(&serial).copied()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub fn is_user_quiet(&self, user: i32) -> Result<bool, CallbackFailure> {
        // UserHandle.hashCode is the original user's immutable identifier.
        Ok(self.quiet_user_hashes.lock().unwrap_or_else(PoisonError::into_inner).get(&user).copied().unwrap_or(false))
    }

    pub fn is_any_profile_quiet_mode_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.quiet_user_hashes.lock().unwrap_or_else(PoisonError::into_inner).values().any(|quiet| *quiet))
    }
}

fn profile_map<K: Eq + Hash, V>() -> Result<HashMap<K, V>, CallbackFailure> {
    let mut map = HashMap::new();
    map.try_reserve(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    Ok(map)
}

fn insert<K: Eq + Hash, V>(map: &mut HashMap<K, V>, key: K, value: V) -> Result<(), CallbackFailure> {
    if !map.contains_key(&key) {
        map.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    }
    map.insert(key, value);
    Ok(())
}
