// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS `readPolicyXml` ordinary-file dispatch on one `Xml.resolvePullParser` cursor.
//!
//! Each section method is implemented by NMS with its retained Zen, PreferencesHelper,
//! NotificationListeners, NotificationAssistants, ConditionProviders and SnoozeHelper fields.
//! This dispatcher does not copy sections into a side document, reorder them, or make a
//! parser-only policy authority.  `loadPolicyFile` owns AtomicFile, catch/log and closure.

use native_framework::native_xml::{
    serializer::{self, ResolvedSerializer},
    Element, Event, ResolvedReader,
};
use std::io::{self, Write};

/// Distinguishes the checked policy-file catch from uncaught owner/Context/Binder failures.
/// Section implementations must retain their original producer error until the enclosing NMS
/// load method applies the Java catch set; an unrelated failure cannot be relabeled corrupt XML.
#[derive(Debug)]
pub(in crate::notification_manager_service) enum PolicyReadFailure {
    Io(io::Error),
    Xml(String),
    // Getter failures keep their owned source; using io::Error as a carrier does not put a
    // RuntimeException/Error into the original policy-file IOException catch.
    Value(io::Error),
    // ZenModeConfig.readXml's END_DOCUMENT IllegalStateException is not in NMS's
    // IOException/XmlPullParserException/NumberFormatException catch set.
    ZenConfig(native_framework::native_zen_mode_config::config::ConfigReadError),
    Owner(native_framework::native_handler_runtime::CallbackFailure),
}

impl From<io::Error> for PolicyReadFailure {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<crate::native_managed_services::PolicyReadError> for PolicyReadFailure {
    fn from(error: crate::native_managed_services::PolicyReadError) -> Self {
        match error {
            crate::native_managed_services::PolicyReadError::Io(error) => Self::Io(error),
            crate::native_managed_services::PolicyReadError::Xml(message) => Self::Xml(message),
            crate::native_managed_services::PolicyReadError::Value(error) => Self::Value(error),
            crate::native_managed_services::PolicyReadError::Runtime(error) => Self::Owner(error),
        }
    }
}

impl From<crate::notification_manager_service::preferences_helper::PreferencesReadError> for PolicyReadFailure {
    fn from(error: crate::notification_manager_service::preferences_helper::PreferencesReadError) -> Self {
        match error {
            crate::notification_manager_service::preferences_helper::PreferencesReadError::Io(error) => Self::Io(error),
            crate::notification_manager_service::preferences_helper::PreferencesReadError::Settings(error) => Self::Owner(error),
            crate::notification_manager_service::preferences_helper::PreferencesReadError::MissingProducer(name) => {
                Self::Owner(native_framework::native_handler_runtime::CallbackFailure::new(
                    io::Error::new(io::ErrorKind::Unsupported, name),
                ))
            }
        }
    }
}

impl From<crate::native_zen_mode_helper::ReadPolicyError> for PolicyReadFailure {
    fn from(error: crate::native_zen_mode_helper::ReadPolicyError) -> Self {
        use native_framework::native_zen_mode_config::config::ConfigReadError;
        match error {
            crate::native_zen_mode_helper::ReadPolicyError::Config(ConfigReadError::Input(error)) => {
                Self::Io(error)
            }
            crate::native_zen_mode_helper::ReadPolicyError::Config(error) => Self::ZenConfig(error),
            crate::native_zen_mode_helper::ReadPolicyError::Settings(error)
            | crate::native_zen_mode_helper::ReadPolicyError::Commit(error) => Self::Owner(error),
        }
    }
}

/// The save runnable catches only IOException.  An unchecked section failure must leave the
/// AtomicFile's in-progress `.new` file for the original later recovery path, not be coerced
/// into failWrite/rollback by a generic `io::Error` conversion.
#[derive(Debug)]
pub(in crate::notification_manager_service) enum PolicyWriteFailure {
    Serialize(Box<dyn std::error::Error + Send + Sync>),
    ZenConfig(native_framework::native_zen_mode_config::PolicyWriteError),
    Snooze(crate::notification_manager_service::snooze_helper::SnoozeWriteError),
    Owner(native_framework::native_handler_runtime::CallbackFailure),
}
impl PolicyWriteFailure {
    /// Only this class enters the save runnable's IOException rollback branch.
    pub(in crate::notification_manager_service) fn is_io(&self) -> bool {
        match self {
            Self::Serialize(error) => serializer::is_io_error(error.as_ref()),
            Self::ZenConfig(native_framework::native_zen_mode_config::PolicyWriteError::Io(error)) =>
                serializer::is_io_error(error),
            Self::ZenConfig(native_framework::native_zen_mode_config::PolicyWriteError::Serialize(error)) =>
                serializer::is_io_error(error.as_ref()),
            Self::ZenConfig(native_framework::native_zen_mode_config::PolicyWriteError::NullString(_)) => false,
            Self::Snooze(error) => error.is_io(),
            Self::Owner(_) => false,
        }
    }
}
impl From<Box<dyn std::error::Error + Send + Sync>> for PolicyWriteFailure {
    fn from(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        Self::Serialize(error)
    }
}

/// The six original NMS fields and their effects.  Implementations cannot omit a section:
/// every method is required, and no default no-op substitutes for a missing owner.
pub(in crate::notification_manager_service) trait PolicySections {
    /// FileNotFoundException branch of NMS.loadPolicyFile, in this order, for USER_SYSTEM.
    /// A failure in either method escapes the catch block rather than entering a sibling catch.
    fn load_default_approved_services(&self) -> Result<(), PolicyReadFailure>;
    fn allow_default_approved_services(&self) -> Result<(), PolicyReadFailure>;
    /// NMS reads `mUmInternal.getUserInfo(userId)` after beginDocument even for the ordinary
    /// USER_ALL (-1) load.  Its nullable result is used only by the later restore branch, but
    /// the lookup/error occurs at this original point and cannot be silently omitted.
    fn query_user_info(&self, user_id: i32)
        -> Result<Option<(bool, bool)>, PolicyReadFailure>;
    fn read_zen(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PolicyReadFailure>;
    fn read_ranking(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PolicyReadFailure>;
    fn read_listeners(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PolicyReadFailure>;
    fn read_assistants(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PolicyReadFailure>;
    fn read_condition_providers(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PolicyReadFailure>;
    fn read_snoozed(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PolicyReadFailure>;
    fn set_allow_secure_lockscreen(&self, allow: bool);
    fn migrate_listeners(&self) -> Result<(), PolicyReadFailure>;
    fn migrate_assistants(&self) -> Result<(), PolicyReadFailure>;
    fn migrate_condition_providers(&self) -> Result<(), PolicyReadFailure>;
    fn schedule_save_policy(&self) -> Result<(), PolicyReadFailure>;
    fn reset_default_assistants_if_necessary(&self) -> Result<(), PolicyReadFailure>;

    fn write_zen(&self, out: &mut ResolvedSerializer<'_>) -> Result<(), PolicyWriteFailure>;
    fn write_ranking(&self, out: &mut ResolvedSerializer<'_>) -> Result<(), PolicyWriteFailure>;
    fn write_listeners(&self, out: &mut ResolvedSerializer<'_>) -> Result<(), PolicyWriteFailure>;
    fn write_assistants(&self, out: &mut ResolvedSerializer<'_>) -> Result<(), PolicyWriteFailure>;
    fn write_snoozed(&self, out: &mut ResolvedSerializer<'_>) -> Result<(), PolicyWriteFailure>;
    fn write_condition_providers(
        &self,
        out: &mut ResolvedSerializer<'_>,
    ) -> Result<(), PolicyWriteFailure>;
    fn allow_secure_lockscreen(&self) -> bool;
}

/// NMS.loadPolicyFile under its existing mPolicyFile monitor. The caller owns that monitor and
/// retains this AtomicFile as the service field. A missing file performs the original default
/// approvals; a checked read/parse failure logs and returns with any already-read prefix intact.
/// Owner, Settings and Binder failures escape. The borrowed parser closes before the input's
/// final scope, matching the original finally close without reopening the authority.
pub(in crate::notification_manager_service) fn load_ordinary_policy_file(
    file: &native_framework::native_atomic_file::AtomicFile,
    sections: &dyn PolicySections,
) -> Result<(), PolicyReadFailure> {
    fn handle_failure(
        error: PolicyReadFailure,
        sections: &dyn PolicySections,
    ) -> Result<(), PolicyReadFailure> {
        match error {
            PolicyReadFailure::Io(error) if native_framework::native_atomic_file::is_file_not_found(&error) => {
                sections.load_default_approved_services()?;
                sections.allow_default_approved_services()
            }
            PolicyReadFailure::Io(error)
                if native_framework::native_xml::is_sniff_io_error(&error)
                    .unwrap_or_else(|| native_framework::native_atomic_file::is_io_error(&error)) =>
            {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "NotificationService",
                    &format!("Unable to read notification policy: {error:?}"), None);
                Ok(())
            }
            PolicyReadFailure::Xml(error) => {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "NotificationService",
                    &format!("Unable to parse notification policy: {error}"), None);
                Ok(())
            }
            error => Err(error),
        }
    }

    let input = match file.open_read() {
        Ok(input) => input,
        Err(error) => return handle_failure(PolicyReadFailure::Io(error), sections),
    };
    let result = (|| {
        let mut parser = ResolvedReader::from_borrowed_input_stream(&input.0)?;
        read_ordinary_policy_xml(&mut parser, sections)
    })();
    match result {
        Ok(()) => Ok(()),
        Err(error) => handle_failure(error, sections),
    }
}

/// `XmlUtils.beginDocument` followed by the original `nextElementWithin` loop for the
/// ordinary on-device policy (`forRestore=false`, `USER_ALL`).  Each section consumes its own
/// end tag from this same cursor before the next sibling is examined.
pub(in crate::notification_manager_service) fn read_ordinary_policy_xml(
    parser: &mut ResolvedReader,
    sections: &dyn PolicySections,
) -> Result<(), PolicyReadFailure> {
    let depth = loop {
        match parser.next_event()? {
            Event::Start(root) if root.name == "notification-policy" => break root.depth,
            Event::Start(root) => {
                return Err(PolicyReadFailure::Xml(format!(
                    "Unexpected start tag: found {}, expected notification-policy",
                    root.name
                )))
            }
            Event::EndDocument => {
                return Err(PolicyReadFailure::Xml("No start tag found".to_owned()))
            }
            _ => {}
        }
    };
    // The ordinary file path is not a restore, so it does not dereference the nullable
    // UserInfo. The original lookup still happens here, after beginDocument and before
    // the first child tag; a producer error must not be deferred to the restore path.
    let _user_info = sections.query_user_info(-1)?;
    let mut migrated_managed_services = false;
    loop {
        match parser.next_event()? {
            Event::EndDocument => break,
            Event::End { depth: end, .. } if end <= depth => break,
            Event::Start(element) if element.depth > depth => {
                // These are two separate `if` chains in the Java method.  A ranking/Zen tag
                // falls through the managed-service/lockscreen tests after its owner returns.
                if element.name == "zen" {
                    sections.read_zen(&element, parser)?;
                } else if element.name == "ranking" {
                    sections.read_ranking(&element, parser)?;
                }
                match element.name.as_str() {
                    "enabled_listeners" => {
                        sections.read_listeners(&element, parser)?;
                        migrated_managed_services = true;
                    }
                    "enabled_assistants" => {
                        sections.read_assistants(&element, parser)?;
                        migrated_managed_services = true;
                    }
                    "dnd_apps" => {
                        sections.read_condition_providers(&element, parser)?;
                        migrated_managed_services = true;
                    }
                    "snoozed-notifications" => sections.read_snoozed(&element, parser)?,
                    _ => {}
                }
                if element.name == "allow-secure-notifications-on-lockscreen" {
                    sections.set_allow_secure_lockscreen(element.boolean("value", true));
                }
            }
            _ => {}
        }
    }
    if !migrated_managed_services {
        sections.migrate_listeners()?;
        sections.migrate_assistants()?;
        sections.migrate_condition_providers()?;
        sections.schedule_save_policy()?;
    }
    sections.reset_default_assistants_if_necessary()?;
    Ok(())
}

/// `writePolicyXml(stream,false,USER_ALL)` on NMS's already-selected ABX serializer.  The
/// caller holds the same AtomicFile monitor, owns startWrite/finishWrite/failWrite and Backup
/// notification, and catches only failures whose `is_io()` is true for the rollback branch.
pub(in crate::notification_manager_service) fn write_ordinary_policy_xml(
    stream: &mut dyn Write,
    sections: &dyn PolicySections,
) -> Result<(), PolicyWriteFailure> {
    let mut out = ResolvedSerializer::new(stream)?;
    out.start_document()?;
    out.start_tag("notification-policy")?;
    out.attribute_int("version", 1)?;
    sections.write_zen(&mut out)?;
    sections.write_ranking(&mut out)?;
    sections.write_listeners(&mut out)?;
    sections.write_assistants(&mut out)?;
    sections.write_snoozed(&mut out)?;
    sections.write_condition_providers(&mut out)?;
    out.start_tag("allow-secure-notifications-on-lockscreen")?;
    out.attribute_boolean("value", sections.allow_secure_lockscreen())?;
    out.end_tag("allow-secure-notifications-on-lockscreen")?;
    out.end_tag("notification-policy")?;
    out.end_document()?;
    Ok(())
}
