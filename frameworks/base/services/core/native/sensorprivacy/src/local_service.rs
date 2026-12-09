// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SensorPrivacyManagerInternalImpl: its own lock and listener sets, but the same
//! service/state authority and process-shared BackgroundThread. Publication remains onStart's
//! responsibility; this object must not stand in for the unfinished service constructor.
use super::{Result, SensorPrivacyService};
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
use native_framework::native_local_services::{self, DuplicateService};
use native_monitor_client::Monitor;
use crate::native_sensor_privacy_state::Key;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, atomic::Ordering}};

pub type SensorPrivacyListener = Arc<dyn Fn(bool) -> Result<()> + Send + Sync>;
pub type UserSensorPrivacyListener = Arc<dyn Fn(i32, bool) -> Result<()> + Send + Sync>;
const LOCAL_SERVICE: &str = "android.hardware.SensorPrivacyManagerInternal";

/// Preserves the owner failure category at the synchronous LocalServices boundary.
#[derive(Debug)]
pub(crate) enum CallError {
    /// Original owner-produced Android exception.
    Android(binder::Status),
    /// Existing Native owner diagnostic.
    Native(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Android(error) => error.fmt(formatter),
            Self::Native(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for CallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Android(error) => Some(error),
            Self::Native(_) => None,
        }
    }
}

type UserListeners = BTreeMap<i32, BTreeMap<i32, Vec<SensorPrivacyListener>>>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
// ArraySet's identity-equality listener objects, ascending identity hash with collisions
// inserted after existing equal hashes. The hash is stable for the retained allocation.
fn identity_hash<T: ?Sized>(value: &Arc<T>) -> i32 {
    ((Arc::as_ptr(value) as *const () as usize >> 3) & 0x7fff_ffff) as i32
}
fn add<T: ?Sized>(set: &mut Vec<Arc<T>>, value: Arc<T>) {
    if set.iter().any(|old| Arc::ptr_eq(old, &value)) { return; }
    let hash = identity_hash(&value);
    let index = set.iter().position(|old| identity_hash(old) > hash).unwrap_or(set.len());
    set.insert(index, value);
}

pub struct LocalService {
    owner: Arc<SensorPrivacyService>,
    monitor: Monitor,
    users: Mutex<UserListeners>,
    all_users: Mutex<BTreeMap<i32, Vec<UserSensorPrivacyListener>>>,
}
impl LocalService {
    pub(super) fn new(owner: Arc<SensorPrivacyService>) -> Self {
        Self { owner, monitor: Monitor::new(), users: Mutex::new(BTreeMap::new()),
            all_users: Mutex::new(BTreeMap::new()) }
    }
    pub fn is_sensor_privacy_enabled(&self, user: i32, sensor: i32) -> bool {
        self.owner.is_toggle_enabled_internal(user, 1, sensor)
    }
    pub fn add_sensor_privacy_listener(&self, user: i32, sensor: i32,
        listener: SensorPrivacyListener) {
        let _guard = self.monitor.enter();
        add(lock(&self.users).entry(user).or_default().entry(sensor).or_default(), listener);
    }
    pub fn add_sensor_privacy_listener_for_all_users(&self, sensor: i32,
        listener: UserSensorPrivacyListener) {
        let _guard = self.monitor.enter();
        add(lock(&self.all_users).entry(sensor).or_default(), listener);
    }
    /// Called first by SensorPrivacyHandler, before global restriction/current-user filtering.
    /// Keep mLock during all posts, all-user listeners before user-specific listeners. Neither
    /// callbacks nor lookup-only calls create an extra thread/Handler or private executor.
    pub fn dispatch(&self, user: i32, sensor: i32, enabled: bool) -> Result<()> {
        let _guard = self.monitor.enter();
        let all = lock(&self.all_users).get(&sensor).cloned().unwrap_or_default();
        for listener in all {
            post(move || listener(user, enabled))?;
        }
        let specific = lock(&self.users).get(&user).and_then(|sensors| sensors.get(&sensor))
            .cloned().unwrap_or_default();
        for listener in specific {
            post(move || listener(enabled))?;
        }
        Ok(())
    }
    pub(crate) fn get() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("SensorPrivacyManagerInternal provider type"))
    }

    pub(crate) fn set_physical_toggle_for_input(&self, user: i32, sensor: i32,
        enabled: bool) -> std::result::Result<(), CallError> {
        self.set_physical_toggle_sensor_privacy(user, sensor, enabled)
            .map_err(|error| match error.downcast::<binder::Status>() {
                Ok(status) => CallError::Android(*status),
                Err(error) => CallError::Native(error.to_string()),
            })
    }

    fn set_physical_toggle_sensor_privacy(&self, user: i32, sensor: i32,
        enabled: bool) -> Result<()> {
        let user = if user == -2 { self.owner.current_user.load(Ordering::Relaxed) } else { user };
        let user = if user == -10_000 { self.owner.context.user_id() as i32 } else { user };
        self.owner.set_toggle_unchecked(Key { toggle_type: 2, user_id: user, sensor }, 5, enabled)?;
        if !enabled {
            self.owner.set_toggle_unchecked(Key { toggle_type: 1, user_id: user, sensor }, 5, false)?;
        }
        Ok(())
    }
}
fn post(callback: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
    // Lazily fetch the original singleton ONLY when there is a listener to notify.
    match BackgroundThread::process_shared()?.executor()
        .execute_fallible(move || callback().map_err(CallbackFailure::from_boxed)) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Handler.post(false) is ignored.
        Err(error) => Err(error.into()),
    }
}

pub(super) fn publish(local: Arc<LocalService>) -> Result<()> {
    if native_local_services::add_typed_service(LOCAL_SERVICE, local) != 0 {
        return Err(DuplicateService.into());
    }
    Ok(())
}
