// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppStandbyController / Injector phase-1000 work on its same scheduling H.
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use super::{lock, Event, NativeAppStandbyNetworkPolicyOwner};
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions};
use std::sync::{Arc, atomic::Ordering};

pub(super) enum Work {
    UpdatePowerWhitelist,
    LoadHeadless,
    Parole,
    OneTime,
    Package { package: String, user: i32, uid: i32 },
    Inform { package: String, user: i32, bucket: i32 },
}

fn status(error: binder::Status) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(error)
}
fn null(message: &str) -> CallbackFailure {
    status(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message)))
}
fn illegal_state(message: &str) -> CallbackFailure {
    status(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message)))
}
fn unfinished(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn send(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

impl NativeAppStandbyNetworkPolicyOwner {
    pub(super) fn phase1000_boot_completed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // Injector.onBootPhase: the original Context getter occurs here, not the PM field
        // retained by the controller constructor. A failure does not advance mBootPhase.
        let context = self.constructor_context().ok_or_else(|| null("Injector.mContext was null"))?;
        let package = context.package_manager().map_err(status)?
            .ok_or_else(|| null("Context PackageManager was null"))?;
        let wellbeing = package.wellbeing_package_name()?;
        let previous = std::mem::replace(&mut lock(&self.phase500).wellbeing_app, wellbeing);
        drop(previous);
        lock(&self.phase500).boot_phase = 1000;

        let battery = lock(&self.phase500).battery_manager.clone()
            .ok_or_else(|| null("Injector.mBatteryManager was null"))?;
        self.boot_set_charging_state(battery.is_charging().map_err(|error| {
            status(if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
        })?)?;
        self.post_boot(Work::UpdatePowerWhitelist, 0)?;
        self.post_boot(Work::LoadHeadless, 0)
    }

    fn post_boot(self: &Arc<Self>, work: Work, what: i32) -> Result<(), CallbackFailure> {
        // Original Runnable/Message -> enclosing controller strong relation. The dispatcher
        // itself remains Weak; dispatch/rejection/removal/quit release this queue source.
        send(self.handler.send(Event::Boot { owner: self.clone(), work },
            MessageOptions { what, ..MessageOptions::default() }))
    }

    pub(super) fn dispatch_boot_work(self: &Arc<Self>, work: Work) -> Result<(), CallbackFailure> {
        match work {
            Work::UpdatePowerWhitelist => self.update_power_whitelist_cache(),
            Work::LoadHeadless => self.boot_load_headless(),
            Work::Parole => self.inform_parole_state_changed(),
            Work::OneTime => self.one_time_idle_check(),
            Work::Package { package, user, uid } => self.boot_check_package(
                Some(&package), user, uid, native_system_clock_client::elapsed_realtime()),
            Work::Inform { package, user, bucket } =>
                self.inform_listeners(&package, user, bucket, 0x0100, false),
        }
    }

    pub(super) fn boot_set_charging_state(self: &Arc<Self>, charging: bool)
        -> Result<(), CallbackFailure> {
        // Original volatile comparison, then assignment: do not strengthen this into CAS.
        if self.is_charging.load(Ordering::SeqCst) != charging {
            self.is_charging.store(charging, Ordering::SeqCst);
            self.handler.handler().remove_messages(9);
            self.post_boot(Work::Parole, 9)?;
        }
        Ok(())
    }

    pub(super) fn update_power_whitelist_cache(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if lock(&self.phase500).boot_phase < 500 { return Ok(()); }
        let idle = lock(&self.phase500).device_idle.clone()
            .ok_or_else(|| null("Injector.mDeviceIdleController was null"))?;
        // No mPowerWhitelistedApps lock across the actual Binder call.
        match idle.get_full_power_whitelist_except_idle() {
            Ok(names) => {
                let _monitor = self.power_whitelist_monitor.enter();
                let mut cache = lock(&self.power_whitelist);
                cache.clear();
                for name in names { cache.insert(name); }
            }
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                // Only the original checked RemoteException is caught; log the actual
                // exception capability and keep it alive through the original WTF call.
                let error = status(error);
                let cause = native_throwable_sdk::retained_cause(&error)
                    .ok_or_else(|| error.clone())?;
                unsafe { native_log_wtf::wtf_exception(native_log_output::SYSTEM,
                    "AppStandbyController", "Failed to get power whitelist", cause) }
                    .map_err(|error| error.into_callback_failure())?;
            }
            Err(error) => return Err(status(error)),
        }
        self.boot_post_one_time()
    }

    fn boot_post_one_time(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if lock(&self.phase500).boot_phase < 500 {
            lock(&self.state).pending_one_time_check_idle_states = true;
            return Ok(());
        }
        let result = self.post_boot(Work::OneTime, 10);
        // Java sendEmptyMessage throws before the following field write on real failure.
        result?;
        lock(&self.state).pending_one_time_check_idle_states = false;
        Ok(())
    }

    fn boot_load_headless(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let start = native_system_clock_client::uptime_millis();
        let package = self.constructor_package_manager()
            .ok_or_else(|| null("mPackageManager was null"))?;
        let packages = package.app_standby_headless_candidates()?;
        let launcher = package.app_standby_system_launcher_packages()?;
        let launcher = launcher.into_iter().collect::<std::collections::BTreeSet<_>>();
        for package in packages {
            let changed = self.update_headless_system_app_cache(&package, !launcher.contains(&package));
            if changed { self.post_boot(Work::Package { package, user: 0, uid: -1 }, 11)?; }
        }
        native_log_output::debug(native_log_output::SYSTEM, "AppStandbyController",
            &format!("Loaded headless system app cache in {} ms: appIdleEnabled={}",
                native_system_clock_client::uptime_millis().wrapping_sub(start),
                self.app_idle_enabled.load(Ordering::SeqCst)));
        Ok(())
    }

    pub(super) fn one_time_idle_check(&self) -> Result<(), CallbackFailure> {
        self.handler.handler().remove_messages(10);
        let package = self.constructor_package_manager()
            .ok_or_else(|| null("mPackageManager was null"))?;
        // waitForAdminData is before the disabled gate, including its real feature query.
        if package.has_system_feature(Some("android.software.device_admin"), 0).map_err(status)? {
            match self.admin_data_latch.await_nanos_interruptibly(10_000_000_000) {
                Ok(true) => {},
                Ok(false) => return Err(illegal_state("Wait for admin data timed out.")),
                Err(interrupted) => {
                    let failure = native_thread_client::Thread::current().interrupt();
                    assert!(failure.payload.is_null(), "self interrupt unexpectedly failed");
                    drop(interrupted);
                    return Err(illegal_state("Wait for admin data interrupted."));
                }
            }
        }
        // Original checkIdleStates false result is ignored by H10.
        if !self.app_idle_enabled.load(Ordering::SeqCst) { return Ok(()); }
        Err(unfinished("AppStandby enabled checkIdleStates running-user/package policy is unfinished"))
    }

    pub(super) fn boot_check_package(self: &Arc<Self>, package: Option<&str>, user: i32,
        mut uid: i32, elapsed: i64) -> Result<(), CallbackFailure> {
        if uid <= 0 {
            let manager = self.constructor_package_manager()
                .ok_or_else(|| null("mPackageManager was null"))?;
            let Some(value) = manager.package_uid_for_user(package, user).map_err(status)?
                else { return Ok(()); }; // Only original NameNotFound.
            uid = value;
        }
        // getAppMinBucket's null branch precedes mAppIdleEnabled.
        let min = match package {
            None => 50,
            Some(package) if !self.app_idle_enabled.load(Ordering::SeqCst)
                || uid.rem_euclid(100_000) < 10_000 || package == "android" => 5,
            Some(package) if lock(&self.state).system_services_ready => {
                let whitelisted = {
                    let _monitor = self.power_whitelist_monitor.enter();
                    lock(&self.power_whitelist).contains(package)
                };
                if whitelisted { 5 } else {
                    let active_admin = lock(&self.active_admin_apps).get(&user)
                        .map_or(false, |packages| packages.contains(package));
                    if active_admin || self.is_admin_protected_package(package, user) { 5 }
                    else { return Err(unfinished(
                        "AppStandby enabled NetworkScore/AppOps/min-bucket policy is unfinished")); }
                }
            }
            Some(_) => return Err(unfinished("AppStandby enabled min-bucket policy is unfinished")),
        };
        if min > 10 {
            return Err(unfinished("AppStandby timeout/prediction bucket update is unfinished"));
        }
        let package = package.expect("null package selected NEVER");
        let previously_idle;
        {
            let _monitor = self.app_idle_monitor.enter();
            let changed;
            {
                let mut state = lock(&self.state);
                if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(user) {
                    let history = entry.insert(super::UserHistory::default());
                    let path = self.data_system_directory.join("users").join(user.to_string())
                        .join("app_idle_stats.xml");
                    history.read(&path, user).map_err(CallbackFailure::from_boxed)?;
                }
                (previously_idle, changed) = state.users.get_mut(&user)
                    .expect("user history inserted").set_min_bucket(package, min);
            }
            if changed { native_framework::native_framework_stats_log_activity::app_standby_bucket_changed(
                package, user, min, 0x0100); }
        }
        {
            let _monitor = self.app_idle_monitor.enter();
            let inform = lock(&self.state).users.get_mut(&user).expect("user history inserted")
                .should_inform(package, min);
            if inform { self.post_boot(Work::Inform { package: package.to_owned(), user, bucket: min }, 3)?; }
        }
        if previously_idle != (min >= 40) {
            self.boot_notify_battery_stats(package, user, min >= 40)?;
        }
        let _ = elapsed; // Original getPackageHistory's elapsed argument is unused.
        Ok(())
    }

    fn boot_notify_battery_stats(&self, package: &str, user: i32, idle: bool)
        -> Result<(), CallbackFailure> {
        let manager = self.constructor_package_manager()
            .ok_or_else(|| null("mPackageManager was null"))?;
        // Original MATCH_UNINSTALLED_PACKAGES query is distinct from the earlier zero-flags UID.
        let Some(uid) = manager.app_standby_battery_stats_uid(Some(package), user)?
            else { return Ok(()); };
        // Injector.noteEvent's nullable field guard follows the original PM UID query.
        let Some(battery) = lock(&self.phase500).battery_stats.clone() else { return Ok(()); };
        match battery.note_event(if idle { 15 } else { 16 }, Some(package), uid) {
            Ok(()) => Ok(()),
            Err(error) => {
                if error.downcast_ref::<binder::Status>()
                    .map_or(false, native_binder_death::is_remote_aidl_exception_status) { return Ok(()); }
                Err(crate::native_battery_stats_device_idle::alarm_failure_into_callback(error))
            }
        }
    }
}

#[cfg(native_services_image)]
use native_framework::{native_binder_death};
