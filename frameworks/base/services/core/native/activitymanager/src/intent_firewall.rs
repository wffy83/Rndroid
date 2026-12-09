// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/firewall/IntentFirewall.java
// Copyright (C) 2013 The Android Open Source Project

//! ActivityManager's Android 14 IntentFirewall owner.
//!
//! Rules remain in `/data/system/ifw`, reload on the process-shared FileObserver thread, and are
//! atomically replaced by an asynchronous event on the AMS owner Looper after the AOSP 250 ms
//! deduplication delay. This owner creates no thread of its own.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use super::association::ActivityManagerIntentFirewallSource;
use super::process::ProcessListAuthority;
use super::services::ServicePermissionSource;
use super::state::SharedActivityManagerState;
use native_framework::native_file_observer_runtime::{
    FileObserver, FileObserverCallback, FileObserverDispatch, CLOSE_WRITE, CREATE, DELETE, MOVED_FROM, MOVED_TO,
};
use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::{
    simple_glob_matches, ComponentName, DataAuthority, DataPattern, Intent, IntentFilter,
    PatternKind,
};
use native_framework::native_core_oj::native_regex_sdk_owner::CompiledPattern;
use native_framework::native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const RULE_RELOAD_DELAY_MILLIS: u64 = 250;
const FIREWALL_MESSAGE_WHAT: i32 = 0;
const SYSTEM_UID: i32 = 1_000;
const PER_USER_RANGE: u32 = 100_000;
const LOG_PACKAGES_MAX_LENGTH: usize = 150;
const LOG_PACKAGES_SUFFICIENT_LENGTH: usize = 125;

/// Package-owner facts used by sender filters and matched-event logging.
pub trait IntentFirewallPackageSource: Send + Sync + 'static {
    /// Whether `PackageManagerInternal.isUidPrivileged` accepts the caller.
    fn is_uid_privileged(&self, uid: u32) -> Result<bool, String>;

    /// Global appId of a package, independent of per-user install state.
    fn package_app_id(&self, package_name: &str) -> Result<Option<u32>, String>;

    /// Whether the two UIDs match under `checkUidSignaturesForAllUsers`.
    fn signatures_match(&self, first_uid: u32, second_uid: u32) -> Result<bool, String>;

    /// Installed package names for the full UID, in Package owner order.
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String>;
}

/// Intent family encoded into event-log tag 51400.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntentFirewallType {
    /// Activity launch.
    Activity = 0,
    /// Broadcast delivery.
    Broadcast = 1,
    /// Service lookup.
    Service = 2,
}

impl IntentFirewallType {
    fn index(self) -> usize {
        self as usize
    }
}

/// Construction or initial-load failure for the IntentFirewall owner.
#[derive(Debug)]
pub enum IntentFirewallError {
    /// The process PID cannot be represented by Android's signed PID.
    InvalidProcessId,
    /// The process-shared FileObserver could not be started.
    Observer(io::Error),
    /// The original unchecked constructor failure.
    Original(CallbackFailure),
}

impl fmt::Display for IntentFirewallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProcessId => formatter.write_str("system_server PID exceeds Android int"),
            Self::Observer(error) => write!(formatter, "IntentFirewall observer failed: {error}"),
            Self::Original(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for IntentFirewallError {}
impl IntentFirewallError {
    /// Preserves an original unchecked failure through the SystemServer startup catch.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(e) => e,
            other => CallbackFailure::new(other),
        }
    }
}

/// Original unchecked failures are never interpreted as an ignored XML rule.
#[derive(Debug)]
pub enum FirewallFailure {
    /// Existing XML/configuration or native adapter diagnostic.
    Boundary(String),
    /// Original unchecked Pattern/Matcher failure, never a policy false result.
    Original(CallbackFailure),
}
impl From<String> for FirewallFailure {
    fn from(value: String) -> Self {
        Self::Boundary(value)
    }
}
impl From<CallbackFailure> for FirewallFailure {
    fn from(value: CallbackFailure) -> Self {
        Self::Original(value)
    }
}
impl fmt::Display for FirewallFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Boundary(s) => s.fmt(f),
            Self::Original(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for FirewallFailure {}
impl FirewallFailure {
    /// Transfers the original exception or the existing adapter diagnostic.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(e) => e,
            Self::Boundary(s) => CallbackFailure::new(io::Error::new(io::ErrorKind::Other, s)),
        }
    }
}

/// Live AMS IntentFirewall authority.
pub struct IntentFirewallAuthority {
    inner: Arc<IntentFirewallInner>,
    _observer: FileObserver,
}

struct IntentFirewallInner {
    rules_dir: PathBuf,
    ams: SharedActivityManagerState,
    rules: Mutex<Arc<FirewallRules>>,
    packages: Mutex<Option<Arc<dyn IntentFirewallPackageSource>>>,
    permissions: Arc<dyn ServicePermissionSource>,
    service_pid: i32,
    reload_handler: TypedHandler<FirewallEvent>,
}

struct ReloadDispatcher {
    inner: Weak<IntentFirewallInner>,
}

enum FirewallEvent {
    Reload,
}

impl TypedEventDispatcher<FirewallEvent> for ReloadDispatcher {
    fn dispatch(&self, event: FirewallEvent) {
        if let Err(error) = self.try_dispatch(event) {
            std::panic::panic_any(error);
        }
    }
    fn try_dispatch(&self, event: FirewallEvent) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        match event {
            FirewallEvent::Reload => inner.reload_rules(),
        }
    }
}

struct RuleObserverCallback {
    // Original RuleObserver's inward outer fields, without a Native strong cycle: the Inner
    // does not own the observer. Only the Authority's separate base field registers watches.
    inner: Arc<IntentFirewallInner>,
    issuer: Weak<RuleObserverCallback>,
    identity_hash: std::sync::atomic::AtomicI32,
}

impl FileObserverCallback for RuleObserverCallback {
    fn retain_for_dispatch(&self)->Option<Arc<dyn FileObserverDispatch>> {
        self.issuer.upgrade().map(|observer|observer as Arc<dyn FileObserverDispatch>)
    }
}
impl FileObserverDispatch for RuleObserverCallback {
    fn on_event(&self, _event: u32, path: Option<&[u16]>)->Result<(),CallbackFailure> {
        if !path.map_or(false, |path| path.ends_with(&[46,120,109,108])) {
            return Ok(());
        }
        let inner=&self.inner;
        inner
            .reload_handler
            .handler()
            .remove_messages(FIREWALL_MESSAGE_WHAT);
        match inner.reload_handler.send_delayed(
            FirewallEvent::Reload,
            RULE_RELOAD_DELAY_MILLIS,
            MessageOptions {
                what: FIREWALL_MESSAGE_WHAT,
                ..MessageOptions::default()
            },
        ) {
            Ok(())|Err(native_framework::native_handler_runtime::HandlerError::QueueClosed)=>Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(original))=>Err(original),
            Err(other)=>Err(CallbackFailure::new(other)),
        }
    }
    fn object_to_string_utf16(&self)->Result<Vec<u16>,CallbackFailure> {
        let hash=native_core_oj::native_java_lang_object::identity_hash_code(&self.identity_hash);
        Ok(format!("com.android.server.firewall.IntentFirewall$RuleObserver@{:x}",hash as u32)
            .encode_utf16().collect())
    }
}

impl IntentFirewallAuthority {
    /// Constructs the owner on a distinct asynchronous Handler sharing the AMS owner Looper.
    pub fn new_before_package_source(
        activity_manager_handler: &Handler,
        processes: &ProcessListAuthority,
        rules_dir: impl Into<PathBuf>,
        permissions: Arc<dyn ServicePermissionSource>,
    ) -> Result<Self, IntentFirewallError> {
        let service_pid =
            i32::try_from(process::id()).map_err(|_| IntentFirewallError::InvalidProcessId)?;
        // FirewallHandler is created before mkdirs/readRulesDir in AOSP.
        let firewall_handler = activity_manager_handler.create_handler(true, false);
        let rules_dir = rules_dir.into();
        if let Err(error) = fs::create_dir_all(&rules_dir) {
            // Java ignores mkdirs()'s result and proceeds with an empty/unwatched directory.
            log::warn!(
                "IntentFirewall could not create {}: {error}",
                rules_dir.display()
            );
        }
        let inner = Arc::new_cyclic(|weak| IntentFirewallInner {
            rules_dir: rules_dir.clone(),
            ams: processes.shared_state(),
            rules: Mutex::new(Arc::new(FirewallRules::default())),
            packages: Mutex::new(None),
            permissions,
            service_pid,
            reload_handler: firewall_handler.typed(Arc::new(ReloadDispatcher {
                inner: weak.clone(),
            })),
        });
        inner.reload_rules().map_err(IntentFirewallError::Original)?;
        let callback: Arc<dyn FileObserverCallback> = Arc::new_cyclic(|weak|RuleObserverCallback {
            inner: inner.clone(), issuer:weak.clone(),identity_hash:std::sync::atomic::AtomicI32::new(0),
        });
        // Project the existing Native pathname through the original File owner, without
        // a lossy String conversion. RuleObserver's super argument is getAbsolutePath().
        let path=native_file_path_client::FilePath::from_native_path(&rules_dir)
            .map_err(IntentFirewallError::Observer)?;
        let path=path.absolute_file().map_err(|error|IntentFirewallError::Original(
            match native_file_path_client::OperationError::from(error).into_uncaught() {
                Ok(original)=>unsafe{CallbackFailure::from_uncaught(original)},
                Err(original)=>CallbackFailure::new(original),
            }))?;
        let observer = FileObserver::new_path_with_mask(
            Some(path.as_utf16()),
            CREATE | MOVED_TO | CLOSE_WRITE | DELETE | MOVED_FROM,
            callback,
        )
        .map_err(IntentFirewallError::Original)?;
        observer.start_watching().map_err(IntentFirewallError::Original)?;
        Ok(Self {
            inner,
            _observer: observer,
        })
    }

    /// Uses Android's default `/data/system/ifw` rule directory.
    pub fn android_before_package_source(
        activity_manager_handler: &Handler,
        processes: &ProcessListAuthority,
        permissions: Arc<dyn ServicePermissionSource>,
    ) -> Result<Self, IntentFirewallError> {
        Self::new_before_package_source(
            activity_manager_handler,
            processes,
            "/data/system/ifw",
            permissions,
        )
    }

    /// Attaches the original Package query owner without recreating this Firewall or observer.
    pub fn attach_package_source(&self, source: Arc<dyn IntentFirewallPackageSource>) -> Result<(), String> {
        self.inner.attach_package_source(source)
    }

    /// Checks one resolved Activity intent.
    pub fn check_activity(
        &self,
        resolved_component: &ComponentName,
        intent: &Intent,
        caller_uid: u32,
        caller_pid: i32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure> {
        let caller_uid = i32::try_from(caller_uid)
            .map_err(|_| CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidInput,format!("Android UID {caller_uid} exceeds the signed range"))))?;
        self.inner.check_intent(
            IntentFirewallType::Activity,
            Some(resolved_component),
            intent,
            caller_uid,
            caller_pid,
            receiving_uid,
        ).map_err(FirewallFailure::into_callback_failure)
    }

    /// Checks one broadcast delivery.
    pub fn check_broadcast(
        &self,
        intent: &Intent,
        caller_uid: i32,
        caller_pid: i32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure> {
        self.inner.check_intent(
            IntentFirewallType::Broadcast,
            intent.component.as_ref(),
            intent,
            caller_uid,
            caller_pid,
            receiving_uid,
        ).map_err(FirewallFailure::into_callback_failure)
    }
}

impl ActivityManagerIntentFirewallSource for IntentFirewallAuthority {
    fn check_service(
        &self,
        component: &ComponentName,
        intent: &Intent,
        calling_pid: i32,
        calling_uid: u32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure> {
        let calling_uid = i32::try_from(calling_uid)
            .map_err(|_| CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidInput,format!("Android UID {calling_uid} exceeds the signed range"))))?;
        self.inner.check_intent(
            IntentFirewallType::Service,
            Some(component),
            intent,
            calling_uid,
            calling_pid,
            receiving_uid,
        ).map_err(FirewallFailure::into_callback_failure)
    }
}

impl IntentFirewallInner {
    fn attach_package_source(&self, source: Arc<dyn IntentFirewallPackageSource>) -> Result<(), String> {
        let mut packages = lock_unpoisoned(&self.packages);
        if packages.is_some() { return Err("IntentFirewall Package source already attached".to_owned()); }
        *packages = Some(source);
        Ok(())
    }

    fn package_source(&self) -> Result<Arc<dyn IntentFirewallPackageSource>, String> {
        lock_unpoisoned(&self.packages).clone()
            .ok_or_else(|| "IntentFirewall Package source not attached".to_owned())
    }

    fn publish_rules(&self, rules: FirewallRules) {
        let rules = Arc::new(rules);
        // IntentFirewall.readRulesDir swaps all three resolvers under AMS.getAMSLock().
        // This is the same reentrant owner monitor as ProcessList/ActiveServices/BroadcastQueue,
        // not mProcLock and not a Firewall-private substitute. Free the replaced data after it.
        let old = {
            let _owner = self.ams.lock_owner();
            std::mem::replace(&mut *lock_unpoisoned(&self.rules), rules)
        };
        drop(old);
    }

    fn reload_rules(&self)->Result<(),CallbackFailure> {
        let rules = FirewallRules::read_directory(&self.rules_dir)?;
        log::info!(
            "Read new IntentFirewall rules (A:{} B:{} S:{})",
            rules.by_type[IntentFirewallType::Activity.index()].len(),
            rules.by_type[IntentFirewallType::Broadcast.index()].len(),
            rules.by_type[IntentFirewallType::Service.index()].len(),
        );
        self.publish_rules(rules);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn check_intent(
        &self,
        intent_type: IntentFirewallType,
        resolved_component: Option<&ComponentName>,
        intent: &Intent,
        caller_uid: i32,
        caller_pid: i32,
        receiving_uid: u32,
    ) -> Result<bool, FirewallFailure> {
        // Original checks acquire no AMS monitor; their callers keep their own original
        // owner interval. In particular, ActivityStarter holds WM's global monitor here.
        // Retain the resolved rule objects for this call, including a reentrant resolver
        // replacement. No short rules/attachment lock spans Package callbacks.
        let rules = lock_unpoisoned(&self.rules).clone();
        let context = MatchContext {
            resolved_component,
            intent,
            caller_uid,
            caller_pid,
            receiving_uid,
        };
        let mut block = false;
        let mut should_log = false;
        for rule in &rules.by_type[intent_type.index()] {
            if rule.selector_matches(&context) && rule.conditions_match(self, &context)? {
                block |= rule.block;
                should_log |= rule.log;
                if block && should_log {
                    break;
                }
            }
        }
        drop(rules);
        if should_log {
            self.log_match(intent_type, intent, caller_uid)?;
        }
        Ok(!block)
    }

    fn log_match(
        &self,
        intent_type: IntentFirewallType,
        intent: &Intent,
        caller_uid: i32,
    ) -> Result<(), String> {
        let packages = match u32::try_from(caller_uid) {
            Ok(caller_uid) => self.package_source()?.packages_for_uid(caller_uid)?,
            Err(_) => Vec::new(),
        };
        let package_count = i32::try_from(packages.len()).unwrap_or(i32::MAX);
        let joined = join_packages(&packages);
        write_ifw_event(
            intent_type,
            intent.component.as_ref(),
            caller_uid,
            package_count,
            joined.as_deref(),
            intent,
        );
        Ok(())
    }
}

#[derive(Default)]
struct FirewallRules {
    by_type: [Vec<Rule>; 3],
}

impl FirewallRules {
    fn read_directory(path: &Path) -> Result<Self,CallbackFailure> {
        let mut result = Self::default();
        let Ok(entries) = fs::read_dir(path) else {
            return Ok(result);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("xml") {
                continue;
            }
            match read_document(&path) {
                Ok(root) if root.name == "rules" => result.add_document(root, &path)?,
                Ok(root) => log::error!(
                    "Ignoring IntentFirewall {} with root {:?}",
                    path.display(),
                    root.name
                ),
                Err(error) => log::error!(
                    "Error reading IntentFirewall rules from {}: {error}",
                    path.display()
                ),
            }
        }
        Ok(result)
    }

    fn add_document(&mut self, root: Element, path: &Path)->Result<(),CallbackFailure> {
        for element in root.children {
            let intent_type = match element.name.as_str() {
                "activity" => IntentFirewallType::Activity,
                "broadcast" => IntentFirewallType::Broadcast,
                "service" => IntentFirewallType::Service,
                _ => continue,
            };
            match Rule::parse(element) {
                Ok(rule) => self.by_type[intent_type.index()].push(rule),
                Err(FirewallFailure::Original(error))=>return Err(error),
                Err(FirewallFailure::Boundary(error)) => log::error!(
                    "Ignoring malformed IntentFirewall rule in {}: {error}",
                    path.display()
                ),
            }
        }
        Ok(())
    }
}

struct MatchContext<'a> {
    resolved_component: Option<&'a ComponentName>,
    intent: &'a Intent,
    caller_uid: i32,
    caller_pid: i32,
    receiving_uid: u32,
}

struct Rule {
    intent_filters: Vec<IntentFilter>,
    component_filters: Vec<ComponentName>,
    conditions: Vec<Filter>,
    block: bool,
    log: bool,
}

impl Rule {
    fn parse(element: Element) -> Result<Self, FirewallFailure> {
        let block = parse_bool(element.attribute("block"));
        let log = parse_bool(element.attribute("log"));
        let mut rule = Self {
            intent_filters: Vec::new(),
            component_filters: Vec::new(),
            conditions: Vec::new(),
            block,
            log,
        };
        for child in element.children {
            match child.name.as_str() {
                "intent-filter" => rule.intent_filters.push(parse_intent_filter(child)?),
                "component-filter" => {
                    let name = child
                        .attribute("name")
                        .ok_or_else(|| "component-filter has no name".to_owned())?;
                    rule.component_filters.push(
                        ComponentName::unflatten(name)
                            .ok_or_else(|| format!("invalid component name {name:?}"))?,
                    );
                }
                _ => rule.conditions.push(Filter::parse(child)?),
            }
        }
        Ok(rule)
    }

    fn selector_matches(&self, context: &MatchContext<'_>) -> bool {
        self.intent_filters
            .iter()
            .any(|filter| filter.match_query(&context.intent.query(), false).is_some())
            || context.resolved_component.map_or(false, |component| {
                self.component_filters.contains(component)
            })
    }

    fn conditions_match(
        &self,
        firewall: &IntentFirewallInner,
        context: &MatchContext<'_>,
    ) -> Result<bool, FirewallFailure> {
        for condition in &self.conditions {
            if !condition.matches(firewall, context)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

enum Filter {
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
    String(StringValue, StringMatcher),
    Category(String),
    Sender(SenderKind),
    SenderPackage(String),
    SenderPermission(String),
    Port {
        lower: Option<i32>,
        upper: Option<i32>,
    },
}

impl Filter {
    fn parse(element: Element) -> Result<Self, FirewallFailure> {
        match element.name.as_str() {
            "and" => Ok(Self::And(parse_filter_children(element.children)?)),
            "or" => Ok(Self::Or(parse_filter_children(element.children)?)),
            "not" => {
                let mut children = parse_filter_children(element.children)?;
                if children.len() != 1 {
                    return Err(("<not> must contain exactly one child filter".to_owned()).into());
                }
                Ok(Self::Not(Box::new(children.remove(0))))
            }
            "action" => parse_string_filter(StringValue::Action, &element),
            "component" => parse_string_filter(StringValue::Component, &element),
            "component-name" => parse_string_filter(StringValue::ComponentName, &element),
            "component-package" => parse_string_filter(StringValue::ComponentPackage, &element),
            "data" => parse_string_filter(StringValue::Data, &element),
            "host" => parse_string_filter(StringValue::Host, &element),
            "mime-type" => parse_string_filter(StringValue::MimeType, &element),
            "scheme" => parse_string_filter(StringValue::Scheme, &element),
            "path" => parse_string_filter(StringValue::Path, &element),
            "scheme-specific-part" => {
                parse_string_filter(StringValue::SchemeSpecificPart, &element)
            }
            "category" => Ok(Self::Category(
                required_attribute(&element, "name")?.to_owned(),
            )),
            "sender" => Ok(Self::Sender(match required_attribute(&element, "type")? {
                "signature" => SenderKind::Signature,
                "system" => SenderKind::System,
                "system|signature" => SenderKind::SystemOrSignature,
                "userId" => SenderKind::UserId,
                value => return Err((format!("invalid sender type {value:?}")).into()),
            })),
            "sender-package" => Ok(Self::SenderPackage(
                required_attribute(&element, "name")?.to_owned(),
            )),
            "sender-permission" => Ok(Self::SenderPermission(
                required_attribute(&element, "name")?.to_owned(),
            )),
            "port" => parse_port_filter(&element),
            name => Err((format!("unknown filter element {name:?}")).into()),
        }
    }

    fn matches(
        &self,
        firewall: &IntentFirewallInner,
        context: &MatchContext<'_>,
    ) -> Result<bool, FirewallFailure> {
        match self {
            Self::And(children) => {
                for child in children {
                    if !child.matches(firewall, context)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::Or(children) => {
                for child in children {
                    if child.matches(firewall, context)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Self::Not(child) => Ok(!child.matches(firewall, context)?),
            Self::String(value, matcher) => matcher.matches(value.get(context).as_deref()),
            Self::Category(category) => Ok(context.intent.categories.contains(category)),
            Self::Sender(sender) => sender.matches(firewall, context),
            Self::SenderPackage(package_name) => {
                let Ok(caller_uid) = u32::try_from(context.caller_uid) else {
                    return Ok(false);
                };
                Ok(firewall
                    .package_source()?
                    .package_app_id(package_name)?
                    .map_or(false, |app_id| app_id == caller_uid % PER_USER_RANGE))
            }
            Self::SenderPermission(permission) => {
                let Ok(caller_uid) = u32::try_from(context.caller_uid) else {
                    return Ok(false);
                };
                firewall.permissions.check_component_permission(
                    Some(permission),
                    context.caller_pid,
                    caller_uid,
                    context.receiving_uid,
                    true,
                ).map_err(Into::into)
            }
            Self::Port { lower, upper } => {
                let Some(port) = context.intent.data.port else {
                    return Ok(false);
                };
                Ok(lower.map_or(true, |lower| lower <= port)
                    && upper.map_or(true, |upper| upper >= port))
            }
        }
    }
}

fn parse_filter_children(children: Vec<Element>) -> Result<Vec<Filter>, FirewallFailure> {
    children.into_iter().map(Filter::parse).collect()
}

#[derive(Clone, Copy)]
enum SenderKind {
    Signature,
    System,
    SystemOrSignature,
    UserId,
}

impl SenderKind {
    fn matches(
        self,
        firewall: &IntentFirewallInner,
        context: &MatchContext<'_>,
    ) -> Result<bool, FirewallFailure> {
        let caller_uid = u32::try_from(context.caller_uid).ok();
        match self {
            Self::Signature => match caller_uid {
                Some(caller_uid) => firewall
                    .package_source()?
                    .signatures_match(caller_uid, context.receiving_uid).map_err(Into::into),
                None => Ok(false),
            },
            Self::System => is_privileged_sender(firewall, context),
            Self::SystemOrSignature => {
                if is_privileged_sender(firewall, context)? {
                    return Ok(true);
                }
                match caller_uid {
                    Some(caller_uid) => firewall
                        .package_source()?
                        .signatures_match(caller_uid, context.receiving_uid).map_err(Into::into),
                    None => Ok(false),
                }
            }
            Self::UserId => match caller_uid {
                Some(caller_uid) => firewall.permissions.check_component_permission(
                    None,
                    context.caller_pid,
                    caller_uid,
                    context.receiving_uid,
                    false,
                ).map_err(Into::into),
                None => Ok(false),
            },
        }
    }
}

fn is_privileged_sender(
    firewall: &IntentFirewallInner,
    context: &MatchContext<'_>,
) -> Result<bool, FirewallFailure> {
    if context.caller_uid == SYSTEM_UID
        || context.caller_uid == 0
        || context.caller_pid == firewall.service_pid
        || context.caller_pid == 0
    {
        Ok(true)
    } else {
        match u32::try_from(context.caller_uid) {
            Ok(caller_uid) => firewall.package_source()?.is_uid_privileged(caller_uid).map_err(Into::into),
            Err(_) => Ok(false),
        }
    }
}

#[derive(Clone, Copy)]
enum StringValue {
    Action,
    Component,
    ComponentName,
    ComponentPackage,
    Data,
    Host,
    MimeType,
    Scheme,
    Path,
    SchemeSpecificPart,
}

impl StringValue {
    fn get(self, context: &MatchContext<'_>) -> Option<String> {
        match self {
            Self::Action => context.intent.action.clone(),
            Self::Component => context
                .resolved_component
                .map(ComponentName::flatten_to_string),
            Self::ComponentName => context
                .resolved_component
                .map(|component| component.class_name().to_owned()),
            Self::ComponentPackage => context
                .resolved_component
                .map(|component| component.package_name().to_owned()),
            Self::Data => context.intent.data_uri.clone(),
            Self::Host => context.intent.data.host.clone(),
            Self::MimeType => context.intent.mime_type.clone(),
            Self::Scheme => context.intent.data.scheme.clone(),
            Self::Path => context.intent.data.path.clone(),
            Self::SchemeSpecificPart => context.intent.data.scheme_specific_part.clone(),
        }
    }
}

enum StringMatcher {
    Equals(String),
    StartsWith(String),
    Contains(String),
    Pattern(String),
    Regex(Arc<CompiledPattern>),
    IsNull(bool),
}

impl StringMatcher {
    fn matches(&self, value: Option<&str>) -> Result<bool, FirewallFailure> {
        if let Self::Regex(pattern) = self {
            let Some(value) = value else { return Ok(false) };
            let input: Vec<u16> = value.encode_utf16().collect();
            return Ok(pattern.matcher(Some(&input))?.matches());
        }
        Ok(match self {
            Self::Equals(s) => value.map_or(false, |v| v == s),
            Self::StartsWith(s) => value.map_or(false, |v| v.starts_with(s)),
            Self::Contains(s) => value.map_or(false, |v| v.contains(s)),
            Self::Pattern(s) => value.map_or(false, |v| simple_glob_matches(s, v)),
            Self::IsNull(v) => value.is_none() == *v,
            Self::Regex(_) => unreachable!(),
        })
    }
}

fn parse_string_filter(value: StringValue, element: &Element) -> Result<Filter, FirewallFailure> {
    let mut matcher = None;
    for (name, attribute_value) in &element.attributes {
        let parsed = match name.as_str() {
            "equals" => Some(StringMatcher::Equals(attribute_value.clone())),
            "startsWith" => Some(StringMatcher::StartsWith(attribute_value.clone())),
            "contains" => Some(StringMatcher::Contains(attribute_value.clone())),
            "pattern" => Some(StringMatcher::Pattern(attribute_value.clone())),
            "regex" => Some(StringMatcher::Regex(CompiledPattern::compile(Some(&attribute_value.encode_utf16().collect::<Vec<_>>()))
                .map_err(|(_, failure)| FirewallFailure::Original(failure))?)),
            "isNull" => Some(StringMatcher::IsNull(parse_bool(Some(
                attribute_value.as_str(),
            )))),
            _ => None,
        };
        if let Some(parsed) = parsed {
            if matcher.is_some() {
                return Err(("multiple string filter attributes".to_owned()).into());
            }
            matcher = Some(parsed);
        }
    }
    Ok(Filter::String(
        value,
        matcher.unwrap_or(StringMatcher::IsNull(false)),
    ))
}

fn parse_port_filter(element: &Element) -> Result<Filter, FirewallFailure> {
    let equals = element.attribute("equals").map(parse_port).transpose()?;
    let min = element.attribute("min").map(parse_port).transpose()?;
    let max = element.attribute("max").map(parse_port).transpose()?;
    if equals.is_some() && (min.is_some() || max.is_some()) {
        return Err(("port filter cannot combine equals and range".to_owned()).into());
    }
    let (lower, upper) = match equals {
        Some(value) => (Some(value), Some(value)),
        None => (min, max),
    };
    Ok(Filter::Port { lower, upper })
}

fn parse_port(value: &str) -> Result<i32, String> {
    value
        .parse()
        .map_err(|_| format!("invalid port value {value:?}"))
}

fn parse_intent_filter(element: Element) -> Result<IntentFilter, String> {
    let mut filter = IntentFilter::default();
    for child in element.children {
        match child.name.as_str() {
            "action" => {
                if let Some(name) = child.attribute("name") {
                    filter.add_action(name);
                }
            }
            "cat" => {
                if let Some(name) = child.attribute("name") {
                    filter.add_category(name);
                }
            }
            "staticType" | "type" => {
                if let Some(name) = child.attribute("name") {
                    // IntentFilter.readFromXml ignores malformed MIME declarations.
                    let _ = filter.add_data_type(name);
                }
            }
            "scheme" => {
                if let Some(name) = child.attribute("name") {
                    filter.add_data_scheme(name);
                }
            }
            "ssp" => {
                if let Some(pattern) = xml_pattern(&child)? {
                    filter.scheme_specific_parts.push(pattern);
                }
            }
            "auth" => {
                if let Some(host) = child.attribute("host") {
                    let port = child
                        .attribute("port")
                        .and_then(|port| port.parse::<i32>().ok());
                    filter.authorities.push(DataAuthority {
                        host: host.to_owned(),
                        port,
                    });
                }
            }
            "path" => {
                if let Some(pattern) = xml_pattern(&child)? {
                    filter.paths.push(pattern);
                }
            }
            // MIME groups and extras do not participate in Android 14 firewall matching.
            "group" | "extras" => {}
            name => log::warn!("Unknown tag parsing IntentFirewall IntentFilter: {name}"),
        }
    }
    Ok(filter)
}

fn xml_pattern(element: &Element) -> Result<Option<DataPattern>, String> {
    let choices = [
        ("literal", PatternKind::Literal),
        ("prefix", PatternKind::Prefix),
        ("sglob", PatternKind::SimpleGlob),
        ("aglob", PatternKind::AdvancedGlob),
        ("suffix", PatternKind::Suffix),
    ];
    for (attribute, kind) in choices {
        if let Some(value) = element.attribute(attribute) {
            return DataPattern::new(kind, value).map(Some);
        }
    }
    Ok(None)
}

#[derive(Debug)]
struct Element {
    name: String,
    attributes: BTreeMap<String, String>,
    children: Vec<Element>,
}

impl Element {
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }
}

fn read_document(path: &Path) -> Result<Element, String> {
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut xml = Vec::new();
    file.read_to_end(&mut xml)
        .map_err(|error| error.to_string())?;
    let mut stack = Vec::<Element>::new();
    let mut root = None;
    for event in EventReader::new(xml.as_slice()) {
        match event.map_err(|error| error.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => stack.push(Element {
                name: name.local_name,
                attributes: attributes_map(attributes),
                children: Vec::new(),
            }),
            XmlEvent::EndElement { .. } => {
                let element = stack
                    .pop()
                    .ok_or_else(|| "IntentFirewall XML depth underflow".to_owned())?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(element);
                } else if root.replace(element).is_some() {
                    return Err("IntentFirewall XML has multiple root elements".to_owned());
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("IntentFirewall XML has unterminated elements".to_owned());
    }
    root.ok_or_else(|| "IntentFirewall XML has no root element".to_owned())
}

fn attributes_map(attributes: Vec<OwnedAttribute>) -> BTreeMap<String, String> {
    attributes
        .into_iter()
        .map(|attribute| (attribute.name.local_name, attribute.value))
        .collect()
}

fn required_attribute<'a>(element: &'a Element, name: &str) -> Result<&'a str, String> {
    element
        .attribute(name)
        .ok_or_else(|| format!("<{}> requires {name:?}", element.name))
}

fn parse_bool(value: Option<&str>) -> bool {
    value.map_or(false, |value| value.eq_ignore_ascii_case("true"))
}

fn join_packages(packages: &[String]) -> Option<String> {
    let mut joined = String::new();
    for package in packages {
        // AOSP intentionally includes one comma in this fit calculation for the first package.
        if joined.len() + package.len() + 1 < LOG_PACKAGES_MAX_LENGTH {
            if !joined.is_empty() {
                joined.push(',');
            }
            joined.push_str(package);
        } else if joined.len() >= LOG_PACKAGES_SUFFICIENT_LENGTH {
            return Some(joined);
        }
    }
    if !joined.is_empty() {
        return Some(joined);
    }
    packages.first().map(|package| {
        let keep = LOG_PACKAGES_MAX_LENGTH - 1;
        let characters = package.chars().collect::<Vec<_>>();
        let start = characters.len().saturating_sub(keep);
        format!("{}-", characters[start..].iter().collect::<String>())
    })
}

#[cfg(target_os = "android")]
fn write_ifw_event(
    intent_type: IntentFirewallType,
    component: Option<&ComponentName>,
    caller_uid: i32,
    package_count: i32,
    packages: Option<&str>,
    intent: &Intent,
) {
    let component = component.map(ComponentName::flatten_to_short_string);
    let fields = [
        component.as_deref(),
        packages,
        intent.action.as_deref(),
        intent.mime_type.as_deref(),
        intent.data_uri.as_deref(),
    ];
    let slices = fields.map(|field| match field {
        Some(field) => NativeStringSlice {
            data: field.as_ptr(),
            len: field.len(),
            present: 1,
        },
        None => NativeStringSlice {
            data: std::ptr::null(),
            len: 0,
            present: 0,
        },
    });
    unsafe {
        native_activity_manager_log_ifw_intent(
            intent_type as i32,
            slices[0],
            caller_uid,
            package_count,
            slices[1],
            slices[2],
            slices[3],
            slices[4],
            intent.flags as i32,
        );
    }
}

#[cfg(not(target_os = "android"))]
fn write_ifw_event(
    intent_type: IntentFirewallType,
    component: Option<&ComponentName>,
    caller_uid: i32,
    package_count: i32,
    packages: Option<&str>,
    intent: &Intent,
) {
    log::info!(
        "ifw_intent_matched type={} component={:?} uid={} package_count={} packages={:?} action={:?} mime={:?} uri={:?} flags={}",
        intent_type as i32,
        component.map(ComponentName::flatten_to_short_string),
        caller_uid,
        package_count,
        packages,
        intent.action,
        intent.mime_type,
        intent.data_uri,
        intent.flags,
    );
}

#[cfg(target_os = "android")]
#[repr(C)]
#[derive(Clone, Copy)]
struct NativeStringSlice {
    data: *const u8,
    len: usize,
    present: u8,
}

#[cfg(target_os = "android")]
extern "C" {
    fn native_activity_manager_log_ifw_intent(
        intent_type: i32,
        component: NativeStringSlice,
        caller_uid: i32,
        package_count: i32,
        packages: NativeStringSlice,
        action: NativeStringSlice,
        mime_type: NativeStringSlice,
        uri: NativeStringSlice,
        flags: i32,
    );
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::Looper;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct ReentrantPackages {
        firewall: Weak<IntentFirewallInner>,
        fail: AtomicBool,
    }
    impl IntentFirewallPackageSource for ReentrantPackages {
        fn package_app_id(&self, _: &str) -> Result<Option<u32>, String> {
            let firewall = self.firewall.upgrade().unwrap();
            assert!(!firewall.ams.owner_is_held_by_current_thread());
            // Fail promptly rather than hanging if a future edit retains either private
            // lock across this foreign-owner callback.
            assert!(firewall.rules.try_lock().is_ok());
            assert!(firewall.packages.try_lock().is_ok());
            firewall.publish_rules(FirewallRules::default());
            if self.fail.load(Ordering::Relaxed) { Err("Package query failure".to_owned()) }
            else { Ok(Some(12345)) }
        }
        fn is_uid_privileged(&self, _: u32) -> Result<bool, String> { unreachable!() }
        fn signatures_match(&self, _: u32, _: u32) -> Result<bool, String> { unreachable!() }
        fn packages_for_uid(&self, _: u32) -> Result<Vec<String>, String> { unreachable!() }
    }

    #[test]
    fn firewall_reentry_adds_no_ams_monitor_and_keeps_snapshot_without_private_locks() {
        let looper = Looper::prepare_current_thread().unwrap();
        let handler = Handler::with_options(&looper, true, false);
        let ams = SharedActivityManagerState::default();
        let firewall = Arc::new_cyclic(|weak| IntentFirewallInner {
            rules_dir: PathBuf::new(), ams: ams.clone(),
            rules: Mutex::new(Arc::new(FirewallRules::default())),
            packages: Mutex::new(None),
            permissions: Arc::new(super::super::permission::ActivityManagerPermissionAuthority::new(7777)),
            service_pid: 7777,
            reload_handler: handler.typed(Arc::new(ReloadDispatcher { inner: weak.clone() })),
        });
        let component = ComponentName::unflatten("com.test/.Service").unwrap();
        let rule = || {
            let mut rules = FirewallRules::default();
            rules.by_type[IntentFirewallType::Service.index()].push(Rule {
                intent_filters: Vec::new(), component_filters: vec![component.clone()],
                conditions: vec![Filter::SenderPackage("com.test".to_owned())],
                block: true, log: false,
            });
            rules
        };
        let check = || firewall.check_intent(IntentFirewallType::Service, Some(&component),
            &Intent::default(), 12345, 123, 12345);
        firewall.publish_rules(rule());
        assert!(check().unwrap_err().to_string().contains("not attached"));
        let packages = Arc::new(ReentrantPackages { firewall: Arc::downgrade(&firewall), fail: AtomicBool::new(false) });
        firewall.attach_package_source(packages.clone()).unwrap();
        assert!(firewall.attach_package_source(packages.clone()).is_err());
        // The callback replaced the resolvers, but the current candidate still refers to the
        // old blocking rule. Only the next invocation sees the empty replacement.
        assert!(!check().unwrap());
        assert!(check().unwrap());
        firewall.publish_rules(rule());
        packages.fail.store(true, Ordering::Relaxed);
        assert_eq!(check().unwrap_err().to_string(), "Package query failure");
        assert!(!ams.owner_is_held_by_current_thread());
        looper.queue().quit(false).unwrap();
    }
}
