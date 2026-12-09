// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FingerprintUtils singleton/per-user caches. Sensor registry/ID caches
//! remain in their original Provider; this owner only handles persisted templates.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::fingerprint_provider::user_state::{self, FingerprintUserState};
use native_framework::{native_biometric_interfaces::fingerprint::Fingerprint,
    native_context_impl::NativeApplicationContext, native_handler_runtime::CallbackFailure};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

static INSTANCE_LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCES: Lazy<Mutex<BTreeMap<i32, Arc<FingerprintUtils>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

/// Original FingerprintUtils associated with one sensor's selected file name.
pub struct FingerprintUtils {
    monitor: Monitor,
    states: Mutex<BTreeMap<i32, Arc<FingerprintUserState>>>,
    file_name: Vec<u16>,
}
impl FingerprintUtils {
    /// Original getInstance(sensorId); the first per-sensor constructor wins.
    pub fn get_instance(sensor: i32) -> Arc<Self> { Self::instance(sensor, None) }
    /// Original getLegacyInstance, sharing the same original first-wins map.
    pub fn get_legacy_instance(sensor: i32) -> Arc<Self> {
        Self::instance(sensor, Some("settings_fingerprint.xml"))
    }
    fn instance(sensor: i32, file: Option<&str>) -> Arc<Self> {
        let _monitor = INSTANCE_LOCK.enter();
        let mut instances = INSTANCES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(instances.entry(sensor).or_insert_with(|| Arc::new(Self {
            monitor: Monitor::new(), states: Mutex::new(BTreeMap::new()),
            file_name: file.map_or_else(|| format!("settings_fingerprint_{sensor}.xml"), str::to_owned)
                .to_utf16_vec(),
        })))
    }
    fn state(&self, context: &Arc<NativeApplicationContext>, user: i32)
        -> Result<Arc<FingerprintUserState>, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if let Some(state) = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&user).cloned() { return Ok(state); }
        // Constructor/read runs under the original reentrant object monitor, but
        // outside the native map's bookkeeping mutex. Failure does not install a state.
        let state = user_state::new(Arc::clone(context), user, &self.file_name)?;
        self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(user, Arc::clone(&state));
        Ok(state)
    }
    /// Original getBiometricsForUser, returning the subclass's defensive copy.
    pub fn biometrics(&self, context: &Arc<NativeApplicationContext>, user: i32)
        -> Result<Vec<Arc<Fingerprint>>, CallbackFailure> {
        Ok(self.state(context, user)?.biometrics())
    }
    /// Original addBiometricForUser and same user-state async writer.
    pub fn add(&self, context: &Arc<NativeApplicationContext>, user: i32,
        value: Arc<Fingerprint>) -> Result<(), CallbackFailure> {
        self.state(context, user)?.add(value)
    }
    /// Original removeBiometricForUser, not a provider-local erase.
    pub fn remove(&self, context: &Arc<NativeApplicationContext>, user: i32, id: i32)
        -> Result<(), CallbackFailure> {
        self.state(context, user)?.remove(id)
    }
    /// Original TextUtils.isEmpty gate before state construction and rename.
    pub fn rename(&self, context: &Arc<NativeApplicationContext>, user: i32, id: i32,
        name: Option<Arc<[u16]>>) -> Result<(), CallbackFailure> {
        if name.as_ref().map_or(true, |name| name.is_empty()) { return Ok(()); }
        self.state(context, user)?.rename(id, name)
    }
    /// Original per-user invalidation field, read by StartUserClient after session commit.
    pub fn invalidation_in_progress(&self, context: &Arc<NativeApplicationContext>, user: i32)
        -> Result<bool, CallbackFailure> {
        Ok(self.state(context, user)?.invalidation_in_progress())
    }
    /// Original invalidation commit and asynchronous file update.
    pub fn set_invalidation(&self, context: &Arc<NativeApplicationContext>, user: i32, value: bool)
        -> Result<(), CallbackFailure> {
        self.state(context, user)?.set_invalidation(value)
    }
}
