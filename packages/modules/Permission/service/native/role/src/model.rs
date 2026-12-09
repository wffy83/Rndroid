// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 PermissionController Role definition model and `roles.xml` parser.
//!
//! Resource values stay as owner-local symbolic references here. The PermissionController host
//! resolves them through the platform resource/package authority when a value is consumed.

#![allow(missing_docs)]

use std::fmt;
use std::io::Read;
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

pub const SDK_BASE: i32 = 1;
pub const SDK_CUR_DEVELOPMENT: i32 = 10_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionDefinition {
    pub name: String,
    pub min_sdk_version: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionSetDefinition {
    pub name: String,
    pub permissions: Vec<PermissionDefinition>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleBehavior {
    Assistant,
    Automotive,
    Browser,
    CompanionDeviceAppStreaming,
    CompanionDeviceComputer,
    CompanionDeviceGlasses,
    CompanionDeviceWatch,
    DevicePolicyManagement,
    Dialer,
    DocumentManager,
    Emergency,
    Home,
    Notes,
    Sms,
    SystemShell,
    SystemUi,
    SystemWearHealthService,
    Television,
}

impl RoleBehavior {
    // These API-34 behaviors override isAvailableAsUser; the others inherit default true.
    fn overrides_availability(self) -> bool {
        matches!(self, Self::Assistant | Self::Automotive | Self::Dialer | Self::Emergency
            | Self::Home | Self::Notes | Self::Sms | Self::SystemWearHealthService | Self::Television)
    }

    fn from_simple_name(name: &str) -> Option<Self> {
        Some(match name {
            "AssistantRoleBehavior" => Self::Assistant,
            "AutomotiveRoleBehavior" => Self::Automotive,
            "BrowserRoleBehavior" => Self::Browser,
            "CompanionDeviceAppStreamingRoleBehavior" => Self::CompanionDeviceAppStreaming,
            "CompanionDeviceComputerRoleBehavior" => Self::CompanionDeviceComputer,
            "CompanionDeviceGlassesRoleBehavior" => Self::CompanionDeviceGlasses,
            "CompanionDeviceWatchRoleBehavior" => Self::CompanionDeviceWatch,
            "DevicePolicyManagementRoleBehavior" => Self::DevicePolicyManagement,
            "DialerRoleBehavior" => Self::Dialer,
            "DocumentManagerRoleBehavior" => Self::DocumentManager,
            "EmergencyRoleBehavior" => Self::Emergency,
            "HomeRoleBehavior" => Self::Home,
            "NotesRoleBehavior" => Self::Notes,
            "SmsRoleBehavior" => Self::Sms,
            "SystemShellRoleBehavior" => Self::SystemShell,
            "SystemUiRoleBehavior" => Self::SystemUi,
            "SystemWearHealthServiceRoleBehavior" => Self::SystemWearHealthService,
            "TelevisionRoleBehavior" => Self::Television,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntentFilterData {
    pub action: String,
    pub categories: Vec<String>,
    pub data_scheme: Option<String>,
    pub data_type: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequiredMetaData {
    pub name: String,
    pub value: bool,
    pub prohibited: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequiredComponentKind {
    Activity,
    ContentProvider,
    BroadcastReceiver,
    Service,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequiredComponent {
    pub kind: RequiredComponentKind,
    pub intent_filter: IntentFilterData,
    pub min_target_sdk_version: i32,
    pub flags: i32,
    pub permission: Option<String>,
    pub query_flags: i32,
    pub meta_data: Vec<RequiredMetaData>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpMode {
    Allowed = 0,
    Ignored = 1,
    Errored = 2,
    Default = 3,
    Foreground = 4,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpDefinition {
    pub name: String,
    pub max_target_sdk_version: Option<i32>,
    pub mode: AppOpMode,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreferredActivity {
    pub activity: RequiredComponent,
    pub intent_filters: Vec<IntentFilterData>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleDefinition {
    pub name: String,
    pub allow_bypassing_qualification: bool,
    pub behavior: Option<RoleBehavior>,
    pub default_holders_resource_name: Option<String>,
    pub description_resource: Option<String>,
    pub exclusive: bool,
    pub fall_back_to_default_holder: bool,
    pub label_resource: Option<String>,
    pub max_sdk_version: i32,
    pub min_sdk_version: i32,
    pub override_user_when_granting: bool,
    pub request_description_resource: Option<String>,
    pub request_title_resource: Option<String>,
    pub requestable: bool,
    pub search_keywords_resource: Option<String>,
    pub short_label_resource: Option<String>,
    pub show_none: bool,
    pub statik: bool,
    pub system_only: bool,
    pub visible: bool,
    pub required_components: Vec<RequiredComponent>,
    pub permissions: Vec<PermissionDefinition>,
    pub app_op_permissions: Vec<PermissionDefinition>,
    pub app_ops: Vec<AppOpDefinition>,
    pub preferred_activities: Vec<PreferredActivity>,
    pub ui_behavior_name: Option<String>,
}

impl RoleDefinition {
    /// Original Role.isAvailableAsUser: SDK first, then the actual behavior override. Reaching
    /// a class name does not admit its unrelated grant/qualification dependencies.
    pub fn is_available<E>(&self, sdk: i32, is_at_least_u: bool,
        behavior: impl FnOnce(RoleBehavior) -> Result<bool, E>) -> Result<bool, E> {
        if !self.is_available_on_sdk(sdk, is_at_least_u) { return Ok(false); }
        match self.behavior {
            Some(kind) if kind.overrides_availability() => behavior(kind),
            _ => Ok(true),
        }
    }

    pub fn is_available_on_sdk(&self, sdk: i32, is_at_least_u: bool) -> bool {
        if self.min_sdk_version >= 34 {
            is_at_least_u
        } else {
            sdk >= self.min_sdk_version && sdk <= self.max_sdk_version
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RoleDefinitions {
    permission_sets: Vec<PermissionSetDefinition>,
    roles: Vec<RoleDefinition>,
    diagnostics: Vec<String>,
}

impl RoleDefinitions {
    /// Parses like production `RoleParser`: schema defects are diagnosed and skipped where AOSP
    /// continues, while a malformed document yields an empty result. `validation_enabled` turns
    /// the same first diagnostic into an error, as the AOSP test-only validation mode does.
    pub fn parse(
        reader: impl Read,
        validation_enabled: bool,
    ) -> Result<Self, RoleDefinitionParseError> {
        Self::from_xml_tree(parse_xml_tree(reader), validation_enabled)
    }

    /// Reads the actual Resources.getXml cursor. Resource acquisition/lifetime failures escape;
    /// only the actual XmlBlock parser failure follows RoleParser's empty-result/logging path.
    #[cfg(target_os = "android")]
    pub fn parse_resource(
        parser: native_system_resources_client::XmlResourceParser,
        validation_enabled: bool,
    ) -> Result<Self, RoleResourceParseError> {
        // RoleParser's try-with-resources closes the shared parser even when another SDK view
        // retains it. close is infallible/idempotent; the original result/cause stays primary.
        struct CloseParser(native_system_resources_client::XmlResourceParser);
        impl Drop for CloseParser {
            fn drop(&mut self) { self.0.close(); }
        }
        let mut parser = CloseParser(parser);
        let tree = match parse_resource_tree(&mut parser.0) {
            Ok(root) => Ok(root),
            Err(ResourceTreeError::Parser(message)) => Err(message),
            Err(ResourceTreeError::Resource(original)) => {
                return Err(RoleResourceParseError::Resource(original));
            }
        };
        Self::from_xml_tree(tree, validation_enabled).map_err(RoleResourceParseError::Definition)
    }

    fn from_xml_tree(tree: Result<XmlNode, String>, validation_enabled: bool)
        -> Result<Self, RoleDefinitionParseError> {
        let root = match tree {
            Ok(root) => root,
            Err(message) if !validation_enabled => {
                return Ok(Self {
                    diagnostics: vec![format!("Unable to parse roles.xml: {message}")],
                    ..Self::default()
                })
            }
            Err(message) => {
                return Err(RoleDefinitionParseError(format!(
                    "Unable to parse roles.xml: {message}"
                )))
            }
        };
        let mut context = ParseContext::new(validation_enabled);
        if root.name != "roles" {
            context.issue(format!("Unknown tag: {}", root.name))?;
            context.issue("Missing <roles>".to_owned())?;
            return Ok(Self {
                diagnostics: context.diagnostics,
                ..Self::default()
            });
        }

        let mut permission_sets: Vec<PermissionSetDefinition> = Vec::new();
        let mut roles: Vec<RoleDefinition> = Vec::new();
        for child in &root.children {
            match child.name.as_str() {
                "permission-set" => {
                    if let Some(permission_set) = parse_permission_set(child, &mut context)? {
                        if permission_sets
                            .iter()
                            .any(|item| item.name == permission_set.name)
                        {
                            context.issue(format!(
                                "Duplicate permission set: {}",
                                permission_set.name
                            ))?;
                        }
                        put_permission_set(&mut permission_sets, permission_set);
                    }
                }
                "role" => {
                    if let Some(role) = parse_role(child, &permission_sets, &mut context)? {
                        if roles.iter().any(|item| item.name == role.name) {
                            context.issue(format!("Duplicate role: {}", role.name))?;
                        }
                        put_role(&mut roles, role);
                    }
                }
                name => context.issue(format!("Unknown tag: {name}"))?,
            }
        }
        Ok(Self {
            permission_sets,
            roles,
            diagnostics: context.diagnostics,
        })
    }

    pub fn permission_sets(&self) -> &[PermissionSetDefinition] {
        &self.permission_sets
    }

    pub fn roles(&self) -> &[RoleDefinition] {
        &self.roles
    }

    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    pub fn role(&self, name: &str) -> Option<&RoleDefinition> {
        self.roles.iter().find(|role| role.name == name)
    }
}

/// Android `String.hashCode()` over UTF-16 code units.
///
/// `RoleParser` returns `ArrayMap`s, whose iteration order feeds the default-role reconciliation
/// loops. This is intentionally local to the PermissionController Role model rather than a
/// cross-owner collection abstraction.
fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// `ArrayMap.put()` for parsed permission-set names.
fn put_permission_set(
    permission_sets: &mut Vec<PermissionSetDefinition>,
    permission_set: PermissionSetDefinition,
) {
    if let Some(index) = permission_sets
        .iter()
        .position(|item| item.name == permission_set.name)
    {
        permission_sets[index] = permission_set;
        return;
    }
    let hash = java_string_hash(&permission_set.name);
    let index = permission_sets
        .iter()
        .rposition(|item| java_string_hash(&item.name) <= hash)
        .map_or(0, |index| index + 1);
    permission_sets.insert(index, permission_set);
}

/// `ArrayMap.put()` for parsed role names.
fn put_role(roles: &mut Vec<RoleDefinition>, role: RoleDefinition) {
    if let Some(index) = roles.iter().position(|item| item.name == role.name) {
        roles[index] = role;
        return;
    }
    let hash = java_string_hash(&role.name);
    let index = roles
        .iter()
        .rposition(|item| java_string_hash(&item.name) <= hash)
        .map_or(0, |index| index + 1);
    roles.insert(index, role);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleDefinitionParseError(String);

impl fmt::Display for RoleDefinitionParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RoleDefinitionParseError {}

/// Resource failures keep the allocating owner's original error, separate from RoleParser's
/// schema/validation diagnostics. The sole APP consumer must not reconstruct a Throwable.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub enum RoleResourceParseError {
    Definition(RoleDefinitionParseError),
    Resource(native_system_resources_client::ResourceReadError),
}

#[cfg(target_os = "android")]
impl fmt::Display for RoleResourceParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Definition(error) => fmt::Display::fmt(error, formatter),
            Self::Resource(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

#[cfg(target_os = "android")]
impl std::error::Error for RoleResourceParseError {}

#[derive(Debug)]
struct XmlNode {
    name: String,
    attributes: Vec<OwnedAttribute>,
    children: Vec<XmlNode>,
}

#[cfg(target_os = "android")]
enum ResourceTreeError {
    Parser(String),
    Resource(native_system_resources_client::ResourceReadError),
}

#[cfg(target_os = "android")]
fn parse_resource_tree(parser: &mut native_system_resources_client::XmlResourceParser)
    -> Result<XmlNode, ResourceTreeError> {
    use native_system_resources_client::{ClassifiedXmlResourceError, ResourceReadError};
    // RoleParser's named getAttributeValue(null, ...) reads. Unrecognized attributes are not
    // part of its validation contract; do not serialize binary XML to a private text document.
    const ATTRIBUTES: &[&str] = &[
        "name", "allowBypassingQualification", "behavior", "defaultHolders", "description",
        "exclusive", "fallBackToDefaultHolder", "label", "maxSdkVersion", "minSdkVersion",
        "overrideUserWhenGranting", "queryFlags", "requestTitle", "requestDescription",
        "requestable", "searchKeywords", "shortLabel", "showNone", "static", "systemOnly",
        "uiBehavior", "visible", "flags", "minTargetSdkVersion", "permission", "prohibited",
        "value", "scheme", "mimeType", "maxTargetSdkVersion", "mode",
    ];
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root = None;
    loop {
        let event = parser.next_event_typed().map_err(|error| match error {
            // This status is exclusively the owner's BAD_DOCUMENT XmlPullParserException.
            // It is caught by RoleParser; resource/runtime failures are not IOException.
            ClassifiedXmlResourceError::Parser(original) => ResourceTreeError::Parser(original.message),
            ClassifiedXmlResourceError::Resource(original) => ResourceTreeError::Resource(original),
        })?;
        match event.event_type {
            1 => break,
            2 => {
                let mut attributes = Vec::new();
                for name in ATTRIBUTES {
                    let metadata = parser.attributes_classified().map_err(ResourceTreeError::Resource)?;
                    let value = metadata.iter().find(|attribute|
                        attribute.name == *name && attribute.namespace.is_none())
                        .map(|attribute| attribute.value_classified()).transpose()
                        .map_err(ResourceTreeError::Resource)?.flatten();
                    if let Some(value) = value {
                        attributes.push(OwnedAttribute {
                            name: xml::name::OwnedName::local(*name), value,
                        });
                    }
                }
                stack.push(XmlNode {
                    name: event.name.ok_or_else(|| ResourceTreeError::Resource(ResourceReadError {
                        not_found: false, message: "Resources XML start tag has no name".to_owned(),
                        original: None,
                    }))?,
                    attributes, children: Vec::new(),
                });
            }
            3 => {
                let node = stack.pop().ok_or_else(|| ResourceTreeError::Parser(
                    "end element without start".to_owned()))?;
                if event.name.as_deref() != Some(node.name.as_str()) {
                    return Err(ResourceTreeError::Parser("mismatched XML end tag".to_owned()));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if root.replace(node).is_some() {
                    return Err(ResourceTreeError::Parser("multiple root elements".to_owned()));
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(ResourceTreeError::Parser("unterminated XML element".to_owned()));
    }
    root.ok_or_else(|| ResourceTreeError::Parser("empty XML document".to_owned()))
}

fn parse_xml_tree(reader: impl Read) -> Result<XmlNode, String> {
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root = None;
    for event in EventReader::new(reader) {
        match event.map_err(|error| error.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => stack.push(XmlNode {
                name: name.local_name,
                attributes,
                children: Vec::new(),
            }),
            XmlEvent::EndElement { name } => {
                let node = stack
                    .pop()
                    .ok_or_else(|| format!("end element </{}> without start", name.local_name))?;
                if node.name != name.local_name {
                    return Err(format!(
                        "mismatched end element </{}> for <{}>",
                        name.local_name, node.name
                    ));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if root.replace(node).is_some() {
                    return Err("multiple root elements".to_owned());
                }
            }
            XmlEvent::Characters(text) | XmlEvent::Whitespace(text)
                if stack.is_empty() && !text.trim().is_empty() =>
            {
                return Err("text outside root element".to_owned())
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("unterminated XML element".to_owned());
    }
    root.ok_or_else(|| "empty XML document".to_owned())
}

struct ParseContext {
    validation_enabled: bool,
    diagnostics: Vec<String>,
}

impl ParseContext {
    fn new(validation_enabled: bool) -> Self {
        Self {
            validation_enabled,
            diagnostics: Vec::new(),
        }
    }

    fn issue(&mut self, message: String) -> Result<(), RoleDefinitionParseError> {
        if self.validation_enabled {
            Err(RoleDefinitionParseError(message))
        } else {
            self.diagnostics.push(message);
            Ok(())
        }
    }
}

fn parse_permission_set(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Option<PermissionSetDefinition>, RoleDefinitionParseError> {
    let Some(name) = required_attribute(node, "name", context)? else {
        return Ok(None);
    };
    let mut permissions = Vec::new();
    for child in &node.children {
        if child.name != "permission" {
            context.issue(format!("Unknown tag: {}", child.name))?;
            continue;
        }
        let Some(permission) = parse_permission(child, context)? else {
            continue;
        };
        if permissions.contains(&permission) {
            context.issue(format!("Duplicate permission: {permission:?}"))?;
        }
        permissions.push(permission);
    }
    Ok(Some(PermissionSetDefinition { name, permissions }))
}

fn parse_permission(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Option<PermissionDefinition>, RoleDefinitionParseError> {
    let Some(name) = required_attribute(node, "name", context)? else {
        return Ok(None);
    };
    Ok(Some(PermissionDefinition {
        name,
        min_sdk_version: int_attribute(node, "minSdkVersion", SDK_BASE),
    }))
}

fn parse_role(
    node: &XmlNode,
    permission_sets: &[PermissionSetDefinition],
    context: &mut ParseContext,
) -> Result<Option<RoleDefinition>, RoleDefinitionParseError> {
    let Some(name) = required_attribute(node, "name", context)? else {
        return Ok(None);
    };
    let behavior = match attribute(node, "behavior") {
        Some(simple_name) => match RoleBehavior::from_simple_name(simple_name) {
            Some(behavior) => Some(behavior),
            None => {
                context.issue(format!(
                    "Unable to instantiate behavior: com.android.role.controller.behavior.{simple_name}"
                ))?;
                return Ok(None);
            }
        },
        None => None,
    };
    let visible = bool_attribute(node, "visible", true);
    let description_resource = attribute(node, "description").map(str::to_owned);
    if visible && description_resource.is_none() {
        context.issue(format!("Missing description resource on role: {name}"))?;
        return Ok(None);
    }
    let label_resource = if visible {
        let Some(value) = required_attribute(node, "label", context)? else {
            return Ok(None);
        };
        Some(value)
    } else {
        None
    };
    let short_label_resource = if visible {
        let Some(value) = required_attribute(node, "shortLabel", context)? else {
            return Ok(None);
        };
        Some(value)
    } else {
        None
    };
    let Some(exclusive) = required_bool_attribute(node, "exclusive", true, context)? else {
        return Ok(None);
    };
    let max_sdk_version = int_attribute(node, "maxSdkVersion", SDK_CUR_DEVELOPMENT);
    let min_sdk_version = int_attribute(node, "minSdkVersion", SDK_BASE);
    if min_sdk_version > max_sdk_version {
        context.issue(format!(
            "minSdkVersion {min_sdk_version} cannot be greater than maxSdkVersion {max_sdk_version} for role: {name}"
        ))?;
        return Ok(None);
    }
    let requestable = bool_attribute(node, "requestable", visible);
    let request_description_resource = if requestable {
        let Some(value) = required_attribute(node, "requestDescription", context)? else {
            return Ok(None);
        };
        Some(value)
    } else {
        None
    };
    let request_title_resource = if requestable {
        let Some(value) = required_attribute(node, "requestTitle", context)? else {
            return Ok(None);
        };
        Some(value)
    } else {
        None
    };
    let show_none = bool_attribute(node, "showNone", false);
    if show_none && !exclusive {
        context.issue(format!(
            "showNone=\"true\" is invalid for a non-exclusive role: {name}"
        ))?;
        return Ok(None);
    }
    let statik = bool_attribute(node, "static", false);
    if statik && (visible || requestable) {
        context.issue(format!(
            "static=\"true\" is invalid for a visible or requestable role: {name}"
        ))?;
        return Ok(None);
    }

    let mut required_components = None;
    let mut permissions = None;
    let mut app_op_permissions = None;
    let mut app_ops = None;
    let mut preferred_activities = None;
    for child in &node.children {
        match child.name.as_str() {
            "required-components" => {
                if required_components.is_some() {
                    context.issue(format!("Duplicate <required-components> in role: {name}"))?;
                } else {
                    required_components = Some(parse_required_components(child, context)?);
                }
            }
            "permissions" => {
                if permissions.is_some() {
                    context.issue(format!("Duplicate <permissions> in role: {name}"))?;
                } else {
                    permissions = Some(parse_permissions(child, permission_sets, context)?);
                }
            }
            "app-op-permissions" => {
                if app_op_permissions.is_some() {
                    context.issue(format!("Duplicate <app-op-permissions> in role: {name}"))?;
                } else {
                    app_op_permissions = Some(parse_app_op_permissions(child, context)?);
                }
            }
            "app-ops" => {
                if app_ops.is_some() {
                    context.issue(format!("Duplicate <app-ops> in role: {name}"))?;
                } else {
                    app_ops = Some(parse_app_ops(child, context)?);
                }
            }
            "preferred-activities" => {
                if preferred_activities.is_some() {
                    context.issue(format!("Duplicate <preferred-activities> in role: {name}"))?;
                } else {
                    preferred_activities = Some(parse_preferred_activities(child, context)?);
                }
            }
            child_name => context.issue(format!("Unknown tag: {child_name}"))?,
        }
    }

    Ok(Some(RoleDefinition {
        name,
        allow_bypassing_qualification: bool_attribute(node, "allowBypassingQualification", false),
        behavior,
        default_holders_resource_name: attribute(node, "defaultHolders").map(str::to_owned),
        description_resource,
        exclusive,
        fall_back_to_default_holder: bool_attribute(node, "fallBackToDefaultHolder", false),
        label_resource,
        max_sdk_version,
        min_sdk_version,
        override_user_when_granting: bool_attribute(node, "overrideUserWhenGranting", false),
        request_description_resource,
        request_title_resource,
        requestable,
        search_keywords_resource: attribute(node, "searchKeywords").map(str::to_owned),
        short_label_resource,
        show_none,
        statik,
        system_only: bool_attribute(node, "systemOnly", false),
        visible,
        required_components: required_components.unwrap_or_default(),
        permissions: permissions.unwrap_or_default(),
        app_op_permissions: app_op_permissions.unwrap_or_default(),
        app_ops: app_ops.unwrap_or_default(),
        preferred_activities: preferred_activities.unwrap_or_default(),
        ui_behavior_name: attribute(node, "uiBehavior").map(str::to_owned),
    }))
}

fn parse_required_components(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Vec<RequiredComponent>, RoleDefinitionParseError> {
    let mut result = Vec::new();
    for child in &node.children {
        let kind = match child.name.as_str() {
            "activity" => RequiredComponentKind::Activity,
            "provider" => RequiredComponentKind::ContentProvider,
            "receiver" => RequiredComponentKind::BroadcastReceiver,
            "service" => RequiredComponentKind::Service,
            name => {
                context.issue(format!("Unknown tag: {name}"))?;
                continue;
            }
        };
        let Some(component) = parse_required_component(child, kind, context)? else {
            continue;
        };
        if result.contains(&component) {
            context.issue(format!("Duplicate require component: {component:?}"))?;
        }
        result.push(component);
    }
    Ok(result)
}

fn parse_required_component(
    node: &XmlNode,
    kind: RequiredComponentKind,
    context: &mut ParseContext,
) -> Result<Option<RequiredComponent>, RoleDefinitionParseError> {
    let mut intent_filter = None;
    let mut meta_data = Vec::new();
    let mut validation_meta_data_names: Vec<String> = Vec::new();
    for child in &node.children {
        match child.name.as_str() {
            "intent-filter" => {
                if intent_filter.is_some() {
                    context.issue(format!("Duplicate <intent-filter> in <{}>", node.name))?;
                } else {
                    intent_filter = parse_intent_filter(child, context)?;
                }
            }
            "meta-data" => {
                let Some(name) = required_attribute(child, "name", context)? else {
                    continue;
                };
                if context.validation_enabled && validation_meta_data_names.contains(&name) {
                    context.issue(format!("Duplicate meta data: {name}"))?;
                }
                let Some(value) = required_bool_attribute(child, "value", false, context)? else {
                    continue;
                };
                meta_data.push(RequiredMetaData {
                    name: name.clone(),
                    value,
                    prohibited: bool_attribute(child, "prohibited", false),
                });
                validation_meta_data_names.push(name);
            }
            name => context.issue(format!("Unknown tag: {name}"))?,
        }
    }
    let Some(intent_filter) = intent_filter else {
        context.issue(format!("Missing <intent-filter> in <{}>", node.name))?;
        return Ok(None);
    };
    Ok(Some(RequiredComponent {
        kind,
        intent_filter,
        min_target_sdk_version: int_attribute(node, "minTargetSdkVersion", SDK_BASE),
        flags: int_attribute(node, "flags", 0),
        permission: attribute(node, "permission").map(str::to_owned),
        query_flags: int_attribute(node, "queryFlags", 0),
        meta_data,
    }))
}

fn parse_intent_filter(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Option<IntentFilterData>, RoleDefinitionParseError> {
    let mut action = None;
    let mut categories = Vec::new();
    let mut data_seen = false;
    let mut data_scheme = None;
    let mut data_type = None;
    for child in &node.children {
        match child.name.as_str() {
            "action" => {
                if action.is_some() {
                    context.issue("Duplicate <action> in <intent-filter>".to_owned())?;
                } else {
                    action = required_attribute(child, "name", context)?;
                }
            }
            "category" => {
                let Some(category) = required_attribute(child, "name", context)? else {
                    continue;
                };
                if category == "android.intent.category.DEFAULT" {
                    context.issue(
                        "<category> should not include android.intent.category.DEFAULT".to_owned(),
                    )?;
                }
                if categories.contains(&category) {
                    context.issue(format!("Duplicate category: {category}"))?;
                }
                categories.push(category);
            }
            "data" => {
                if data_seen {
                    context.issue("Duplicate <data> in <intent-filter>".to_owned())?;
                    continue;
                }
                data_seen = true;
                data_scheme = attribute(child, "scheme").map(str::to_owned);
                data_type = attribute(child, "mimeType").map(str::to_owned);
                if let Some(mime_type) = &data_type {
                    let slash = mime_type.find('/');
                    if slash == Some(0)
                        || slash.is_none()
                        || slash.map_or(false, |index| mime_type.len() < index + 2)
                    {
                        context.issue(format!(
                            "Invalid attribute \"mimeType\" value on <data>: {mime_type}"
                        ))?;
                    }
                }
            }
            name => context.issue(format!("Unknown tag: {name}"))?,
        }
    }
    let Some(action) = action else {
        context.issue("Missing <action> in <intent-filter>".to_owned())?;
        return Ok(None);
    };
    Ok(Some(IntentFilterData {
        action,
        categories,
        data_scheme,
        data_type,
    }))
}

fn parse_permissions(
    node: &XmlNode,
    permission_sets: &[PermissionSetDefinition],
    context: &mut ParseContext,
) -> Result<Vec<PermissionDefinition>, RoleDefinitionParseError> {
    let mut permissions = Vec::new();
    for child in &node.children {
        match child.name.as_str() {
            "permission-set" => {
                let Some(name) = required_attribute(child, "name", context)? else {
                    continue;
                };
                let Some(permission_set) = permission_sets.iter().find(|item| item.name == name)
                else {
                    context.issue(format!("Unknown permission set:{name}"))?;
                    continue;
                };
                permissions.extend(permission_set.permissions.iter().cloned());
            }
            "permission" => {
                let Some(permission) = parse_permission(child, context)? else {
                    continue;
                };
                if permissions.contains(&permission) {
                    context.issue(format!("Duplicate permission: {permission:?}"))?;
                }
                permissions.push(permission);
            }
            name => context.issue(format!("Unknown tag: {name}"))?,
        }
    }
    Ok(permissions)
}

fn parse_app_op_permissions(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Vec<PermissionDefinition>, RoleDefinitionParseError> {
    let mut permissions = Vec::new();
    for child in &node.children {
        if child.name != "app-op-permission" {
            context.issue(format!("Unknown tag: {}", child.name))?;
            continue;
        }
        let Some(permission) = parse_permission(child, context)? else {
            continue;
        };
        if permissions.contains(&permission) {
            context.issue(format!("Duplicate app op permission: {permission:?}"))?;
        }
        permissions.push(permission);
    }
    Ok(permissions)
}

fn parse_app_ops(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Vec<AppOpDefinition>, RoleDefinitionParseError> {
    let mut names = Vec::new();
    let mut app_ops = Vec::new();
    for child in &node.children {
        if child.name != "app-op" {
            context.issue(format!("Unknown tag: {}", child.name))?;
            continue;
        }
        let Some(name) = required_attribute(child, "name", context)? else {
            continue;
        };
        if names.contains(&name) {
            context.issue(format!("Duplicate app op: {name}"))?;
        }
        names.push(name.clone());
        let max_target_sdk_version =
            attribute(child, "maxTargetSdkVersion").and_then(parse_android_int);
        if max_target_sdk_version.map_or(false, |version| version < SDK_BASE) {
            context.issue(format!(
                "Invalid value for \"maxTargetSdkVersion\": {}",
                max_target_sdk_version.unwrap()
            ))?;
        }
        let Some(mode_name) = required_attribute(child, "mode", context)? else {
            continue;
        };
        let mode = match mode_name.as_str() {
            "allowed" => AppOpMode::Allowed,
            "ignored" => AppOpMode::Ignored,
            "errored" => AppOpMode::Errored,
            "default" => AppOpMode::Default,
            "foreground" => AppOpMode::Foreground,
            _ => {
                context.issue(format!(
                    "Unknown value for \"mode\" on <app-op>: {mode_name}"
                ))?;
                continue;
            }
        };
        app_ops.push(AppOpDefinition {
            name,
            max_target_sdk_version,
            mode,
        });
    }
    Ok(app_ops)
}

fn parse_preferred_activities(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Vec<PreferredActivity>, RoleDefinitionParseError> {
    let mut preferred_activities = Vec::new();
    for child in &node.children {
        if child.name != "preferred-activity" {
            context.issue(format!("Unknown tag: {}", child.name))?;
            continue;
        }
        let Some(preferred_activity) = parse_preferred_activity(child, context)? else {
            continue;
        };
        if preferred_activities.contains(&preferred_activity) {
            context.issue(format!(
                "Duplicate preferred activity: {preferred_activity:?}"
            ))?;
        }
        preferred_activities.push(preferred_activity);
    }
    Ok(preferred_activities)
}

fn parse_preferred_activity(
    node: &XmlNode,
    context: &mut ParseContext,
) -> Result<Option<PreferredActivity>, RoleDefinitionParseError> {
    let mut activity = None;
    let mut intent_filters = Vec::new();
    for child in &node.children {
        match child.name.as_str() {
            "activity" => {
                if activity.is_some() {
                    context.issue("Duplicate <activity> in <preferred-activity>".to_owned())?;
                } else {
                    activity =
                        parse_required_component(child, RequiredComponentKind::Activity, context)?;
                }
            }
            "intent-filter" => {
                let Some(intent_filter) = parse_intent_filter(child, context)? else {
                    continue;
                };
                if intent_filters.contains(&intent_filter) {
                    context.issue(format!("Duplicate intent filter: {intent_filter:?}"))?;
                }
                if intent_filter.data_type.is_some() {
                    context.issue(
                        "mimeType in <data> is not supported when setting a preferred activity"
                            .to_owned(),
                    )?;
                }
                intent_filters.push(intent_filter);
            }
            name => context.issue(format!("Unknown tag: {name}"))?,
        }
    }
    let Some(activity) = activity else {
        context.issue("Missing <activity> in <preferred-activity>".to_owned())?;
        return Ok(None);
    };
    if intent_filters.is_empty() {
        context.issue("Missing <intent-filter> in <preferred-activity>".to_owned())?;
        return Ok(None);
    }
    Ok(Some(PreferredActivity {
        activity,
        intent_filters,
    }))
}

fn attribute<'a>(node: &'a XmlNode, name: &str) -> Option<&'a str> {
    node.attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn required_attribute(
    node: &XmlNode,
    name: &str,
    context: &mut ParseContext,
) -> Result<Option<String>, RoleDefinitionParseError> {
    match attribute(node, name) {
        Some(value) => Ok(Some(value.to_owned())),
        None => {
            context.issue(format!("Missing attribute \"{name}\" on <{}>", node.name))?;
            Ok(None)
        }
    }
}

fn bool_attribute(node: &XmlNode, name: &str, default_value: bool) -> bool {
    match attribute(node, name) {
        Some("true") | Some("1") => true,
        Some("false") | Some("0") => false,
        _ => default_value,
    }
}

fn required_bool_attribute(
    node: &XmlNode,
    name: &str,
    default_value: bool,
    context: &mut ParseContext,
) -> Result<Option<bool>, RoleDefinitionParseError> {
    if attribute(node, name).is_none() {
        context.issue(format!("Missing attribute \"{name}\" on <{}>", node.name))?;
        return Ok(None);
    }
    Ok(Some(bool_attribute(node, name, default_value)))
}

fn int_attribute(node: &XmlNode, name: &str, default_value: i32) -> i32 {
    attribute(node, name)
        .and_then(parse_android_int)
        .unwrap_or(default_value)
}

fn parse_android_int(value: &str) -> Option<i32> {
    let (negative, magnitude) = value
        .strip_prefix('-')
        .map_or((false, value), |rest| (true, rest));
    let parsed = if let Some(hex) = magnitude
        .strip_prefix("0x")
        .or_else(|| magnitude.strip_prefix("0X"))
    {
        i64::from_str_radix(hex, 16).ok()?
    } else {
        magnitude.parse::<i64>().ok()?
    };
    let signed = if negative { -parsed } else { parsed };
    i32::try_from(signed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRODUCT_ROLES_XML: &str =
        include_str!("../../../../PermissionController/res/xml/roles.xml");

    #[test]
    fn parses_android_14_product_roles_with_validation() {
        let definitions = RoleDefinitions::parse(PRODUCT_ROLES_XML.as_bytes(), true).unwrap();
        assert_eq!(definitions.permission_sets().len(), 12);
        assert_eq!(definitions.roles().len(), 45);
        assert!(definitions.diagnostics().is_empty());

        let dialer = definitions.role("android.app.role.DIALER").unwrap();
        assert_eq!(dialer.behavior, Some(RoleBehavior::Dialer));
        assert!(dialer.exclusive);
        assert_eq!(dialer.required_components.len(), 3);
        assert_eq!(dialer.app_ops.len(), 2);
        assert_eq!(dialer.preferred_activities.len(), 2);
        assert_eq!(dialer.permissions.len(), 22);
        assert_eq!(dialer.app_ops[0].max_target_sdk_version, Some(25));
        assert_eq!(dialer.app_ops[0].mode, AppOpMode::Allowed);

        let sms = definitions.role("android.app.role.SMS").unwrap();
        assert_eq!(sms.behavior, Some(RoleBehavior::Sms));
        assert_eq!(sms.app_ops.len(), 4);
        assert_eq!(sms.preferred_activities.len(), 1);
    }

    #[test]
    fn production_mode_skips_bad_role_and_retains_diagnostic() {
        let xml = br#"<roles>
            <role name="bad" description="@string/x" exclusive="true"
                label="@string/x" shortLabel="@string/x"
                requestDescription="@string/x" requestTitle="@string/x"
                behavior="MissingRoleBehavior" />
            <role name="good" description="@string/x" exclusive="true"
                label="@string/x" shortLabel="@string/x"
                requestDescription="@string/x" requestTitle="@string/x" />
        </roles>"#;
        let definitions = RoleDefinitions::parse(xml.as_slice(), false).unwrap();
        assert_eq!(definitions.roles().len(), 1);
        assert_eq!(definitions.roles()[0].name, "good");
        assert_eq!(definitions.diagnostics().len(), 1);
    }

    #[test]
    fn malformed_document_matches_empty_production_result() {
        let definitions = RoleDefinitions::parse(b"<roles>".as_slice(), false).unwrap();
        assert!(definitions.roles().is_empty());
        assert_eq!(definitions.diagnostics().len(), 1);
        assert!(RoleDefinitions::parse(b"<roles>".as_slice(), true).is_err());
    }

    #[test]
    fn duplicate_role_replaces_value_without_moving_array_map_slot() {
        let xml = br#"<roles>
            <role name="same" description="@string/a" exclusive="true"
                label="@string/a" shortLabel="@string/a"
                requestDescription="@string/a" requestTitle="@string/a" />
            <role name="other" description="@string/b" exclusive="true"
                label="@string/b" shortLabel="@string/b"
                requestDescription="@string/b" requestTitle="@string/b" />
            <role name="same" visible="false" requestable="false" exclusive="false" />
        </roles>"#;
        let definitions = RoleDefinitions::parse(xml.as_slice(), false).unwrap();
        assert_eq!(definitions.roles()[0].name, "same");
        assert!(!definitions.roles()[0].visible);
        assert_eq!(definitions.roles()[1].name, "other");
        assert_eq!(definitions.diagnostics().len(), 1);
    }

    #[test]
    fn parser_exposes_array_map_hash_and_collision_order() {
        let xml = br#"<roles>
            <permission-set name="z"/><permission-set name="BB"/>
            <permission-set name="Aa"/><permission-set name="a"/>
            <role name="z" visible="false" requestable="false" exclusive="false"/>
            <role name="BB" visible="false" requestable="false" exclusive="false"/>
            <role name="Aa" visible="false" requestable="false" exclusive="false"/>
            <role name="a" visible="false" requestable="false" exclusive="false"/>
        </roles>"#;
        let definitions = RoleDefinitions::parse(xml.as_slice(), false).unwrap();
        assert_eq!(
            definitions
                .permission_sets()
                .iter()
                .map(|permission_set| permission_set.name.as_str())
                .collect::<Vec<_>>(),
            ["a", "z", "BB", "Aa"]
        );
        assert_eq!(
            definitions
                .roles()
                .iter()
                .map(|role| role.name.as_str())
                .collect::<Vec<_>>(),
            ["a", "z", "BB", "Aa"]
        );
    }

    #[test]
    fn parses_android_integer_and_u_sdk_availability() {
        assert_eq!(parse_android_int("0x1800000"), Some(0x1800000));
        assert_eq!(parse_android_int("-1"), Some(-1));
        let mut role = RoleDefinition {
            name: "u".to_owned(),
            allow_bypassing_qualification: false,
            behavior: None,
            default_holders_resource_name: None,
            description_resource: None,
            exclusive: false,
            fall_back_to_default_holder: false,
            label_resource: None,
            max_sdk_version: 34,
            min_sdk_version: 34,
            override_user_when_granting: false,
            request_description_resource: None,
            request_title_resource: None,
            requestable: false,
            search_keywords_resource: None,
            short_label_resource: None,
            show_none: false,
            statik: false,
            system_only: false,
            visible: false,
            required_components: Vec::new(),
            permissions: Vec::new(),
            app_op_permissions: Vec::new(),
            app_ops: Vec::new(),
            preferred_activities: Vec::new(),
            ui_behavior_name: None,
        };
        assert!(role.is_available_on_sdk(33, true));
        assert!(!role.is_available_on_sdk(34, false));
        assert_eq!(role.is_available(34, false, |_| Err("unexpected query")), Ok(false));
        for behavior in [None, Some(RoleBehavior::Browser), Some(RoleBehavior::DevicePolicyManagement)] {
            role.behavior = behavior;
            assert_eq!(role.is_available(34, true, |_| Err("unexpected query")), Ok(true));
        }
        role.behavior = Some(RoleBehavior::Dialer);
        assert_eq!(role.is_available(34, true, |_| Ok::<_, &str>(false)), Ok(false));
        assert_eq!(role.is_available(34, true, |_| Err("owner error")), Err("owner error"));
    }
}
