// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ManagedServices.readXml; subclass hooks retain their original owners and call positions.
use super::{approvals::ApprovalState, ContextFields};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_xml::{Event, PullReader, TypedElement};

/// Keep XML/I/O recovery separate from uncaught runtime or User Binder failures.
#[derive(Debug)]
pub enum PolicyReadError {
    /// The parser's underlying stream failed. NMS catches this as IOException, separately
    /// from malformed XML, and retains the original file/stream cause.
    Io(std::io::Error),
    /// Original parser/I/O failure, eligible for the enclosing policy-file catch.
    Xml(String),
    /// An attribute getter's owned failure, not evidence of a stream IOException. The source
    /// retains the original Throwable for the consumer's original catch boundary.
    Value(std::io::Error),
    /// Null dereference, Binder permission or remote failure; not a corrupt-file fallback.
    Runtime(CallbackFailure),
}

/// Existing ManagedServices subclass extension points, not replacement owner services.
/// Rebind is required: a caller cannot silently omit the tail or synthesize empty bindings.
pub trait XmlHooks<E: TypedElement> {
    /// Original getRequiredPermission, nullable for ConditionProviders.
    fn required_permission(&self) -> Option<&str>;
    /// Original readExtraAttributes, before the package predicate and User query.
    fn read_extra_attributes(&self, element: &E, user: i32) -> Result<(), PolicyReadError>;
    /// Original readExtraTag for unknown start tags.
    /// Receives the same parser currently positioned at this start tag. Listener's nested
    /// request-listeners section consumes its own subtree; no second parser or replay buffer.
    fn read_extra_tag<R: PullReader<Element = E>>(&self, element: &E,
        reader: &mut R) -> Result<(), PolicyReadError>;
    /// Subclass `addApprovedList`: Assistant truncates multiple approved components to the
    /// first before the inherited approval mutation; Listener/Condition delegate unchanged.
    fn add_approved_list(&self, approvals: &ApprovalState, approved: Option<&[u16]>,
        user: i32, primary: bool, user_set: Option<&[u16]>);
    /// Original subclass loadDefaultsFromConfig, only when base upgrade found no defaults.
    fn load_defaults_from_config(&self) -> Result<(), PolicyReadError>;
    /// Original upgradeUserSet, only when the last parsed old-version rules require it.
    fn upgrade_user_set(&self) -> Result<(), PolicyReadError>;
    /// Original rebindServices(false, USER_ALL), after every successful read and upgrades.
    fn rebind_services(&self, force: bool, user: i32) -> Result<(), PolicyReadError>;
}

fn text(element: &impl TypedElement, name: &str) -> Result<Option<Vec<u16>>, PolicyReadError> {
    element.read_utf16(name).map_err(PolicyReadError::Value)
}
fn equals(value: &[u16], expected: &str) -> bool { value.iter().copied().eq(expected.encode_utf16()) }
fn boolean(value: &[u16]) -> bool {
    value.len() == 4 && value.iter().zip(b"true").all(|(a, b)|
        *a == u16::from(*b) || *a == u16::from(b.to_ascii_uppercase()))
}
fn null(message: &str) -> PolicyReadError {
    PolicyReadError::Runtime(native_framework::native_binder_death::failure::status_to_callback_failure(
        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message))))
}

impl ContextFields {
    /// Reads the current section on the original shared parser. Partial updates remain visible
    /// on failure; no transaction, rollback, identity clearing, or User snapshot is substituted.
    pub fn read_xml<R: PullReader>(&self, root: &R::Element, reader: &mut R,
        approvals: &ApprovalState, restore_user: Option<i32>,
        allowed: Option<&dyn Fn(&[u16], i32, Option<&str>) -> Result<bool, PolicyReadError>>,
        hooks: &impl XmlHooks<R::Element>) -> Result<(), PolicyReadError> {
        let version = text(root, "version")?;
        let mut need_upgrade_user_set = false;
        approvals.read_defaults(root).map_err(PolicyReadError::Value)?;
        loop {
            match reader.next_event().map_err(PolicyReadError::Io)? {
                Event::EndDocument => break,
                Event::End { name, .. } if name == self.config.xml_tag => break,
                Event::Start(element) if element.name() == "service_listing" => {
                    native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, self.config.tag,
                        &format!("Read {} permissions from xml", self.config.caption));
                    let approved = text(&element, "approved")?;
                    let user = match restore_user {
                        Some(user) => user,
                        None => element.integer("user", 0).map_err(PolicyReadError::Value)?,
                    };
                    let primary = element.boolean("primary", true)
                        .map_err(PolicyReadError::Value)?;
                    let changed = text(&element, "user_changed")?;
                    let old_changed = text(&element, "user_set")?;
                    let mut user_set = text(&element, "user_set_services")?;
                    if version.as_deref().map_or(false, |v| equals(v, "4")) {
                        if let Some(changed) = changed.as_deref() {
                            let changed = boolean(changed);
                            approvals.set_user_changed_from_xml(user, changed);
                            user_set = if changed { approved.clone() } else { Some(Vec::new()) };
                        } else { user_set.get_or_insert_with(Vec::new); }
                    } else {
                        need_upgrade_user_set = true;
                        if user_set.is_none() {
                            if old_changed.as_deref().map_or(false, boolean) {
                                user_set = approved.clone();
                                approvals.set_user_changed_from_xml(user, true);
                                need_upgrade_user_set = false;
                            } else { user_set = Some(Vec::new()); }
                        }
                    }
                    hooks.read_extra_attributes(&element, user)?;
                    let accepted = if let Some(allowed) = allowed {
                        let value = approved.as_deref().ok_or_else(|| null("approved is null"))?;
                        let package = native_framework::native_intent::Utf16ComponentName::unflatten_utf16(value)
                            .map_or_else(|| value.to_vec(), |c| c.package_utf16().to_vec());
                        allowed(&package, user, hooks.required_permission())? || value.is_empty()
                    } else { true };
                    if accepted {
                        let manager = self.user_manager.as_ref().ok_or_else(|| null("UserManager is null"))?;
                        if manager.user_info(user).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
                            .map_err(PolicyReadError::Runtime)?.is_some() {
                            hooks.add_approved_list(approvals, approved.as_deref(), user,
                                primary, user_set.as_deref());
                        }
                        self.use_xml.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                Event::Start(element) => hooks.read_extra_tag(&element, reader)?,
                _ => {}
            }
        }
        if version.as_deref().map_or(true, |v| v.is_empty() || ["1", "2", "3"].iter().any(|s| equals(v, s)))
            && approvals.upgrade_defaults_from_approved() {
            hooks.load_defaults_from_config()?;
        }
        if need_upgrade_user_set { hooks.upgrade_user_set()?; }
        hooks.rebind_services(false, -1)
    }
}
