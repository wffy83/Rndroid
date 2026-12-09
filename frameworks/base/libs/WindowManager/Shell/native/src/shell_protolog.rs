// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original APK ShellProtoLogImpl class fields and ShellProtoLogGroup enums.
//! Its Base instance and the protected cross-subclass group map stay in Frame;
//! this owner never borrows Framework ProtoLogImpl's different singleton/flags.
use crate::{shell_command_handler::RegistrationLogging, shell_init::InitLogging};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_protolog_base_sdk::{Base, GroupReference, Utf16, Utf8};
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, Ordering}}};

const GROUPS: [(&str, bool, &str); 15] = [
    ("WM_SHELL_INIT", true, "WindowManagerShell"),
    ("WM_SHELL_TASK_ORG", false, "WindowManagerShell"),
    ("WM_SHELL_TRANSITIONS", true, "WindowManagerShell"),
    ("WM_SHELL_RECENTS_TRANSITION", true, "ShellRecents"),
    ("WM_SHELL_DRAG_AND_DROP", true, "WindowManagerShell"),
    ("WM_SHELL_STARTING_WINDOW", false, "ShellStartingWindow"),
    ("WM_SHELL_BACK_PREVIEW", true, "ShellBackPreview"),
    ("WM_SHELL_RECENT_TASKS", false, "WindowManagerShell"),
    ("WM_SHELL_PICTURE_IN_PICTURE", true, "WindowManagerShell"),
    ("WM_SHELL_SPLIT_SCREEN", true, "ShellSplitScreen"),
    ("WM_SHELL_SYSUI_EVENTS", false, "WindowManagerShell"),
    ("WM_SHELL_DESKTOP_MODE", false, "WindowManagerShell"),
    ("WM_SHELL_FLOATING_APPS", false, "WindowManagerShell"),
    ("WM_SHELL_FOLDABLE", false, "WindowManagerShell"),
    ("TEST_GROUP", false, "WindowManagerShellProtoLogTest"),
];
struct Group {
    name: &'static str,
    tag: Vec<u16>,
    log_to_proto: AtomicBool,
    log_to_logcat: AtomicBool,
}
impl Group {
    fn reference(self: &Arc<Self>) -> GroupReference {
        let retained = Arc::into_raw(self.clone()).cast();
        GroupReference { object: unsafe { Reference::from_raw_parts(retained, retain_group, release_group) },
            name: Utf8 { data: self.name.as_ptr(), length: self.name.len() },
            tag: Utf16 { data: self.tag.as_ptr(), length: self.tag.len() },
            log_to_proto, log_to_logcat }
    }
}
// API: M:com.android.internal.protolog.BaseProtoLogImpl#addLogGroupEnum(IProtoLogGroup[])
unsafe extern "C" fn retain_group(object: *const c_void) { Arc::increment_strong_count(object.cast::<Group>()); }
// API: M:com.android.internal.protolog.BaseProtoLogImpl#addLogGroupEnum(IProtoLogGroup[])
unsafe extern "C" fn release_group(object: *const c_void) { drop(Arc::from_raw(object.cast::<Group>())); }
// API: M:com.android.internal.protolog.common.IProtoLogGroup#isLogToProto()
unsafe extern "C" fn log_to_proto(object: *const c_void) -> bool {
    (*object.cast::<Group>()).log_to_proto.load(Ordering::SeqCst)
}
// API: M:com.android.internal.protolog.common.IProtoLogGroup#isLogToLogcat()
unsafe extern "C" fn log_to_logcat(object: *const c_void) -> bool {
    (*object.cast::<Group>()).log_to_logcat.load(Ordering::SeqCst)
}
struct ClassFields {
    groups: [Arc<Group>; 15],
    // Static enum registration is an original process class root, not a new
    // service registry. The Base LOG_GROUPS entries retain those exact enums
    // until replacement/process retirement.
    registered: bool,
    instance: Option<Arc<Base>>,
}
/// One original loaded ShellProtoLogImpl class-field set, supplied by the actual
/// SystemUI/WM class owner. Logging carries no Application backedge.
pub struct ShellProtoLog;
struct Class { monitor: Monitor, fields: Mutex<ClassFields> }
// Original APK class-static fields, not one singleton per WMComponent. They
// initialize at the first actual ShellProtoLogImpl call, not adapter creation.
static CLASS: Lazy<Class> = Lazy::new(|| Class { monitor: Monitor::new(),
    fields: Mutex::new(ClassFields {
        groups: std::array::from_fn(|index| {
            let (name, text, tag) = GROUPS[index];
            Arc::new(Group { name, tag: tag.encode_utf16().collect(),
                log_to_proto: AtomicBool::new(true), log_to_logcat: AtomicBool::new(text) })
        }), registered: false, instance: None }) });
impl ShellProtoLog {
    /// Logging adapter to the one original loaded APK class.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
    /// Original generated WM_SHELL_TASK_ORG enable gate, before log arguments.
    pub fn task_organizer_enabled(&self) -> Result<bool, CallbackFailure> {
        // Referencing the original enum initializes all constants before
        // ShellProtoLogImpl.getSingleInstance is demanded by the proto arm.
        let group = lock(&CLASS.fields).groups[1].clone();
        Ok(group.log_to_logcat.load(Ordering::SeqCst)
            || (group.log_to_proto.load(Ordering::SeqCst) && self.singleton()?.is_proto_enabled()))
    }
    /// Original transformed TaskOrganizer verbose text diagnostic.
    pub fn task_organizer_log(&self, hash: i32, format: &str, args: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> {
        let instance = self.singleton()?;
        let group = lock(&CLASS.fields).groups[1].reference();
        instance.log_strings(&group, 2, hash, Some(&format.encode_utf16().collect::<Vec<_>>()), args)
    }
    /// Original RootTaskDisplayAreaOrganizer removed-display warning on the same group.
    pub fn task_organizer_warn(&self, hash: i32, format: &str, args: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> {
        let instance = self.singleton()?;
        let group = lock(&CLASS.fields).groups[1].reference();
        instance.log_strings(&group, 5, hash, Some(&format.encode_utf16().collect::<Vec<_>>()), args)
    }
    /// Original two Transitions constructor verbose calls, on their declaring group.
    pub fn adding_transition_handler(&self, remote: bool) -> Result<(), CallbackFailure> {
        let flag = lock(&CLASS.fields).groups[2].clone();
        // Original generated ShellProtoLogCache gate precedes the actual v call.
        if !(flag.log_to_logcat.load(Ordering::SeqCst)
            || (flag.log_to_proto.load(Ordering::SeqCst) && self.singleton()?.is_proto_enabled())) {
            return Ok(());
        }
        let instance = self.singleton()?;
        let group = lock(&CLASS.fields).groups[2].reference();
        // Original generated viewer entries, not invented event ids.
        let (hash, text) = if remote { (2096035537, "addHandler: Remote") }
            else { (-1438128520, "addHandler: Default") };
        instance.log_strings(&group, 2, hash, Some(&text.encode_utf16().collect::<Vec<_>>()), &[])
    }
    /// Original WM_SHELL_STARTING_WINDOW generated gate, before log arguments.
    pub fn starting_window_enabled(&self) -> Result<bool, CallbackFailure> {
        let group = lock(&CLASS.fields).groups[5].clone();
        Ok(group.log_to_logcat.load(Ordering::SeqCst)
            || (group.log_to_proto.load(Ordering::SeqCst) && self.singleton()?.is_proto_enabled()))
    }
    /// Original transformed verbose starting-window message, after its gate.
    pub fn starting_window_log(&self, hash: i32, format: &str, args: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> {
        if !self.starting_window_enabled()? { return Ok(()); }
        let instance = self.singleton()?;
        let group = lock(&CLASS.fields).groups[5].reference();
        instance.log_strings(&group, 2, hash, Some(&format.encode_utf16().collect::<Vec<_>>()), args)
    }
    /// Original WM_SHELL_RECENT_TASKS generated gate, before log arguments.
    pub fn recents_enabled(&self) -> Result<bool, CallbackFailure> {
        let group = lock(&CLASS.fields).groups[7].clone();
        Ok(group.log_to_logcat.load(Ordering::SeqCst)
            || (group.log_to_proto.load(Ordering::SeqCst) && self.singleton()?.is_proto_enabled()))
    }
    /// Original transformed verbose RecentTasksController message.
    pub fn recents_log(&self, hash: i32, format: &str, args: &[Option<&[u16]>]) -> Result<(), CallbackFailure> {
        let instance = self.singleton()?;
        let group = lock(&CLASS.fields).groups[7].reference();
        instance.log_strings(&group, 2, hash, Some(&format.encode_utf16().collect::<Vec<_>>()), args)
    }
    pub(crate) fn foldable_error(&self, hash: i32, format: &str, args: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> {
        let group = lock(&CLASS.fields).groups[13].clone();
        if !group.log_to_logcat.load(Ordering::SeqCst)
            && !(group.log_to_proto.load(Ordering::SeqCst) && self.singleton()?.is_proto_enabled()) {
            return Ok(());
        }
        self.singleton()?.log_strings(&group.reference(), 6, hash,
            Some(&format.encode_utf16().collect::<Vec<_>>()), args)
    }
    /// Original ShellController registration log precedes its duplicate-key check/put.
    pub fn adding_external_interface(&self, name: &str, key: &str) -> Result<(), CallbackFailure> {
        self.init_log(1861372954, "Adding external interface from %s with key %s", &[
            Some(&name.encode_utf16().collect::<Vec<_>>()), Some(&key.encode_utf16().collect::<Vec<_>>())])
    }
    fn sysui_log_group(&self) -> Result<Option<(Arc<Base>, GroupReference)>, CallbackFailure> {
        let flag = lock(&CLASS.fields).groups[10].clone();
        if !flag.log_to_logcat.load(Ordering::SeqCst)
            && !(flag.log_to_proto.load(Ordering::SeqCst) && self.singleton()?.is_proto_enabled()) {
            return Ok(None);
        }
        Ok(Some((self.singleton()?, flag.reference())))
    }

    /// Original first configuration log. The argument is formatted only while enabled.
    pub fn initial_configuration(&self, configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> {
        if let Some((logger, group)) = self.sysui_log_group()? {
            let text = configuration.diagnostic_text()?;
            logger.log_strings(&group, 2, 1481510239,
                Some(&"Initial Configuration: %s".encode_utf16().collect::<Vec<_>>()), &[Some(&text)])?;
        }
        Ok(())
    }

    /// Original successive configuration and diff logs, in call order.
    pub fn configuration_changed(&self, configuration: &native_configuration_client::Configuration,
        diff: u32) -> Result<(), CallbackFailure> {
        if let Some((logger, group)) = self.sysui_log_group()? {
            let text = configuration.diagnostic_text()?;
            logger.log_strings(&group, 2, -414557065,
                Some(&"New configuration change: %s".encode_utf16().collect::<Vec<_>>()), &[Some(&text)])?;
        }
        if let Some((logger, group)) = self.sysui_log_group()? {
            let text = native_configuration_client::Configuration::diff_to_string(diff);
            logger.log_strings(&group, 2, -1967163262,
                Some(&"\tchanges=%s".encode_utf16().collect::<Vec<_>>()),
                &[Some(&text.encode_utf16().collect::<Vec<_>>())])?;
        }
        Ok(())
    }

    /// Original user change log preceding Shell listeners.
    pub fn user_changed(&self, user: i32) -> Result<(), CallbackFailure> {
        if let Some((logger, group)) = self.sysui_log_group()? {
            // The existing text bridge receives the decimal form of the original argument.
            let text: Vec<u16> = user.to_string().encode_utf16().collect();
            logger.log_strings(&group, 2, -1330260979,
                Some(&"User changed: id=%s".encode_utf16().collect::<Vec<_>>()), &[Some(&text)])?;
        }
        Ok(())
    }

    /// Original profile-list notification log preceding Shell listeners.
    pub fn user_profiles_changed(&self) -> Result<(), CallbackFailure> {
        if let Some((logger, group)) = self.sysui_log_group()? {
            logger.log_strings(&group, 2, -186408060,
                Some(&"User profiles changed".encode_utf16().collect::<Vec<_>>()), &[])?;
        }
        Ok(())
    }
    /// Same transformed keyguard event hash/group; Boolean.toString occurs after the enable gate.
    pub fn keyguard_visibility_changed(&self, visible: bool, occluded: bool, animating_dismiss: bool)
        -> Result<(), CallbackFailure> {
        self.sysui_keyguard_log(Some([visible, occluded, animating_dismiss]))
    }
    /// Original no-argument transformed dismiss event.
    pub fn keyguard_dismiss_animation_finished(&self) -> Result<(), CallbackFailure> {
        self.sysui_keyguard_log(None)
    }
    fn sysui_keyguard_log(&self, values: Option<[bool; 3]>) -> Result<(), CallbackFailure> {
        let result: Result<(), CallbackFailure> = (|| {
            let Some((instance, group)) = self.sysui_log_group()? else {
                return Ok(());
            };
            match values {
                Some(values) => {
                    // This literal has exactly three %b Boolean arguments. The existing
                    // text SDK carries their exact Boolean.toString, so %s preserves the
                    // original TextUtils.formatSimple result without reinterpreting String
                    // arguments as Boolean's non-null=true branch. Proto output is still
                    // the Base owner's explicitly unpaired branch, not text substituted.
                    let args = values.map(|value| value.to_string().encode_utf16().collect::<Vec<_>>());
                    instance.log_strings(&group, 2, 1941251996,
                        Some(&"Keyguard visibility changed: visible=%s occluded=%s animatingDismiss=%s".encode_utf16().collect::<Vec<_>>()),
                        &[Some(&args[0]), Some(&args[1]), Some(&args[2])])
                },
                None => instance.log_strings(&group, 2, 628675951,
                    Some(&"Keyguard dismiss animation finished".encode_utf16().collect::<Vec<_>>()), &[]),
            }
        })();
        result
    }
    /// Original static addHandler log uses the same declaring class, not another Base.
    pub(crate) fn transition_handler_added(name:&str)->Result<(),CallbackFailure>{
        let adapter=Self;
        let flag=lock(&CLASS.fields).groups[2].clone();
        if !(flag.log_to_logcat.load(Ordering::SeqCst)
            || (flag.log_to_proto.load(Ordering::SeqCst) && adapter.singleton()?.is_proto_enabled())){
            return Ok(());
        }
        let instance=adapter.singleton()?;
        let group=lock(&CLASS.fields).groups[2].reference();
        let name=name.encode_utf16().collect::<Vec<_>>();
        instance.log_strings(&group,2,-1826225975,
            Some(&"addHandler: %s".encode_utf16().collect::<Vec<_>>()),&[Some(&name)])
    }
    pub(crate) fn singleton(&self) -> Result<Arc<Base>, CallbackFailure> {
        let _class = CLASS.monitor.enter();
        if !lock(&CLASS.fields).registered {
            let groups: Vec<_> = lock(&CLASS.fields).groups.iter().map(Group::reference).collect();
            // Each registered enum owns its data. Code is process resident;
            // logging does not need an Application backedge.
            Base::add_groups(&groups)?;
            lock(&CLASS.fields).registered = true;
        }
        if let Some(instance) = lock(&CLASS.fields).instance.clone() { return Ok(instance); }
        let instance = Arc::new(Base::new(
            &"/data/misc/wmtrace/shell_log.winscope".encode_utf16().collect::<Vec<_>>(),
            &"/system_ext/etc/wmshell.protolog.json.gz".encode_utf16().collect::<Vec<_>>(), 1024 * 1024)?);
        let old = lock(&CLASS.fields).instance.replace(instance.clone());
        drop(old);
        Ok(instance)
    }
    fn init_log(&self, hash: i32, format: &str, args: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> {
        let instance = self.singleton()?;
        let group = lock(&CLASS.fields).groups[0].reference();
        instance.log_strings(&group, 2, hash, Some(&format.encode_utf16().collect::<Vec<_>>()), args)
    }
}
// Hashes are the original ProtoLogTool viewer entries for these exact five
// source-position/message/VERBOSE/WM_SHELL_INIT calls, not invented event ids.
impl InitLogging for ShellProtoLog {
    fn adding_callback(&self, name: &str) -> Result<(), CallbackFailure> {
        self.init_log(1988667565, "Adding init callback for %s", &[Some(&name.encode_utf16().collect::<Vec<_>>())])
    }
    fn initializing_components(&self, count: usize) -> Result<(), CallbackFailure> {
        self.init_log(-1361799684, "Initializing Shell Components: %d", &[Some(
            &(count as i32).to_string().encode_utf16().collect::<Vec<_>>())])
    }
    fn callback_duration(&self, name: &str, millis: i64) -> Result<(), CallbackFailure> {
        self.init_log(1745263573, "\t%s init took %dms", &[
            Some(&name.encode_utf16().collect::<Vec<_>>()),
            Some(&millis.to_string().encode_utf16().collect::<Vec<_>>())])
    }
}
impl RegistrationLogging for ShellProtoLog {
    fn adding_dump(&self, name: &str) -> Result<(), CallbackFailure> {
        self.init_log(-913222528, "Adding dump callback for %s", &[Some(&name.encode_utf16().collect::<Vec<_>>())])
    }
    fn adding_command(&self, command: &str, name: &str) -> Result<(), CallbackFailure> {
        self.init_log(568095130, "Adding command class %s for %s", &[
            Some(&command.encode_utf16().collect::<Vec<_>>()), Some(&name.encode_utf16().collect::<Vec<_>>())])
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
