// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SafetyCenterConfigParser and API-34 SafetySource/SafetySourcesGroup builder validation.

use super::{Config, Group, GroupKind, InitialDisplay, Profile, Source, SourceKind, StatelessIcon};
use native_framework::{native_handler_runtime::CallbackFailure, native_throwable_sdk::{self, CatchMembership}};
use std::{collections::BTreeSet, error::Error, fmt, io::Read};
use xml::{attribute::OwnedAttribute, reader::{EventReader, ParserConfig, XmlEvent}};

const ROOT: &str = "safety-center-config";
const SOURCES: &str = "safety-sources-config";
const GROUP: &str = "safety-sources-group";

/// The same Resources object used to resolve both attribute IDs and string substitutions.
pub trait StringResources {
    /// Resources.getIdentifier(entry, "string", package), with zero for a missing resource.
    fn string_identifier(&self, package: &str, entry: &str) -> Result<u32, CallbackFailure>;

    /// Resources.getString on the original resource ID and configuration.
    fn string(&self, id: u32) -> Result<String, CallbackFailure>;
}

/// Original ParseException message, with its XML/number/builder cause retained separately.
#[derive(Debug)]
pub struct ParseError {
    message: String,
    cause: Option<Box<dyn Error + Send + Sync>>,
}

impl ParseError {
    fn new(message: impl Into<String>) -> Self { Self { message: message.into(), cause: None } }

    fn caused(message: impl Into<String>, cause: impl Error + Send + Sync + 'static) -> Self {
        Self { message: message.into(), cause: Some(Box::new(cause)) }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { output.write_str(&self.message) }
}

impl Error for ParseError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_ref().map(|cause| cause.as_ref() as &(dyn Error + 'static))
    }
}

/// Distinguishes caught configuration errors from unhandled failures of the real Resources call.
#[derive(Debug)]
pub enum ConfigError {
    /// Original SafetyCenterConfigParser ParseException, consumed by ConfigReader.
    Parse(ParseError),
    /// Original Resources failure, outside ConfigReader's ParseException catch.
    Resource(CallbackFailure),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Parse(error) => error.fmt(output), Self::Resource(error) => error.fmt(output) }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::Parse(error) => error.source(), Self::Resource(error) => Some(error) }
    }
}

impl From<ParseError> for ConfigError {
    fn from(error: ParseError) -> Self { Self::Parse(error) }
}

impl From<CallbackFailure> for ConfigError {
    fn from(error: CallbackFailure) -> Self { Self::Resource(error) }
}

/// Parses and validates API-34's raw configuration without publishing partially parsed groups.
pub fn parse(input: impl Read, resources: &dyn StringResources) -> Result<Config, ConfigError> {
    let mut parser = Parser { events: ParserConfig::new().ignore_comments(true)
        .cdata_to_characters(true).whitespace_to_characters(true).create_reader(input), resources };
    if !matches!(parser.next()?, XmlEvent::StartDocument { .. }) {
        return Err(ParseError::new("Unexpected parser state").into());
    }
    parser.container(ROOT)?;
    parser.container(SOURCES)?;
    let mut groups = Vec::new();
    let mut event = parser.next_tag()?;
    while let XmlEvent::StartElement { name, attributes, .. } = &event {
        if name.local_name != GROUP { break; }
        let (group, next) = parser.group(attributes)?;
        groups.push(group);
        event = next;
    }
    expect_end(&event, SOURCES)?;
    expect_end(&parser.next_tag()?, ROOT)?;
    let mut tail = parser.next()?;
    let config = validate_config(groups).map_err(|error| invalid_element(SOURCES, error))?;
    if matches!(&tail, XmlEvent::Characters(data) if whitespace(data)) {
        tail = parser.next()?;
    }
    if !matches!(tail, XmlEvent::EndDocument) {
        return Err(ParseError::new("Unexpected extra root element").into());
    }
    Ok(config)
}

struct Parser<'a, R: Read> { events: EventReader<R>, resources: &'a dyn StringResources }

impl<R: Read> Parser<'_, R> {
    fn next(&mut self) -> Result<XmlEvent, ParseError> {
        loop {
            match self.events.next() {
                Ok(XmlEvent::ProcessingInstruction { .. }) => continue,
                Ok(event) => return Ok(event),
                Err(error) => return Err(ParseError::caused("Exception while parsing the XML resource", error)),
            }
        }
    }

    fn next_tag(&mut self) -> Result<XmlEvent, ParseError> {
        let mut event = self.next()?;
        if matches!(&event, XmlEvent::Characters(text) if whitespace(text)) { event = self.next()?; }
        match event {
            XmlEvent::StartElement { .. } | XmlEvent::EndElement { .. } => Ok(event),
            _ => Err(ParseError::caused("Exception while parsing the XML resource", ValidationError("Expected start or end tag".into()))),
        }
    }

    fn container(&mut self, tag: &str) -> Result<(), ParseError> {
        match self.next_tag()? {
            XmlEvent::StartElement { name, attributes, .. } if name.local_name == tag => {
                if !attributes.is_empty() { return Err(ParseError::new(format!("Element {tag} invalid"))); }
                Ok(())
            }
            _ => Err(ParseError::new(format!("Element {tag} missing"))),
        }
    }

    fn group(&mut self, attributes: &[OwnedAttribute]) -> Result<(Group, XmlEvent), ConfigError> {
        let mut group = GroupAttributes::default();
        for attribute in attributes {
            let field = Field::new(GROUP, attribute, self.resources);
            match field.name {
                "id" => group.id = Some(field.string_value()?),
                "title" => group.title = field.resource_id()?,
                "summary" => group.summary = field.resource_id()?,
                "statelessIconType" => group.stateless_icon = field.enumeration(&[
                    ("none", StatelessIcon::None), ("privacy", StatelessIcon::Privacy)])?,
                "type" => group.kind = Some(field.enumeration(&[("stateful", GroupKind::Stateful),
                    ("stateless", GroupKind::Stateless), ("hidden", GroupKind::Hidden)])?),
                _ => return Err(field.unexpected().into()),
            }
        }
        let mut sources = Vec::new();
        let mut event = self.next_tag()?;
        while let XmlEvent::StartElement { name, attributes, .. } = &event {
            let kind = match name.local_name.as_str() {
                "static-safety-source" => SourceKind::Static,
                "dynamic-safety-source" => SourceKind::Dynamic,
                "issue-only-safety-source" => SourceKind::IssueOnly,
                _ => break,
            };
            let (source, next) = self.source(kind, &name.local_name, attributes)?;
            sources.push(source);
            event = next;
        }
        expect_end(&event, GROUP)?;
        let next = self.next_tag()?;
        let group = group.build(sources).map_err(|error| invalid_element(GROUP, error))?;
        Ok((group, next))
    }

    fn source(&mut self, kind: SourceKind, tag: &str, attributes: &[OwnedAttribute]) -> Result<(Source, XmlEvent), ConfigError> {
        let mut source = SourceAttributes::default();
        for attribute in attributes {
            let field = Field::new(tag, attribute, self.resources);
            match field.name {
                "id" => source.id = Some(field.string_value()?),
                "packageName" => source.package_name = Some(field.string_value()?),
                "title" => source.title = field.resource_id()?,
                "titleForWork" => source.title_for_work = field.resource_id()?,
                "summary" => source.summary = field.resource_id()?,
                "intentAction" => source.intent_action = Some(field.string_value()?),
                "profile" => source.profile = Some(field.enumeration(&[("primary_profile_only", Profile::Primary), ("all_profiles", Profile::All)])?),
                "initialDisplayState" => source.initial_display = Some(field.enumeration(&[
                    ("enabled", InitialDisplay::Enabled), ("disabled", InitialDisplay::Disabled), ("hidden", InitialDisplay::Hidden)])?),
                "maxSeverityLevel" => source.max_severity = Some(field.integer()?),
                "searchTerms" => source.search_terms = field.resource_id()?,
                "loggingAllowed" => source.logging_allowed = Some(field.boolean()?),
                "refreshOnPageOpenAllowed" => source.refresh_on_page_open = Some(field.boolean()?),
                "notificationsAllowed" => source.notifications_allowed = Some(field.boolean()?),
                "deduplicationGroup" => source.deduplication_group = Some(field.string_value()?),
                "packageCertificateHashes" => {
                    let value = field.string_value()?;
                    if value.is_empty() {
                        source.certificate_hashes.insert(value);
                    } else {
                        // String.split discards every trailing empty field for nonempty input.
                        let entries = value.trim_end_matches(',');
                        if !entries.is_empty() { source.certificate_hashes.extend(entries.split(',').map(str::to_owned)); }
                    }
                }
                _ => return Err(field.unexpected().into()),
            }
        }
        expect_end(&self.next_tag()?, tag)?;
        let next = self.next_tag()?;
        let source = source.build(kind).map_err(|error| invalid_element(tag, error))?;
        Ok((source, next))
    }
}

fn whitespace(value: &str) -> bool {
    value.bytes().all(|byte| matches!(byte, b' ' | b'\r' | b'\n' | b'\t'))
}

fn expect_end(event: &XmlEvent, tag: &str) -> Result<(), ParseError> {
    if matches!(event, XmlEvent::EndElement { name } if name.local_name == tag) { return Ok(()); }
    Err(ParseError::new(format!("Element {tag} not closed")))
}

struct Field<'a> { tag: &'a str, name: &'a str, value: &'a str, resources: &'a dyn StringResources }

impl<'a> Field<'a> {
    fn new(tag: &'a str, attribute: &'a OwnedAttribute, resources: &'a dyn StringResources) -> Self {
        Self { tag, name: &attribute.name.local_name, value: &attribute.value, resources }
    }

    fn unexpected(&self) -> ParseError {
        ParseError::new(format!("Unexpected attribute {}.{}", self.tag, self.name))
    }

    fn invalid_value(&self, value: &str) -> String {
        format!("Attribute value \"{value}\" in {}.{} invalid", self.tag, self.name)
    }

    fn resource_id(&self) -> Result<u32, ConfigError> {
        let invalid = |reason| ParseError::new(format!("Resource name \"{}\" in {}.{} {reason}",
            self.value, self.tag, self.name));
        if self.value.is_empty() {
            return Err(ParseError::new(format!("Resource name in {}.{} cannot be empty", self.tag, self.name)).into());
        }
        let value = self.value.strip_prefix('@').ok_or_else(|| invalid("does not start with @"))?;
        let (package, value) = value.split_once(':').filter(|(package, _)| !package.is_empty())
            .ok_or_else(|| invalid("does not specify a package"))?;
        let (kind, entry) = value.split_once('/').filter(|(kind, _)| !kind.is_empty())
            .ok_or_else(|| invalid("does not specify a type"))?;
        if kind != "string" { return Err(invalid("is not a string").into()); }
        let id = self.resources.string_identifier(package, entry)?;
        if id == 0 { return Err(invalid("missing or invalid").into()); }
        Ok(id)
    }

    fn string_value(&self) -> Result<String, ConfigError> {
        match self.resource_id() {
            Ok(id) => self.resources.string(id).map_err(ConfigError::Resource),
            Err(ConfigError::Parse(_)) => Ok(self.value.to_owned()),
            Err(error) => Err(error),
        }
    }

    fn integer(&self) -> Result<i32, ConfigError> {
        let value = self.string_value()?;
        let units: Vec<_> = value.encode_utf16().collect();
        match native_integer_client::parse_int(Some(&units)) {
            Ok(value) => Ok(value),
            Err(error) if native_throwable_sdk::has_catch_membership(&error, CatchMembership::NumberFormat) =>
                Err(ParseError::caused(self.invalid_value(&value), error).into()),
            Err(error) => Err(error.into()),
        }
    }

    fn boolean(&self) -> Result<bool, ConfigError> {
        let value = self.string_value()?.to_lowercase();
        match value.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(ParseError::new(self.invalid_value(&value)).into()),
        }
    }

    fn enumeration<T: Copy>(&self, values: &[(&str, T)]) -> Result<T, ConfigError> {
        let value = self.string_value()?;
        values.iter().find_map(|(name, result)| (*name == value).then_some(*result))
            .ok_or_else(|| ParseError::new(self.invalid_value(&value)).into())
    }
}

#[derive(Debug)]
struct ValidationError(String);
impl fmt::Display for ValidationError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { output.write_str(&self.0) }
}
impl Error for ValidationError {}

fn invalid_element(tag: &str, error: ValidationError) -> ParseError {
    ParseError::caused(format!("Element {tag} invalid"), error)
}

fn check<T: PartialEq>(value: &Option<T>, name: &str, required: bool, prohibited: bool, default: Option<&T>)
    -> Result<(), ValidationError> {
    if required && value.is_none() { return Err(ValidationError(format!("Required attribute {name} missing"))); }
    if prohibited && value.is_some() && value.as_ref() != default {
        return Err(ValidationError(format!("Prohibited attribute {name} present")));
    }
    Ok(())
}

fn id(value: Option<String>) -> Result<String, ValidationError> {
    let id = value.ok_or_else(|| ValidationError("Required attribute id missing".into()))?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
        return Err(ValidationError("Attribute id invalid".into()));
    }
    Ok(id)
}

fn res_id(value: u32, name: &str, required: bool, prohibited: bool) -> Result<u32, ValidationError> {
    check(&(value != 0).then_some(value), name, required, prohibited, None)?;
    Ok(value)
}

#[derive(Default)]
struct GroupAttributes { id: Option<String>, title: u32, summary: u32, stateless_icon: StatelessIcon, kind: Option<GroupKind> }

impl GroupAttributes {
    fn build(self, sources: Vec<Source>) -> Result<Group, ValidationError> {
        let id = id(self.id)?;
        if sources.is_empty() { return Err(ValidationError("Safety sources group empty".into())); }
        let issue_only = sources.iter().all(|source| source.kind == SourceKind::IssueOnly);
        let inferred = if issue_only { GroupKind::Hidden }
            else if self.summary != 0 || self.stateless_icon != StatelessIcon::None { GroupKind::Stateful }
            else { GroupKind::Stateless };
        let kind = self.kind.unwrap_or(inferred);
        if kind == GroupKind::Hidden && !issue_only {
            return Err(ValidationError("Safety sources groups of type hidden can only contain sources of type issue-only".into()));
        }
        if kind != GroupKind::Hidden && issue_only {
            return Err(ValidationError("Safety sources groups containing only sources of type issue-only must be of type hidden".into()));
        }
        let title = res_id(self.title, "title", kind != GroupKind::Hidden, false)?;
        Ok(Group { id, kind, title, summary: self.summary, stateless_icon: self.stateless_icon, sources })
    }
}

#[derive(Default)]
struct SourceAttributes {
    id: Option<String>, package_name: Option<String>, title: u32, title_for_work: u32, summary: u32,
    intent_action: Option<String>, profile: Option<Profile>, initial_display: Option<InitialDisplay>,
    max_severity: Option<i32>, search_terms: u32, logging_allowed: Option<bool>,
    refresh_on_page_open: Option<bool>, notifications_allowed: Option<bool>,
    deduplication_group: Option<String>, certificate_hashes: BTreeSet<String>,
}

impl SourceAttributes {
    fn build(self, kind: SourceKind) -> Result<Source, ValidationError> {
        let id = id(self.id)?;
        let is_static = kind == SourceKind::Static;
        let dynamic = kind == SourceKind::Dynamic;
        let issue_only = kind == SourceKind::IssueOnly;
        check(&self.package_name, "packageName", !is_static, false, None)?;
        check(&self.initial_display, "initialDisplayState", false, !dynamic, Some(&InitialDisplay::Enabled))?;
        let initial_display = self.initial_display.unwrap_or_default();
        let profile = self.profile.ok_or_else(|| ValidationError("Required attribute profile missing".into()))?;
        let work = profile == Profile::All;
        let search_terms = res_id(self.search_terms, "searchTerms", false, issue_only)?;
        let dynamic_visible = dynamic && initial_display != InitialDisplay::Hidden;
        let title_required = is_static || dynamic_visible || dynamic && search_terms != 0;
        let title = res_id(self.title, "title", title_required, issue_only)?;
        let title_for_work = res_id(self.title_for_work, "titleForWork", work && title_required, !work || issue_only)?;
        let summary = res_id(self.summary, "summary", dynamic_visible, issue_only)?;
        check(&self.intent_action, "intentAction", is_static || dynamic && initial_display == InitialDisplay::Enabled,
            issue_only, None)?;
        check(&self.max_severity, "maxSeverityLevel", false, is_static, Some(&i32::MAX))?;
        check(&self.logging_allowed, "loggingAllowed", false, is_static, Some(&true))?;
        check(&self.refresh_on_page_open, "refreshOnPageOpenAllowed", false, is_static, Some(&false))?;
        check(&self.notifications_allowed, "notificationsAllowed", false, is_static, Some(&false))?;
        check(&self.deduplication_group, "deduplicationGroup", false, is_static, None)?;
        if is_static && !self.certificate_hashes.is_empty() {
            return Err(ValidationError("Prohibited attribute packageCertificateHashes present".into()));
        }
        Ok(Source { kind, id, package_name: self.package_name, title, title_for_work, summary,
            intent_action: self.intent_action, profile, initial_display, max_severity: self.max_severity.unwrap_or(i32::MAX),
            search_terms, logging_allowed: self.logging_allowed.unwrap_or(true),
            refresh_on_page_open: self.refresh_on_page_open.unwrap_or(false),
            notifications_allowed: self.notifications_allowed.unwrap_or(false),
            deduplication_group: self.deduplication_group, certificate_hashes: self.certificate_hashes })
    }
}

fn validate_config(groups: Vec<Group>) -> Result<Config, ValidationError> {
    if groups.is_empty() { return Err(ValidationError("No safety sources groups present".into())); }
    let mut group_ids = BTreeSet::new();
    let mut source_ids = BTreeSet::new();
    for group in &groups {
        if !group_ids.insert(&group.id) { return Err(ValidationError(format!("Duplicate id {} among safety sources groups", group.id))); }
        for source in &group.sources {
            if !source_ids.insert(&source.id) { return Err(ValidationError(format!("Duplicate id {} among safety sources", source.id))); }
        }
    }
    Ok(Config { groups })
}
