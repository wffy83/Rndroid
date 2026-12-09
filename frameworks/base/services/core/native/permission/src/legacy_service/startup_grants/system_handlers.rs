// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DefaultPermissionGrantPolicy's original system-handler phase and PackageManagerWrapper calls.
//! The providers are references to original owners, not cached answers or substitute services.

use super::{DelayingPackageManagerCache, Error, GrantOptions, NativeDefaultPermissionGrantPolicy};
use super::super::{DefaultPermissionConfiguredPackage, DefaultPermissionPackagesProvider,
    PHONE_PERMISSIONS as PHONE, LOCATION_PERMISSIONS as ALWAYS_LOCATION,
    SMS_PERMISSIONS as SMS, MICROPHONE_PERMISSIONS as MICROPHONE, CAMERA_PERMISSIONS as CAMERA,
    CONTACTS_PERMISSIONS as CONTACTS, NOTIFICATION_PERMISSIONS as NOTIFICATION};
use crate::native_package_service::PackageKnownPackage;
use std::sync::Arc;

const FOREGROUND_LOCATION: &[&str] = &["android.permission.ACCESS_FINE_LOCATION", "android.permission.ACCESS_COARSE_LOCATION"];
const COARSE_BACKGROUND_LOCATION: &[&str] = &["android.permission.ACCESS_COARSE_LOCATION", "android.permission.ACCESS_BACKGROUND_LOCATION"];
const FINE_LOCATION: &[&str] = &["android.permission.ACCESS_FINE_LOCATION"];
const ACTIVITY_RECOGNITION: &[&str] = &["android.permission.ACTIVITY_RECOGNITION"];
const CALENDAR: &[&str] = &["android.permission.READ_CALENDAR", "android.permission.WRITE_CALENDAR"];
const SENSORS: &[&str] = &["android.permission.BODY_SENSORS", "android.permission.BODY_SENSORS_BACKGROUND"];
const STORAGE: &[&str] = &[
    "android.permission.READ_EXTERNAL_STORAGE", "android.permission.WRITE_EXTERNAL_STORAGE",
    "android.permission.ACCESS_MEDIA_LOCATION", "android.permission.READ_MEDIA_AUDIO",
    "android.permission.READ_MEDIA_VIDEO", "android.permission.READ_MEDIA_IMAGES",
    "android.permission.READ_MEDIA_VISUAL_USER_SELECTED",
];
const NEARBY: &[&str] = &[
    "android.permission.BLUETOOTH_ADVERTISE", "android.permission.BLUETOOTH_CONNECT",
    "android.permission.BLUETOOTH_SCAN", "android.permission.UWB_RANGING",
    "android.permission.NEARBY_WIFI_DEVICES",
];
const MAIN: &str = "android.intent.action.MAIN";
const DEFAULT: &str = "android.intent.category.DEFAULT";
const WATCH: &str = "android.hardware.type.watch";
const AUTOMOTIVE: &str = "android.hardware.type.automotive";

fn packages(provider: &Option<Arc<DefaultPermissionPackagesProvider>>, user: u32)
    -> Result<Option<Vec<String>>, Error> {
    match provider { Some(provider) => provider(user).map_err(Error::Binder), None => Ok(None) }
}

impl NativeDefaultPermissionGrantPolicy {
    pub(super) fn grant_default_system_handler_permissions(&self,
        pm: &mut DelayingPackageManagerCache<'_>, user: u32) -> Result<(), Error> {
        log::info!("Granting permissions to default platform handlers for user {user}");
        let providers = self.state.lock().map_err(|_| Error::Authority(
            "Default permission policy lock poisoned".to_owned()))?.providers.clone();
        // One lock acquisition snapshots every reference; callbacks run after releasing it,
        // in AOSP order. A registration during a callback cannot replace this invocation's refs.
        let voice = packages(&providers.voice_interaction, user)?;
        let location = packages(&providers.location, user)?;
        let location_extra = packages(&providers.location_extra, user)?;
        let sms = packages(&providers.sms, user)?;
        let dialer = packages(&providers.dialer, user)?;
        let sim = packages(&providers.sim_call_manager, user)?;
        let wifi = packages(&providers.use_open_wifi, user)?;
        let contacts_sync = match &providers.sync_adapter {
            Some(provider) => provider("com.android.contacts", user).map_err(Error::Binder)?,
            None => None,
        };
        let calendar_sync = match &providers.sync_adapter {
            Some(provider) => provider("com.android.calendar", user).map_err(Error::Binder)?,
            None => None,
        };

        let controller = self.environment.default_permission_controller_package().map_err(Error::Binder)?;
        self.grant_handler_system(pm, Some(&controller), user, true, &[NOTIFICATION])?;
        let installer = self.first_known(PackageKnownPackage::Installer)?;
        self.grant_handler_system(pm, installer.as_deref(), user, true, &[STORAGE, NOTIFICATION])?;
        let verifier = self.first_known(PackageKnownPackage::Verifier)?;
        self.grant_handler_system(pm, verifier.as_deref(), user, true, &[STORAGE])?;
        self.grant_handler_system(pm, verifier.as_deref(), user, false, &[PHONE, SMS, NOTIFICATION])?;
        let setup = self.first_known(PackageKnownPackage::SetupWizard)?;
        self.grant_handler_system(pm, setup.as_deref(), user, false,
            &[PHONE, CONTACTS, ALWAYS_LOCATION, CAMERA, NEARBY])?;
        self.grant_handler_system(pm, setup.as_deref(), user, true, &[NOTIFICATION])?;
        for kind in [DefaultPermissionConfiguredPackage::SearchSelector,
            DefaultPermissionConfiguredPackage::CaptivePortalLogin, DefaultPermissionConfiguredPackage::DockManager] {
            let name = self.environment.default_permission_configured_package(kind).map_err(Error::Authority)?;
            self.grant_handler_system(pm, Some(&name), user, false, &[NOTIFICATION])?;
        }
        self.grant_activity_action(pm, "android.media.action.IMAGE_CAPTURE", user, false,
            &[CAMERA, MICROPHONE, STORAGE])?;
        self.grant_activity_action(pm, "android.provider.MediaStore.RECORD_SOUND", user, false, &[MICROPHONE])?;
        for authority in ["media", "downloads"] {
            let name = self.environment.default_permission_provider_package(authority, user).map_err(Error::Binder)?;
            self.grant_handler_system(pm, name.as_deref(), user, true, &[STORAGE, NOTIFICATION])?;
        }
        self.grant_activity_action(pm, "android.intent.action.VIEW_DOWNLOADS", user, true, &[STORAGE])?;
        let storage = self.environment.default_permission_provider_package("com.android.externalstorage.documents", user)
            .map_err(Error::Binder)?;
        self.grant_handler_system(pm, storage.as_deref(), user, true, &[STORAGE])?;
        self.grant_activity_action(pm, "android.credentials.INSTALL", user, true, &[STORAGE])?;

        match dialer {
            None => {
                let name = self.handler_activity(pm, "android.intent.action.DIAL", &[], None, None, user)?;
                self.grant_system_dialer(pm, name.as_deref(), user)?;
            }
            Some(names) => for name in names { self.grant_system_dialer(pm, Some(&name), user)?; },
        }
        for name in sim.into_iter().flatten() {
            if self.is_handler_system_package(pm, Some(&name))? {
                self.grant_default_sim_call_manager(Some(pm), Some(&name), user)?;
            }
        }
        for name in wifi.into_iter().flatten() {
            self.grant_handler_system(pm, Some(&name), user, false, &[ALWAYS_LOCATION])?;
        }
        match sms {
            None => {
                let name = self.handler_category(pm, "android.intent.category.APP_MESSAGING", user)?;
                self.grant_system_sms(pm, name.as_deref(), user)?;
            }
            Some(names) => for name in names { self.grant_system_sms(pm, Some(&name), user)?; },
        }
        self.grant_activity_action(pm, "android.provider.Telephony.SMS_CB_RECEIVED", user, true,
            &[SMS, NEARBY, NOTIFICATION])?;
        let carrier = self.handler_service(pm, "android.provider.Telephony.SMS_CARRIER_PROVISION", false, user)?;
        self.grant_handler_system(pm, carrier.as_deref(), user, false, &[SMS])?;
        self.grant_activity_category(pm, "android.intent.category.APP_CALENDAR", user, false,
            &[CALENDAR, CONTACTS, NOTIFICATION])?;
        let calendar = self.environment.default_permission_provider_package("com.android.calendar", user).map_err(Error::Binder)?;
        self.grant_handler_system(pm, calendar.as_deref(), user, false, &[CONTACTS, STORAGE])?;
        self.grant_handler_system(pm, calendar.as_deref(), user, true, &[CALENDAR])?;
        if let Some(names) = calendar_sync {
            // The original builds the entire headless list before granting any entry.
            for name in self.headless_sync_packages(pm, &names, user)? {
                self.grant_handler_system(pm, Some(&name), user, false, &[CALENDAR])?;
            }
        }
        self.grant_activity_category(pm, "android.intent.category.APP_CONTACTS", user, false, &[CONTACTS, PHONE])?;
        if let Some(names) = contacts_sync {
            for name in self.headless_sync_packages(pm, &names, user)? {
                self.grant_handler_system(pm, Some(&name), user, false, &[CONTACTS])?;
            }
        }
        let contacts = self.environment.default_permission_provider_package("com.android.contacts", user).map_err(Error::Binder)?;
        self.grant_handler_system(pm, contacts.as_deref(), user, true, &[CONTACTS, PHONE])?;
        self.grant_handler_system(pm, contacts.as_deref(), user, false, &[STORAGE])?;
        self.grant_activity_action(pm, "android.app.action.PROVISION_MANAGED_DEVICE", user, false, &[CONTACTS, NOTIFICATION])?;
        if self.environment.default_permission_has_system_feature(AUTOMOTIVE, 0).map_err(Error::Binder)? {
            self.grant_activity_category(pm, "android.intent.category.APP_MAPS", user, false, &[FOREGROUND_LOCATION])?;
        }
        self.grant_activity_category(pm, "android.intent.category.APP_EMAIL", user, false, &[CONTACTS, CALENDAR])?;
        let mut browser = self.environment.default_permission_browser_package(user).map_err(Error::Binder)?;
        if browser.is_none() {
            browser = self.handler_category(pm, "android.intent.category.APP_BROWSER", user)?;
            if !self.is_handler_system_package(pm, browser.as_deref())? { browser = None; }
        }
        self.grant_handler_package(pm, browser.as_deref(), user, false, &[FOREGROUND_LOCATION])?;
        for name in voice.into_iter().flatten() {
            self.grant_handler_system(pm, Some(&name), user, false,
                &[CONTACTS, CALENDAR, MICROPHONE, PHONE, SMS, COARSE_BACKGROUND_LOCATION, NEARBY, NOTIFICATION])?;
            self.revoke_runtime_permissions(pm, Some(&name), FINE_LOCATION, false, user)?;
        }
        if self.environment.default_permission_is_low_ram_device().map_err(Error::Authority)? {
            self.grant_activity_action(pm, "android.search.action.GLOBAL_SEARCH", user, false,
                &[MICROPHONE, ALWAYS_LOCATION, NOTIFICATION])?;
        }
        let recognition = self.handler_service(pm, "android.speech.RecognitionService", true, user)?;
        self.grant_handler_system(pm, recognition.as_deref(), user, false, &[MICROPHONE])?;
        for name in location.into_iter().flatten() {
            self.grant_handler_system(pm, Some(&name), user, false,
                &[CONTACTS, CALENDAR, MICROPHONE, PHONE, SMS, CAMERA, SENSORS, STORAGE, NEARBY, NOTIFICATION])?;
            self.grant_handler_system(pm, Some(&name), user, true, &[ALWAYS_LOCATION, ACTIVITY_RECOGNITION])?;
        }
        for name in location_extra.into_iter().flatten() {
            self.grant_handler_system(pm, Some(&name), user, false, &[ALWAYS_LOCATION, NEARBY])?;
            self.grant_handler_system(pm, Some(&name), user, true, &[ACTIVITY_RECOGNITION])?;
        }
        let music_uri = native_framework::native_uri::from_file("foo.mp3").map_err(Error::Authority)?;
        let music = self.handler_activity(pm, "android.intent.action.VIEW", &[DEFAULT],
            Some(&music_uri), Some("audio/mpeg"), user)?;
        self.grant_handler_system(pm, music.as_deref(), user, false, &[STORAGE])?;
        let home = self.handler_activity(pm, MAIN,
            &["android.intent.category.HOME", "android.intent.category.LAUNCHER_APP"], None, None, user)?;
        self.grant_handler_system(pm, home.as_deref(), user, false, &[ALWAYS_LOCATION, NOTIFICATION])?;
        if self.environment.default_permission_has_system_feature(WATCH, 0).map_err(Error::Binder)? {
            let wear = self.handler_category(pm, "android.intent.category.HOME_MAIN", user)?;
            self.grant_handler_system(pm, wear.as_deref(), user, false, &[CONTACTS, MICROPHONE, ALWAYS_LOCATION])?;
            self.grant_handler_system(pm, wear.as_deref(), user, true, &[PHONE, ACTIVITY_RECOGNITION])?;
            if self.environment.default_permission_tracker_needs_permissions().map_err(Error::Authority)? {
                log::debug!("Wear: Skipping permission grant for Default fitness tracker app : {}", wear.as_deref().unwrap_or("null"));
            } else {
                self.grant_activity_action(pm, "com.android.fitness.TRACK", user, false, &[SENSORS])?;
            }
        }
        self.grant_handler_system(pm, Some("com.android.printspooler"), user, true, &[ALWAYS_LOCATION, NOTIFICATION])?;
        self.grant_activity_action(pm, "android.telephony.action.EMERGENCY_ASSISTANCE", user, true, &[CONTACTS, PHONE])?;
        let nfc = self.handler_activity(pm, "android.intent.action.VIEW", &[], None,
            Some("vnd.android.cursor.item/ndef_msg"), user)?;
        self.grant_handler_system(pm, nfc.as_deref(), user, false, &[CONTACTS, PHONE])?;
        self.grant_activity_action(pm, "android.os.storage.action.MANAGE_STORAGE", user, true, &[STORAGE])?;
        self.grant_handler_system(pm, Some("com.android.companiondevicemanager"), user, true, &[ALWAYS_LOCATION, NEARBY])?;
        self.grant_activity_action(pm, "android.intent.action.RINGTONE_PICKER", user, true, &[STORAGE])?;
        for name in self.environment.default_permission_known_packages(PackageKnownPackage::SystemTextClassifier).map_err(Error::Authority)? {
            self.grant_handler_system(pm, Some(&name), user, false, &[COARSE_BACKGROUND_LOCATION, CONTACTS])?;
        }
        self.grant_handler_system(pm, Some("com.android.sharedstoragebackup"), user, true, &[STORAGE])?;
        self.grant_handler_system(pm, Some("com.android.bluetoothmidiservice"), user, true, &[NEARBY])?;
        let ads = self.handler_service(pm, "android.adservices.AD_SERVICES_COMMON_SERVICE", false, user)?;
        self.grant_handler_system(pm, ads.as_deref(), user, false, &[NOTIFICATION])
    }

    fn first_known(&self, kind: PackageKnownPackage) -> Result<Option<String>, Error> {
        Ok(self.environment.default_permission_known_packages(kind).map_err(Error::Authority)?.into_iter().next())
    }

    fn is_handler_system_package(&self, pm: &mut DelayingPackageManagerCache<'_>, name: Option<&str>)
        -> Result<bool, Error> {
        let Some(package) = pm.package_info(name)? else { return Ok(false); };
        let package = package.borrow();
        if !package.facts.system { return Ok(false); }
        let name = package.name.clone();
        let facts = package.facts.clone();
        drop(package);
        Ok(!super::super::is_sys_component_or_persistent_platform_priv_app(
            self.environment.as_ref(), &name, &facts, Some(pm))?)
    }

    fn grant_handler_system(&self, pm: &mut DelayingPackageManagerCache<'_>, name: Option<&str>,
        user: u32, fixed: bool, groups: &[&[&str]]) -> Result<(), Error> {
        if !self.is_handler_system_package(pm, name)? { return Ok(()); }
        let package = pm.system_package_info(name)?;
        self.grant_handler_groups(pm, package.as_ref(), user, fixed, groups)
    }

    pub(in crate::native_permission_manager::legacy_service) fn grant_handler_package(&self,
        pm: &mut DelayingPackageManagerCache<'_>, name: Option<&str>,
        user: u32, fixed: bool, groups: &[&[&str]]) -> Result<(), Error> {
        let package = pm.package_info(name)?;
        self.grant_handler_groups(pm, package.as_ref(), user, fixed, groups)
    }

    fn grant_handler_groups(&self, pm: &mut DelayingPackageManagerCache<'_>,
        package: Option<&super::CachedPackage>, user: u32, fixed: bool, groups: &[&[&str]]) -> Result<(), Error> {
        let Some(package) = package else { return Ok(()); };
        if package.borrow().facts.target_sdk_version < 23 { return Ok(()); }
        for group in groups {
            self.grant_runtime_permissions(pm, Some(package), group, GrantOptions {
                system_fixed: fixed, ignore_system_package: false, whitelist_restricted: true }, user)?;
        }
        Ok(())
    }

    fn handler_activity(&self, pm: &mut DelayingPackageManagerCache<'_>, action: &str, categories: &[&str],
        data: Option<&str>, mime: Option<&str>, user: u32) -> Result<Option<String>, Error> {
        let categories = categories.iter().map(|value| (*value).to_owned()).collect::<Vec<_>>();
        let Some(component) = self.environment.default_permission_activity_component(action, &categories,
            data, mime, None, user).map_err(Error::Binder)? else { return Ok(None); };
        let component = native_framework::native_intent::ComponentName::unflatten(&component)
            .ok_or_else(|| Error::Authority("Package returned an invalid resolved component".to_owned()))?;
        if self.environment.default_permission_is_resolve_activity_component(component.package_name(), component.class_name())
            .map_err(Error::Authority)? { return Ok(None); }
        Ok(self.is_handler_system_package(pm, Some(component.package_name()))?
            .then(|| component.package_name().to_owned()))
    }

    fn handler_category(&self, pm: &mut DelayingPackageManagerCache<'_>, category: &str, user: u32)
        -> Result<Option<String>, Error> {
        self.handler_activity(pm, MAIN, &[category], None, None, user)
    }

    fn grant_activity_action(&self, pm: &mut DelayingPackageManagerCache<'_>, action: &str,
        user: u32, fixed: bool, groups: &[&[&str]]) -> Result<(), Error> {
        let name = self.handler_activity(pm, action, &[], None, None, user)?;
        self.grant_handler_system(pm, name.as_deref(), user, fixed, groups)
    }

    fn grant_activity_category(&self, pm: &mut DelayingPackageManagerCache<'_>, category: &str,
        user: u32, fixed: bool, groups: &[&[&str]]) -> Result<(), Error> {
        let name = self.handler_category(pm, category, user)?;
        self.grant_handler_system(pm, name.as_deref(), user, fixed, groups)
    }

    fn handler_service(&self, pm: &mut DelayingPackageManagerCache<'_>, action: &str,
        default_category: bool, user: u32) -> Result<Option<String>, Error> {
        for name in self.environment.default_permission_service_packages(action, default_category, user).map_err(Error::Binder)? {
            if self.is_handler_system_package(pm, Some(&name))? { return Ok(Some(name)); }
        }
        Ok(None)
    }

    fn headless_sync_packages(&self, pm: &mut DelayingPackageManagerCache<'_>, names: &[String], user: u32)
        -> Result<Vec<String>, Error> {
        let mut result = Vec::new();
        let categories = vec!["android.intent.category.LAUNCHER".to_owned()];
        for name in names {
            if self.environment.default_permission_activity_component(MAIN, &categories, None, None,
                Some(name), user).map_err(Error::Binder)?.is_some() { continue; }
            if self.is_handler_system_package(pm, Some(name))? { result.push(name.clone()); }
        }
        Ok(result)
    }

    fn grant_system_dialer(&self, pm: &mut DelayingPackageManagerCache<'_>, name: Option<&str>, user: u32)
        -> Result<(), Error> {
        if name.is_none() { return Ok(()); }
        if self.environment.default_permission_has_system_feature(WATCH, 0).map_err(Error::Binder)? {
            self.grant_handler_system(pm, name, user, true, &[PHONE, NOTIFICATION])?;
        } else { self.grant_handler_system(pm, name, user, false, &[PHONE])?; }
        self.grant_handler_system(pm, name, user, false, &[CONTACTS, SMS, MICROPHONE, CAMERA, NOTIFICATION])?;
        if self.environment.default_permission_has_system_feature(AUTOMOTIVE, 0).map_err(Error::Binder)? {
            self.grant_handler_system(pm, name, user, false, &[NEARBY])?;
        }
        Ok(())
    }

    fn grant_system_sms(&self, pm: &mut DelayingPackageManagerCache<'_>, name: Option<&str>, user: u32)
        -> Result<(), Error> {
        self.grant_handler_system(pm, name, user, false,
            &[PHONE, CONTACTS, SMS, STORAGE, MICROPHONE, CAMERA, NOTIFICATION])
    }
}
