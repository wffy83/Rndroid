// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14's pre-modularization Role migration input.
//!
//! `RoleServicePlatformHelperImpl` used one AtomicFile below the platform user-system directory
//! before the Permission APEX acquired its own per-user `roles.xml`. This module keeps that
//! one-file recovery with Role, while retaining Secure Settings, Package, and resource authority
//! at their original owners through deliberately narrow fact sources.

#[cfg(target_os = "android")]
use native_framework::native_atomic_file;

use super::persistence::{insert_array_set_string, put_array_map_role_record, RoleRecord};
use super::state::{LegacyRoleFileState, RoleLegacyPlatformStateSource};
use native_atomic_file::open_atomic_read;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent as ReaderEvent};

const LEGACY_USER_SYSTEM_DIRECTORY: &str = "/data/system/users";
const LEGACY_ROLES_FILE_NAME: &str = "roles.xml";

const ROLE_ASSISTANT: &str = "android.app.role.ASSISTANT";
const ROLE_BROWSER: &str = "android.app.role.BROWSER";
const ROLE_DIALER: &str = "android.app.role.DIALER";
const ROLE_SMS: &str = "android.app.role.SMS";
const ROLE_HOME: &str = "android.app.role.HOME";
const ROLE_EMERGENCY: &str = "android.app.role.EMERGENCY";

/// The four legacy Secure settings read by Android 14's Role migration.
///
/// Each method performs one real `Settings.Secure.getStringForUser()` read. `None` is a null
/// setting; `Some(String::new())` remains observable and must not be normalized by the source.
pub trait RoleLegacySecureSettingsSource: Send + Sync + 'static {
    fn assistant(&self, user_id: u32) -> Result<Option<String>, String>;

    fn dialer_default_application(&self, user_id: u32) -> Result<Option<String>, String>;

    fn sms_default_application(&self, user_id: u32) -> Result<Option<String>, String>;

    fn emergency_assistance_application(&self, user_id: u32) -> Result<Option<String>, String>;
}

/// Package-owned facts used by Android 14's legacy Role migration.
///
/// `remove_legacy_default_browser_package_name()` is intentionally a one-shot destructive read,
/// matching `PackageManagerInternal.removeLegacyDefaultBrowserPackageName(userId)`. The home and
/// Settings methods are the matching per-user resolver queries with Android's
/// `MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE` flags already
/// applied by the Package owner.
pub trait RoleLegacyPackageSource: Send + Sync + 'static {
    fn is_device_upgrading(&self) -> Result<bool, String>;

    fn remove_legacy_default_browser_package_name(
        &self,
        user_id: u32,
    ) -> Result<Option<String>, String>;

    fn resolve_default_home_package(&self, user_id: u32) -> Result<Option<String>, String>;

    fn resolve_settings_package(&self, user_id: u32) -> Result<Option<String>, String>;
}

/// Resource-owned legacy default-role facts.
///
/// These are read only on the same upgrade branches as AOSP. Empty values are deliberately
/// returned intact: Assistant ignores an empty resource, while Dialer and SMS use the string just
/// as `Context.getString()` does.
pub trait RoleLegacyResourceSource: Send + Sync + 'static {
    fn default_assistant_package(&self) -> Result<String, String>;

    fn default_dialer_package(&self) -> Result<String, String>;

    fn default_sms_package(&self) -> Result<String, String>;
}

/// Production legacy-state adapter used by Role's system-server composition.
///
/// It has no Settings or Package cache and no fallback implementation. A missing, unreadable, or
/// malformed platform `roles.xml` intentionally falls through to the fact sources, as Android
/// 14's `RoleServicePlatformHelperImpl` does. Errors from those authoritative sources propagate
/// to RoleUserState construction instead of creating an empty first-boot state.
pub struct NativeRoleLegacyPlatformStateSource {
    secure_settings: Arc<dyn RoleLegacySecureSettingsSource>,
    packages: Arc<dyn RoleLegacyPackageSource>,
    resources: Arc<dyn RoleLegacyResourceSource>,
    legacy_user_system_directory: PathBuf,
}

impl NativeRoleLegacyPlatformStateSource {
    /// Creates the production adapter for `/data/system/users/<user>/roles.xml`.
    pub fn new(
        secure_settings: Arc<dyn RoleLegacySecureSettingsSource>,
        packages: Arc<dyn RoleLegacyPackageSource>,
        resources: Arc<dyn RoleLegacyResourceSource>,
    ) -> Self {
        Self::with_legacy_user_system_directory(
            secure_settings,
            packages,
            resources,
            PathBuf::from(LEGACY_USER_SYSTEM_DIRECTORY),
        )
    }

    fn with_legacy_user_system_directory(
        secure_settings: Arc<dyn RoleLegacySecureSettingsSource>,
        packages: Arc<dyn RoleLegacyPackageSource>,
        resources: Arc<dyn RoleLegacyResourceSource>,
        legacy_user_system_directory: PathBuf,
    ) -> Self {
        Self {
            secure_settings,
            packages,
            resources,
            legacy_user_system_directory,
        }
    }

    fn legacy_roles_file(&self, user_id: u32) -> PathBuf {
        self.legacy_user_system_directory
            .join(user_id.to_string())
            .join(LEGACY_ROLES_FILE_NAME)
    }

    fn default_role_state(&self, user_id: u32) -> Result<Vec<RoleRecord>, String> {
        let mut roles = Vec::new();

        // Assistant. A non-null but invalid flattened component intentionally does not fall
        // through to the upgrade default, exactly like ComponentName.unflattenFromString().
        let assistant_setting = self.secure_settings.assistant(user_id)?;
        let assistant_package = match assistant_setting {
            Some(setting) if setting.is_empty() => None,
            Some(setting) => package_from_flattened_component(&setting),
            None => {
                if self.packages.is_device_upgrading()? {
                    let package = self.resources.default_assistant_package()?;
                    if package.is_empty() {
                        None
                    } else {
                        Some(package)
                    }
                } else {
                    None
                }
            }
        };
        if let Some(package) = assistant_package {
            replace_legacy_role(&mut roles, ROLE_ASSISTANT, package);
        }

        // Browser. This is deliberately after Assistant and before every later setting: the
        // Package source performs AOSP's one-shot removeLegacyDefaultBrowserPackageName call.
        if let Some(package) = self
            .packages
            .remove_legacy_default_browser_package_name(user_id)?
        {
            replace_legacy_role(&mut roles, ROLE_BROWSER, package);
        }

        // Dialer.
        let dialer_setting = self.secure_settings.dialer_default_application(user_id)?;
        let dialer_package = match dialer_setting {
            Some(setting) if !setting.is_empty() => Some(setting),
            _ => {
                if self.packages.is_device_upgrading()? {
                    Some(self.resources.default_dialer_package()?)
                } else {
                    None
                }
            }
        };
        if let Some(package) = dialer_package {
            replace_legacy_role(&mut roles, ROLE_DIALER, package);
        }

        // SMS.
        let sms_setting = self.secure_settings.sms_default_application(user_id)?;
        let sms_package = match sms_setting {
            Some(setting) if !setting.is_empty() => Some(setting),
            _ => {
                if self.packages.is_device_upgrading()? {
                    Some(self.resources.default_sms_package()?)
                } else {
                    None
                }
            }
        };
        if let Some(package) = sms_package {
            replace_legacy_role(&mut roles, ROLE_SMS, package);
        }

        // Home is upgrade-only. The Settings resolver is called only for a non-null Home result,
        // just as RoleServicePlatformHelperImpl.isSettingsApplication() is.
        let home_package = if self.packages.is_device_upgrading()? {
            match self.packages.resolve_default_home_package(user_id)? {
                Some(package) => {
                    let settings_package = self.packages.resolve_settings_package(user_id)?;
                    if settings_package.as_deref() == Some(package.as_str()) {
                        None
                    } else {
                        Some(package)
                    }
                }
                None => None,
            }
        } else {
            None
        };
        if let Some(package) = home_package {
            replace_legacy_role(&mut roles, ROLE_HOME, package);
        }

        // Emergency intentionally treats an empty non-null setting as a holder, matching AOSP.
        if let Some(package) = self
            .secure_settings
            .emergency_assistance_application(user_id)?
        {
            replace_legacy_role(&mut roles, ROLE_EMERGENCY, package);
        }

        Ok(roles)
    }
}

impl RoleLegacyPlatformStateSource for NativeRoleLegacyPlatformStateSource {
    fn read_legacy_roles_file(&self, user_id: u32) -> Result<LegacyRoleFileState, String> {
        let path = self.legacy_roles_file(user_id);
        let file = match open_atomic_read(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(LegacyRoleFileState::Absent)
            }
            // `AtomicFile.openRead()` errors are caught as IOException by AOSP and therefore
            // have the same legacy Settings fallback as a malformed document.
            Err(_) => return Ok(LegacyRoleFileState::UnreadableOrMalformed),
        };
        match parse_legacy_roles_document(file) {
            Ok(roles) => Ok(LegacyRoleFileState::Present(roles)),
            Err(_) => Ok(LegacyRoleFileState::UnreadableOrMalformed),
        }
    }

    fn legacy_default_role_state(&self, user_id: u32) -> Result<Vec<RoleRecord>, String> {
        self.default_role_state(user_id)
    }
}

fn parse_legacy_roles_document(reader: impl Read) -> Result<Vec<RoleRecord>, String> {
    let parser = EventReader::new(reader);
    let mut stack = Vec::<String>::new();
    let mut roles = Vec::<RoleRecord>::new();
    let mut root_seen = false;
    // `(ArrayMap index, XML depth)`: retaining the depth matters for unknown nested `<role>`
    // elements, which Java's direct-child parser ignores without ending the outer role.
    let mut current_role = None;

    for event in parser {
        match event.map_err(|error| error.to_string())? {
            ReaderEvent::StartElement {
                name, attributes, ..
            } => {
                let local_name = name.local_name;
                let parent = stack.last().map(String::as_str);
                if stack.is_empty() {
                    if root_seen || local_name != "roles" {
                        return Err(format!("unexpected legacy roles root <{local_name}>"));
                    }
                    root_seen = true;
                } else if parent == Some("roles") && local_name == "role" {
                    let name = required_attribute(&attributes, "name", "role")?;
                    current_role = Some((
                        replace_legacy_record(&mut roles, RoleRecord::new(name, [])),
                        stack.len() + 1,
                    ));
                } else if parent == Some("role") && local_name == "holder" {
                    let holder = required_attribute(&attributes, "name", "holder")?;
                    if let Some((index, role_depth)) = current_role {
                        if stack.len() == role_depth {
                            insert_array_set_string(roles[index].holders_mut(), holder);
                        }
                    }
                }
                stack.push(local_name);
            }
            ReaderEvent::EndElement { name } => {
                let expected = stack
                    .pop()
                    .ok_or_else(|| "legacy roles end element without a start element".to_owned())?;
                if expected != name.local_name {
                    return Err(format!(
                        "mismatched legacy roles end element </{}> for <{}>",
                        name.local_name, expected
                    ));
                }
                if expected == "role" {
                    if let Some((_, role_depth)) = current_role {
                        if role_depth == stack.len() + 1 {
                            current_role = None;
                        }
                    }
                }
                // `RoleServicePlatformHelperImpl.parseRoles()` returns immediately after the
                // legacy `<roles>` root closes. Do not turn otherwise-restorable legacy state
                // into a Settings/Package migration merely because bytes after that complete
                // document are malformed.
                if expected == "roles" && stack.is_empty() {
                    return Ok(roles);
                }
            }
            ReaderEvent::Characters(text) | ReaderEvent::Whitespace(text) => {
                if stack.is_empty() && !text.trim().is_empty() {
                    return Err("text outside legacy roles root".to_owned());
                }
            }
            _ => {}
        }
    }

    if !stack.is_empty() {
        return Err("unterminated legacy roles document".to_owned());
    }
    if !root_seen {
        return Err("missing <roles> in legacy roles.xml".to_owned());
    }
    Ok(roles)
}

fn required_attribute(
    attributes: &[OwnedAttribute],
    name: &str,
    element: &str,
) -> Result<String, String> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name && attribute.name.namespace.is_none())
        .map(|attribute| attribute.value.clone())
        .ok_or_else(|| format!("missing {name:?} on legacy <{element}>"))
}

fn package_from_flattened_component(component: &str) -> Option<String> {
    let (package, class) = component.split_once('/')?;
    // ComponentName only rejects an absent separator or an empty class suffix. Its constructor
    // permits an empty (but non-null) package string, so retain that observable legacy value.
    if class.is_empty() {
        None
    } else {
        Some(package.to_owned())
    }
}

/// Replaces a duplicate `ArrayMap` key without moving it; new keys use AOSP hash order.
fn replace_legacy_record(roles: &mut Vec<RoleRecord>, record: RoleRecord) -> usize {
    put_array_map_role_record(roles, record)
}

fn replace_legacy_role(roles: &mut Vec<RoleRecord>, role_name: &str, holder: String) {
    replace_legacy_record(roles, RoleRecord::new(role_name, [holder]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        LegacyRoleFileState, LegacyRoleStateSource, PlatformLegacyRoleStateAdapter,
        RoleLegacyPlatformStateSource, RoleRecord,
    };
    use native_atomic_file::appended_path;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Clone)]
    struct TestSettings {
        calls: Arc<Mutex<Vec<&'static str>>>,
        assistant: Option<String>,
        dialer: Option<String>,
        sms: Option<String>,
        emergency: Option<String>,
    }

    impl TestSettings {
        fn record(&self, name: &'static str) {
            self.calls.lock().unwrap().push(name);
        }
    }

    impl RoleLegacySecureSettingsSource for TestSettings {
        fn assistant(&self, _user_id: u32) -> Result<Option<String>, String> {
            self.record("assistant");
            Ok(self.assistant.clone())
        }

        fn dialer_default_application(&self, _user_id: u32) -> Result<Option<String>, String> {
            self.record("dialer");
            Ok(self.dialer.clone())
        }

        fn sms_default_application(&self, _user_id: u32) -> Result<Option<String>, String> {
            self.record("sms");
            Ok(self.sms.clone())
        }

        fn emergency_assistance_application(
            &self,
            _user_id: u32,
        ) -> Result<Option<String>, String> {
            self.record("emergency");
            Ok(self.emergency.clone())
        }
    }

    #[derive(Clone)]
    struct TestPackages {
        calls: Arc<Mutex<Vec<&'static str>>>,
        upgrading: bool,
        browser: Option<String>,
        home: Option<String>,
        settings: Option<String>,
        browser_error: Option<String>,
    }

    impl TestPackages {
        fn record(&self, name: &'static str) {
            self.calls.lock().unwrap().push(name);
        }
    }

    impl RoleLegacyPackageSource for TestPackages {
        fn is_device_upgrading(&self) -> Result<bool, String> {
            self.record("upgrading");
            Ok(self.upgrading)
        }

        fn remove_legacy_default_browser_package_name(
            &self,
            _user_id: u32,
        ) -> Result<Option<String>, String> {
            self.record("browser");
            match &self.browser_error {
                Some(error) => Err(error.clone()),
                None => Ok(self.browser.clone()),
            }
        }

        fn resolve_default_home_package(&self, _user_id: u32) -> Result<Option<String>, String> {
            self.record("home");
            Ok(self.home.clone())
        }

        fn resolve_settings_package(&self, _user_id: u32) -> Result<Option<String>, String> {
            self.record("settings");
            Ok(self.settings.clone())
        }
    }

    #[derive(Clone)]
    struct TestResources {
        calls: Arc<Mutex<Vec<&'static str>>>,
        assistant: String,
        dialer: String,
        sms: String,
    }

    impl TestResources {
        fn record(&self, name: &'static str) {
            self.calls.lock().unwrap().push(name);
        }
    }

    impl RoleLegacyResourceSource for TestResources {
        fn default_assistant_package(&self) -> Result<String, String> {
            self.record("default_assistant");
            Ok(self.assistant.clone())
        }

        fn default_dialer_package(&self) -> Result<String, String> {
            self.record("default_dialer");
            Ok(self.dialer.clone())
        }

        fn default_sms_package(&self) -> Result<String, String> {
            self.record("default_sms");
            Ok(self.sms.clone())
        }
    }

    fn facts(
        calls: Arc<Mutex<Vec<&'static str>>>,
        upgrading: bool,
    ) -> (TestSettings, TestPackages, TestResources) {
        (
            TestSettings {
                calls: Arc::clone(&calls),
                assistant: None,
                dialer: Some(String::new()),
                sms: Some("sms.setting".to_owned()),
                emergency: Some(String::new()),
            },
            TestPackages {
                calls: Arc::clone(&calls),
                upgrading,
                browser: Some("browser.legacy".to_owned()),
                home: Some("com.android.settings".to_owned()),
                settings: Some("com.android.settings".to_owned()),
                browser_error: None,
            },
            TestResources {
                calls,
                assistant: "assistant.default".to_owned(),
                dialer: "dialer.default".to_owned(),
                sms: "sms.default".to_owned(),
            },
        )
    }

    fn source_at(
        settings: TestSettings,
        packages: TestPackages,
        resources: TestResources,
        root: PathBuf,
    ) -> NativeRoleLegacyPlatformStateSource {
        NativeRoleLegacyPlatformStateSource::with_legacy_user_system_directory(
            Arc::new(settings),
            Arc::new(packages),
            Arc::new(resources),
            root,
        )
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-role-legacy-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn legacy_file_uses_atomic_backup_and_successfully_empty_file_wins() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (settings, packages, resources) = facts(Arc::clone(&calls), true);
        let root = temporary_directory("atomic");
        let source = source_at(settings, packages, resources, root.clone());
        let file = source.legacy_roles_file(12);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "<roles><role name=\"stale\"/></roles>").unwrap();
        let backup = appended_path(&file, ".bak");
        fs::write(&backup, "<roles/>").unwrap();

        let platform: Arc<dyn RoleLegacyPlatformStateSource> = Arc::new(source);
        let legacy = PlatformLegacyRoleStateAdapter::new(platform);
        assert_eq!(legacy.legacy_roles(12).unwrap(), Vec::<RoleRecord>::new());
        assert!(!backup.exists());
        assert_eq!(fs::read_to_string(&file).unwrap(), "<roles/>");
        assert!(calls.lock().unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_legacy_file_falls_through_to_exact_default_fact_order() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (settings, packages, resources) = facts(Arc::clone(&calls), true);
        let root = temporary_directory("malformed");
        let source = source_at(settings, packages, resources, root.clone());
        let file = source.legacy_roles_file(10);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "<roles><role").unwrap();

        let platform: Arc<dyn RoleLegacyPlatformStateSource> = Arc::new(source);
        let legacy = PlatformLegacyRoleStateAdapter::new(platform);
        let roles = legacy.legacy_roles(10).unwrap();
        assert_eq!(
            roles,
            vec![
                RoleRecord::new(ROLE_SMS, ["sms.setting".to_owned()]),
                RoleRecord::new(ROLE_DIALER, ["dialer.default".to_owned()]),
                RoleRecord::new(ROLE_ASSISTANT, ["assistant.default".to_owned()]),
                RoleRecord::new(ROLE_EMERGENCY, [String::new()]),
                RoleRecord::new(ROLE_BROWSER, ["browser.legacy".to_owned()]),
            ]
        );
        let expected_calls: &[&str] = &[
            "assistant",
            "upgrading",
            "default_assistant",
            "browser",
            "dialer",
            "upgrading",
            "default_dialer",
            "sms",
            "upgrading",
            "home",
            "settings",
            "emergency",
        ];
        assert_eq!(calls.lock().unwrap().as_slice(), expected_calls);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_file_without_apex_version_is_adopted_with_array_map_set_hash_order() {
        let parsed = parse_legacy_roles_document(
            b"<roles><role name=\"first\"><holder name=\"a\"/><holder name=\"a\"/></role><role name=\"second\"><holder name=\"b\"/></role><role name=\"first\"><holder name=\"c\"/></role></roles>"
                .as_slice(),
        )
        .unwrap();
        assert_eq!(
            parsed,
            vec![
                RoleRecord::new("second", ["b".to_owned()]),
                RoleRecord::new("first", ["c".to_owned()]),
            ]
        );
    }

    #[test]
    fn source_errors_propagate_instead_of_creating_an_empty_migration() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (settings, mut packages, resources) = facts(Arc::clone(&calls), false);
        packages.browser_error = Some("legacy browser Package source failed".to_owned());
        let root = temporary_directory("error");
        let source = source_at(settings, packages, resources, root.clone());
        assert_eq!(
            source.legacy_default_role_state(0),
            Err("legacy browser Package source failed".to_owned())
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_empty_settings_package_migration_result_is_valid() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let settings = TestSettings {
            calls: Arc::clone(&calls),
            assistant: None,
            dialer: None,
            sms: None,
            emergency: None,
        };
        let packages = TestPackages {
            calls: Arc::clone(&calls),
            upgrading: false,
            browser: None,
            home: None,
            settings: None,
            browser_error: None,
        };
        let resources = TestResources {
            calls,
            assistant: String::new(),
            dialer: String::new(),
            sms: String::new(),
        };
        let root = temporary_directory("empty");
        let source = source_at(settings, packages, resources, root.clone());
        assert_eq!(
            source.read_legacy_roles_file(0).unwrap(),
            LegacyRoleFileState::Absent
        );
        assert_eq!(source.legacy_default_role_state(0).unwrap(), Vec::new());
        fs::remove_dir_all(root).unwrap();
    }
}
