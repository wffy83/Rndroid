// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InternalEnumerateClient, RemovalClient and InternalCleanupClient
//! state. Concrete modality monitors supply the original abstract HAL methods;
//! persisted templates remain in their BiometricUtils owner, not in this scheduler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::{base_monitor::HalClientState,
    client_monitor::{BaseClientMonitor, ClientMonitorCallback}};
use crate::native_biometric_context_provider::logger::BiometricLogger;
use native_framework::{native_biometric_interfaces::fingerprint::Identifier,
    native_context_impl::NativeApplicationContext, native_handler_runtime::CallbackFailure,
    native_log_output as log};
use std::{collections::HashMap, sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}}};

/// Original BiometricUtils interface. Its implementation owns the actual file/cache.
pub trait BiometricUtils<I: Identifier>: Send + Sync {
    /// Original defensive getBiometricsForUser result.
    fn biometrics(&self, context: &Arc<NativeApplicationContext>, user: i32)
        -> Result<Vec<Arc<I>>, CallbackFailure>;
    /// Original asynchronous persisted removal.
    fn remove(&self, context: &Arc<NativeApplicationContext>, user: i32, id: i32)
        -> Result<(), CallbackFailure>;
}

/// Same Sensor-owned map, changed only at the original completed callbacks.
pub type AuthenticatorIds = Arc<Mutex<HashMap<i32, i64>>>;

struct EnumerationFields<I> { enrolled: Vec<Arc<I>>, unknown: Vec<Arc<I>> }
/// The inherited enumeration state of one concrete InternalEnumerateClient.
pub struct InternalEnumerateState<I: Identifier, T: Send + Sync + 'static> {
    hal: HalClientState<T>, utils: Arc<dyn BiometricUtils<I>>,
    fields: Mutex<EnumerationFields<I>>,
}
impl<I: Identifier + 'static, T: Send + Sync + 'static> InternalEnumerateState<I, T> {
    /// Original subclass constructor has already completed its HalClient prefix.
    pub fn new(hal: HalClientState<T>, enrolled: Vec<Arc<I>>, utils: Arc<dyn BiometricUtils<I>>)
        -> Self { Self { hal, utils, fields: Mutex::new(EnumerationFields { enrolled, unknown: Vec::new() }) } }
    /// Same inherited fields and lazy supplier.
    pub fn hal(&self) -> &HalClientState<T> { &self.hal }
    /// Original getUnknownHALTemplates; list members remain the actual identifiers.
    pub fn unknown(&self) -> Vec<Arc<I>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unknown.clone()
    }
    /// Original EnumerateConsumer. Mutation precedes the completion check/log.
    pub fn on_enumeration_result(&self, monitor: &dyn BaseClientMonitor,
        identifier: Option<Arc<I>>, remaining: i32) -> Result<(), CallbackFailure> {
        if let Some(identifier) = identifier {
            message(2, "Biometrics/InternalEnumerateClient", &format!(
                "handleEnumeratedTemplate: {}", identifier.biometric_id()))?;
            let matched = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(index) = fields.enrolled.iter().position(|entry|
                    entry.biometric_id() == identifier.biometric_id()) {
                    let old = fields.enrolled.remove(index);
                    // Identifier fields are Framework-owned plain values. Still drop
                    // removed references after the native bookkeeping mutex.
                    drop(fields); drop(old); true
                } else {
                    if identifier.biometric_id() != 0 { fields.unknown.push(identifier); }
                    false
                }
            };
            message(2, "Biometrics/InternalEnumerateClient", &format!("Matched: {matched}"))?;
        } else { message(3, "Biometrics/InternalEnumerateClient", "Null identifier")?; }
        if remaining == 0 {
            self.template_cleanup()?;
            self.hal.base().callback().on_client_finished(Some(monitor), true)?;
        }
        Ok(())
    }
    fn template_cleanup(&self) -> Result<(), CallbackFailure> {
        // Original live list is not erased before any removal/log can fail.
        let mut index = 0;
        loop {
            let entry = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .enrolled.get(index).cloned();
            let Some(entry) = entry else { break; };
            let mut text = units(&format!("doTemplateCleanup(): Removing dangling template from framework: {} ",
                entry.biometric_id()));
            text.extend(entry.name().map_or_else(|| units("null"), |name| name.to_vec()));
            log_units(6, "Biometrics/InternalEnumerateClient", &text)?;
            self.utils.remove(self.hal.base().context(), self.hal.base().user(), entry.biometric_id())?;
            self.hal.base().logger().unknown_enrollment_in_framework()?;
            index += 1;
        }
        let old = std::mem::take(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enrolled);
        drop(old);
        Ok(())
    }
}

/// Original RemovalClient inherited state. Selected cleanup creates it with a
/// genuinely null listener; external removal/listener consumers are not folded here.
pub struct RemovalState<I: Identifier, T: Send + Sync + 'static> {
    hal: HalClientState<T>, utils: Arc<dyn BiometricUtils<I>>,
    authenticator_ids: AuthenticatorIds, had_enrollments: bool,
}
impl<I: Identifier + 'static, T: Send + Sync + 'static> RemovalState<I, T> {
    /// The original enrollment snapshot occurs after the inherited constructor.
    pub fn new(hal: HalClientState<T>, utils: Arc<dyn BiometricUtils<I>>, ids: AuthenticatorIds)
        -> Result<Self, CallbackFailure> {
        let had_enrollments = !utils.biometrics(hal.base().context(), hal.base().user())?.is_empty();
        Ok(Self { hal, utils, authenticator_ids: ids, had_enrollments })
    }
    /// Same lazy supplier and inherited callback.
    pub fn hal(&self) -> &HalClientState<T> { &self.hal }
    /// Original RemovalConsumer with the actual null cleanup listener.
    pub fn on_removed(&self, monitor: &dyn BaseClientMonitor, identifier: Option<Arc<I>>,
        remaining: i32) -> Result<(), CallbackFailure> {
        let Some(identifier) = identifier else {
            message(6, "Biometrics/RemovalClient", "identifier was null, skipping onRemove()")?;
            message(6, "Biometrics/RemovalClient", "Error, listener was null, not sending onError callback")?;
            return self.hal.base().callback().on_client_finished(Some(monitor), false);
        };
        message(3, "Biometrics/RemovalClient", &format!("onRemoved: {} remaining: {remaining}", identifier.biometric_id()))?;
        self.utils.remove(self.hal.base().context(), self.hal.base().user(), identifier.biometric_id())?;
        if remaining == 0 {
            if !self.has_enrollments()? {
                message(3, "Biometrics/RemovalClient", &format!("Last biometric removed for user: {}", self.hal.base().user()))?;
                self.authenticator_ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(self.hal.base().user(), 0);
            }
            self.hal.base().callback().on_client_finished(Some(monitor), true)?;
        }
        Ok(())
    }
    /// Original EnrollmentModifier re-queries the persisted owner.
    pub fn has_enrollment_state_changed(&self) -> Result<bool, CallbackFailure> {
        Ok(self.has_enrollments()? != self.had_enrollments)
    }
    /// Original hasEnrollments.
    pub fn has_enrollments(&self) -> Result<bool, CallbackFailure> {
        Ok(!self.utils.biometrics(self.hal.base().context(), self.hal.base().user())?.is_empty())
    }
}

/// Original abstract InternalEnumerateClient calls, on the same concrete subtask.
pub trait InternalEnumeration<I: Identifier>: Send + Sync {
    /// Same concrete monitor argument.
    fn base_view(&self) -> &dyn BaseClientMonitor;
    /// Original start override.
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure>;
    /// Original result delivery.
    fn on_enumeration_result(&self, identifier: Option<Arc<I>>, remaining: i32) -> Result<(), CallbackFailure>;
    /// Original retained identifier list.
    fn unknown(&self) -> Vec<Arc<I>>;
}
/// Original abstract RemovalClient calls, not another scheduler/registration.
pub trait InternalRemoval<I: Identifier>: Send + Sync {
    /// Same concrete monitor argument.
    fn base_view(&self) -> &dyn BaseClientMonitor;
    /// Original start override.
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure>;
    /// Original RemovalConsumer.
    fn on_removed(&self, identifier: Option<Arc<I>>, remaining: i32) -> Result<(), CallbackFailure>;
}
enum CurrentTask<I: Identifier> {
    Enumeration(Arc<dyn InternalEnumeration<I>>), Removal(Arc<dyn InternalRemoval<I>>),
}
impl<I: Identifier> Clone for CurrentTask<I> {
    fn clone(&self) -> Self { match self { Self::Enumeration(value) => Self::Enumeration(Arc::clone(value)),
        Self::Removal(value) => Self::Removal(Arc::clone(value)) } }
}
impl<I: Identifier> CurrentTask<I> {
    fn monitor(&self) -> &dyn BaseClientMonitor { match self { Self::Enumeration(value) => value.base_view(),
        Self::Removal(value) => value.base_view() } }
}
struct UserTemplate<I> { identifier: Arc<I>, user: i32 }
struct CleanupFields<I: Identifier> { current: Option<CurrentTask<I>>, unknown: Vec<UserTemplate<I>> }

/// Original InternalCleanupClient abstract methods on the actual modality monitor.
pub trait CleanupMonitor<I: Identifier>: CleanupCompletion {
    /// Same inherited cleanup state.
    fn state(&self) -> &InternalCleanupState<I>;
    /// Same concrete monitor identity for ClientMonitorCallback.
    fn base_view(&self) -> &dyn BaseClientMonitor;
    /// Original abstract getEnumerateClient; subclass applies swapAction here.
    fn enumerate_client(&self, enrolled: Vec<Arc<I>>) -> Result<Arc<dyn InternalEnumeration<I>>, CallbackFailure>;
    /// Original abstract getRemovalClient, called after unknown-list removal.
    fn removal_client(&self, id: i32, user: i32, owner: Arc<[u16]>) -> Result<Arc<dyn InternalRemoval<I>>, CallbackFailure>;
    /// Original onAddUnknownTemplate override.
    fn add_unknown(&self, user: i32, identifier: Arc<I>) -> Result<(), CallbackFailure>;
}

/// Original cleanup fields. Inward anonymous callbacks are weak; the actual outer
/// scheduler/HAL callback root owns the monitor while a subtask can call it.
pub struct InternalCleanupState<I: Identifier> {
    utils: Arc<dyn BiometricUtils<I>>, context: Arc<NativeApplicationContext>, user: i32,
    logger: Arc<BiometricLogger>, had_enrollments: bool, favor_hal: AtomicBool,
    fields: Mutex<CleanupFields<I>>,
}
impl<I: Identifier + 'static> InternalCleanupState<I> {
    /// Called only after the original HalClientMonitor constructor completed.
    pub fn new(utils: Arc<dyn BiometricUtils<I>>, context: Arc<NativeApplicationContext>,
        user: i32, logger: Arc<BiometricLogger>) -> Result<Self, CallbackFailure> {
        let had_enrollments = !utils.biometrics(&context, user)?.is_empty();
        Ok(Self { utils, context, user, logger, had_enrollments, favor_hal: AtomicBool::new(false),
            fields: Mutex::new(CleanupFields { current: None, unknown: Vec::new() }) })
    }
    fn current(&self) -> Option<CurrentTask<I>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current.clone()
    }
    fn replace_current(&self, current: CurrentTask<I>) {
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current.replace(current);
        drop(old);
    }
    /// Original start suffix after concrete Base.start. Same live templates are
    /// copied once, and currentTask is committed before its starting log/call.
    pub fn start(&self, owner: Arc<dyn CleanupMonitor<I>>) -> Result<(), CallbackFailure> {
        let enrolled = self.utils.biometrics(&self.context, self.user)?;
        let size = enrolled.len();
        let task = owner.enumerate_client(enrolled)?;
        self.replace_current(CurrentTask::Enumeration(Arc::clone(&task)));
        let mut text = units("Starting enumerate: "); text.extend(task.base_view().java_string());
        text.extend(units(&format!(" enrolledList size:{size}")));
        log_units(3, "Biometrics/InternalCleanupClient", &text)?;
        task.start(Arc::new(EnumerationFinished { owner: Arc::downgrade(&owner) }))
    }
    /// Original onEnumerationResult tests the actual current task before delivery.
    pub fn on_enumeration_result(&self, identifier: Option<Arc<I>>, remaining: i32) -> Result<(), CallbackFailure> {
        match self.current() {
            Some(CurrentTask::Enumeration(task)) => {
                message(3, "Biometrics/InternalCleanupClient", &format!("onEnumerated, remaining: {remaining}"))?;
                task.on_enumeration_result(identifier, remaining)
            }
            other => self.wrong_task("onEnumerationResult received during client: ", other),
        }
    }
    /// Original onRemoved tests the same currentTask before forwarding.
    pub fn on_removed(&self, identifier: Option<Arc<I>>, remaining: i32) -> Result<(), CallbackFailure> {
        match self.current() {
            Some(CurrentTask::Removal(task)) => task.on_removed(identifier, remaining),
            other => self.wrong_task("onRemoved received during client: ", other),
        }
    }
    fn wrong_task(&self, prefix: &str, task: Option<CurrentTask<I>>) -> Result<(), CallbackFailure> {
        let task = task.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        message(6, "Biometrics/InternalCleanupClient", &format!("{prefix}{}", task.monitor().simple_class_name()))
    }
    fn finish_enumeration(&self, owner: Arc<dyn CleanupMonitor<I>>, client: Option<&dyn BaseClientMonitor>,
        success: bool) -> Result<(), CallbackFailure> {
        let task = self.current().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let CurrentTask::Enumeration(task) = task else { return Err(boundary("InternalCleanup current task is not InternalEnumerateClient")); };
        let unknown = task.unknown();
        finish_log("Enumerate", client, success)?;
        if !unknown.is_empty() { message(5, "Biometrics/InternalCleanupClient",
            &format!("Adding {} templates for deletion", unknown.len()))?; }
        for identifier in unknown {
            let user = self.current().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.monitor().target_user_id();
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unknown.push(UserTemplate { identifier, user });
        }
        if self.empty() { return completion(&*owner, success); }
        if self.favor_hal.load(Ordering::Relaxed)
            && native_framework::native_build_time_owner::is_debuggable()? {
            let result = (|| {
                let mut index = 0;
                loop {
                    let entry = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .unknown.get(index).map(|entry| (entry.user, Arc::clone(&entry.identifier)));
                    let Some((user, identifier)) = entry else { break; };
                    message(4, "Biometrics/InternalCleanupClient", &format!("Adding unknown HAL template: {}", identifier.biometric_id()))?;
                    owner.add_unknown(user, identifier)?;
                    index += 1;
                }
                Ok(())
            })();
            // Original finally: completion failure supersedes the primary error.
            completion(&*owner, success)?;
            result
        } else { self.start_unknown_cleanup(owner) }
    }
    fn start_unknown_cleanup(&self, owner: Arc<dyn CleanupMonitor<I>>) -> Result<(), CallbackFailure> {
        let size = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unknown.len();
        message(3, "Biometrics/InternalCleanupClient", &format!("startCleanupUnknownHalTemplates, size: {size}"))?;
        let entry = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unknown.remove(0);
        let package = self.context.package_name();
        let task = owner.removal_client(entry.identifier.biometric_id(), entry.user, units(&package).into())?;
        self.replace_current(CurrentTask::Removal(Arc::clone(&task)));
        self.logger.unknown_enrollment_in_hal()?;
        task.start(Arc::new(RemovalFinished { owner: Arc::downgrade(&owner) }))
    }
    fn empty(&self) -> bool { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unknown.is_empty() }
    /// Original explicit test/debug setter; startup uses the false constructor value.
    pub fn set_favor_hal_enrollments(&self) { self.favor_hal.store(true, Ordering::Relaxed); }
    /// Original enrollment-state query is not derived from a completed HAL callback.
    pub fn has_enrollments(&self) -> Result<bool, CallbackFailure> {
        Ok(!self.utils.biometrics(&self.context, self.user)?.is_empty())
    }
    /// Original before/after comparison.
    pub fn has_enrollment_state_changed(&self) -> Result<bool, CallbackFailure> { Ok(self.has_enrollments()? != self.had_enrollments) }
}
// Parent completion belongs to the concrete monitor. Its Base callback accessor
// is supplied below rather than guessing/casting another owner's prefix layout.
/// Original inherited callback accessor on InternalCleanupClient.
pub trait CleanupCompletion: Send + Sync {
    /// Same monitor's currently stored lifecycle callback.
    fn lifecycle_callback(&self) -> Arc<dyn ClientMonitorCallback>;
}
fn completion<I: Identifier>(owner: &dyn CleanupMonitor<I>, success: bool) -> Result<(), CallbackFailure> {
    owner.lifecycle_callback().on_client_finished(Some(owner.base_view()), success)
}
struct EnumerationFinished<I: Identifier> { owner: Weak<dyn CleanupMonitor<I>> }
impl<I: Identifier + 'static> ClientMonitorCallback for EnumerationFinished<I> {
    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, success: bool) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| boundary("InternalCleanup enumerate callback has no live enclosing monitor"))?;
        owner.state().finish_enumeration(Arc::clone(&owner), client, success)
    }
}
struct RemovalFinished<I: Identifier> { owner: Weak<dyn CleanupMonitor<I>> }
impl<I: Identifier + 'static> ClientMonitorCallback for RemovalFinished<I> {
    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, success: bool) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| boundary("InternalCleanup remove callback has no live enclosing monitor"))?;
        finish_log("Remove", client, success)?;
        if owner.state().empty() { completion(&*owner, success) }
        else { owner.state().start_unknown_cleanup(Arc::clone(&owner)) }
    }
}
fn finish_log(kind: &str, client: Option<&dyn BaseClientMonitor>, success: bool) -> Result<(), CallbackFailure> {
    let mut text = units(&format!("{kind} onClientFinished: "));
    text.extend(client.map_or_else(|| units("null"), BaseClientMonitor::java_string));
    text.extend(units(&format!(", success: {success}")));
    log_units(3, "Biometrics/InternalCleanupClient", &text)
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn message(priority: i32, tag: &str, text: &str) -> Result<(), CallbackFailure> { log_units(priority, tag, &units(text)) }
fn log_units(priority: i32, tag: &str, text: &[u16]) -> Result<(), CallbackFailure> {
    let tag = units(tag);
    match priority {
        2 => log::verbose_nullable(log::SYSTEM, Some(&tag), Some(text)),
        3 => log::debug_nullable(log::SYSTEM, Some(&tag), Some(text)),
        4 => log::info_nullable(log::SYSTEM, Some(&tag), Some(text)),
        5 => log::warning_nullable(log::SYSTEM, Some(&tag), Some(text)),
        6 => log::error_nullable(log::SYSTEM, Some(&tag), Some(text)),
        _ => unreachable!("original template client log priority"),
    }.map(|_| ())
}
fn boundary(value: &str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, value.to_owned())) }
