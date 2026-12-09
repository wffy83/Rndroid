// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shared PluginManagerImpl/PluginActionManager selected production path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod plugin_prefs;
use crate::{lock, Executor, Unpaired};
use crate::uncaught_exception_pre_handler_manager::{ExceptionHandler, UncaughtExceptionPreHandlerManager};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_array_set_sdk::StringArraySet;
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult, Context, Intent, IntentFilter,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NotificationManager, PackageManager,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}}};

/// Original listener identity/strong field. Instance callbacks are not reached
/// before production/privileged filtering; they are not VM-loading substitutes.
pub trait PluginListener: Send + Sync {
    /// Original listener identity and signed Java object hash.
    fn listener_key(&self) -> Result<PluginListenerKey, CallbackFailure>;

    /// Real queued work has its own outward captures, independent of map removal.
    fn outward_reference(&self) -> Result<Option<SharedReference>, CallbackFailure> { Ok(None) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListenerIdentity {
    Header(usize),
    Overlay(usize),
    CustomWidget(usize),
}

/// The original identity of one listener while its owner is retained.
#[derive(Clone, Copy)]
pub struct PluginListenerKey {
    identity: ListenerIdentity,
    hash: i32,
}

impl PluginListenerKey {
    /// The actual FloatingHeaderView allocation.
    pub fn header(identity: usize, hash: i32) -> Self {
        Self { identity: ListenerIdentity::Header(identity), hash }
    }

    /// The actual Launcher allocation.
    pub fn overlay(identity: usize, hash: i32) -> Self {
        Self { identity: ListenerIdentity::Overlay(identity), hash }
    }

    /// The actual CustomWidgetManager allocation.
    pub fn custom_widget(identity: usize, hash: i32) -> Self {
        Self { identity: ListenerIdentity::CustomWidget(identity), hash }
    }
}

/// Original caller-supplied PluginEnabler retained by each action manager.
pub trait PluginEnabler: Send + Sync {}
trait PluginInstance: Send + Sync {
    fn package(&self) -> Vec<u16>;
    fn disconnected(&self) -> Result<(), CallbackFailure>;
}

/// Original PluginActionManager factory and its same constructor dependencies.
pub struct ActionManagerFactory {
    context: InwardApplicationContext,
    pm: Option<PackageManager>,
    main: Arc<dyn Executor>,
    background: Arc<dyn Executor>,
    notification: Option<NotificationManager>,
    enabler: Arc<dyn PluginEnabler>,
    privileged: Vec<Vec<u16>>,
}
impl ActionManagerFactory {
    /// Retains the actual Context, managers, executors and privileged-package list.
    pub fn new(context: InwardApplicationContext, pm: Option<PackageManager>,
        main: Arc<dyn Executor>, background: Arc<dyn Executor>, notification: Option<NotificationManager>,
        enabler: Arc<dyn PluginEnabler>, privileged: Vec<Vec<u16>>) -> Self {
        Self { context, pm, main, background, notification, enabler, privileged }
    }
    fn create(&self, action: &[u16], listener: Arc<dyn PluginListener>, allow_multiple: bool,
        debuggable: bool) -> Result<Arc<PluginActionManager>,CallbackFailure> {
        let privileged=StringArraySet::from_collection(None)?;
        for value in &self.privileged{privileged.add(Some(value))?;}
        Ok(Arc::new(PluginActionManager { context: self.context.clone(), pm: self.pm.clone(),
            main: self.main.clone(), background: self.background.clone(), action: action.to_vec(),
            _listener: listener, allow_multiple, debuggable, _notification: self.notification.clone(),
            _enabler: self.enabler.clone(), privileged, instances: Mutex::new(Vec::new()) }))
    }
}
struct PluginActionManager {
    context: InwardApplicationContext,
    pm: Option<PackageManager>,
    main: Arc<dyn Executor>,
    background: Arc<dyn Executor>,
    action: Vec<u16>,
    _listener: Arc<dyn PluginListener>,
    allow_multiple: bool,
    debuggable: bool,
    _notification: Option<NotificationManager>,
    _enabler: Arc<dyn PluginEnabler>,
    privileged: StringArraySet,
    instances: Mutex<Vec<Arc<dyn PluginInstance>>>,
}
impl PluginActionManager {
    fn enqueue(self: &Arc<Self>, body: impl Fn(&Self) -> Result<(), CallbackFailure> + Send + Sync + 'static)
        -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let source = application.shared_application_reference();
        // The queued Runnable owns both the manager and its listener's actual
        // outward UI capture, even if detach removes the original map entry.
        let capture = (self.clone(), self._listener.outward_reference()?);
        self.background.execute(Arc::new(move || {
            let capture = &capture;
            body(&capture.0)
        }), &source)
    }
    fn load_all(self: &Arc<Self>) -> Result<(), CallbackFailure> { self.enqueue(Self::query_all) }
    fn destroy(&self) -> Result<(), CallbackFailure> {
        let snapshot = lock(&self.instances).clone();
        for instance in snapshot { self.disconnect(instance)?; }
        Ok(())
    }
    fn disconnect(&self, instance: Arc<dyn PluginInstance>) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        self.main.execute(Arc::new(move || instance.disconnected()), &application.shared_application_reference())
    }
    fn query_all(&self) -> Result<(), CallbackFailure> {
        let mut index = lock(&self.instances).len();
        while index != 0 {
            index -= 1;
            let instance = lock(&self.instances)[index].clone();
            self.disconnect(instance)?;
        }
        let retired = std::mem::take(&mut *lock(&self.instances));
        drop(retired);
        self.query_plugins(None)
    }
    fn remove_package(&self, package: &[u16]) -> Result<(), CallbackFailure> {
        let mut index = lock(&self.instances).len();
        while index != 0 {
            index -= 1;
            let instance = lock(&self.instances)[index].clone();
            if instance.package() == package {
                self.disconnect(instance)?;
                let retired = lock(&self.instances).remove(index);
                drop(retired);
            }
        }
        Ok(())
    }
    fn reload_package(self: &Arc<Self>, package: Vec<u16>) -> Result<(), CallbackFailure> {
        self.enqueue(move |owner| {
            owner.remove_package(&package)?;
            if owner.allow_multiple || lock(&owner.instances).is_empty() { owner.query_plugins(Some(&package))?; }
            Ok(())
        })
    }
    fn package_removed(self: &Arc<Self>, package: Vec<u16>) -> Result<(), CallbackFailure> {
        self.enqueue(move |owner| owner.remove_package(&package))
    }
    fn query_plugins(&self, package: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let intent = native_intent_sdk::Intent::new_action(Some(&self.action))?;
        if let Some(package) = package { intent.set_package(Some(package))?; }
        let result = self.pm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .query_intent_services(Some(&intent), 0)?;
        if result.len() > 1 && !self.allow_multiple {
            let mut text = units("Multiple plugins found for "); text.extend_from_slice(&self.action);
            warning("PluginActionManager", &text)?;
            return Ok(());
        }
        for info in result {
            let package = info.service_package_name()?;
            let class = info.service_name()?;
            let component = native_component_name_sdk::ComponentName::new(Some(&package), Some(&class))?;
            let privileged = self.is_privileged(&component)?;
            if !self.debuggable && !privileged {
                let mut text = units("Plugin cannot be loaded on production build: ");
                text.extend(component.diagnostic_text()?);
                warning("PluginActionManager", &text)?;
                // This is the ORIGINAL release selection, after the real PM
                // query and warning. No PluginInstance is created/published.
                continue;
            }
            return Err(CallbackFailure::new(Unpaired("debug/privileged plugin instance loading is outside the selected production constructor")));
        }
        Ok(())
    }
    fn is_privileged(&self,component:&native_component_name_sdk::ComponentName)->Result<bool,CallbackFailure>{
        let iterator=self.privileged.as_collection().iterator()?;
        while iterator.has_next()? {
            let value=iterator.next()?;
            let value=value.as_deref();
            match native_component_name_sdk::ComponentName::unflatten(value)? {
                Some(expected)=>{
                    if expected.package_name()?==component.package_name()?
                        && expected.class_name()?==component.class_name()?{return Ok(true);}
                }
                None=>if value==Some(component.package_name()?.as_slice()){return Ok(true);},
            }
        }
        Ok(false)
    }
}
struct ManagerEntry {
    key: PluginListenerKey,
    // Equal-key replacement retains the original key owner and replaces the value.
    _listener: Arc<dyn PluginListener>,
    manager: Arc<PluginActionManager>,
}

fn entry_index(entries: &[ManagerEntry], key: PluginListenerKey) -> Result<usize, usize> {
    let first = entries.partition_point(|entry| entry.key.hash < key.hash);
    let end = entries.partition_point(|entry| entry.key.hash <= key.hash);
    entries[first..end].iter().position(|entry| entry.key.identity == key.identity)
        .map(|position| first + position).ok_or(end)
}

/// Original PluginManagerImpl, retaining its own maps, receiver and factory state.
pub struct PluginManager {
    context: InwardApplicationContext,
    factory: ActionManagerFactory,
    debuggable: bool,
    prefs: plugin_prefs::PluginPrefs,
    monitor: Monitor,
    managers: Mutex<Vec<ManagerEntry>>,
    _privileged:StringArraySet,
    listening: AtomicBool,
    receiver: NativeBroadcastReceiverObject,
}
impl PluginManager {
    /// Constructs this manager, binds its receiver source, then registers the
    /// original anonymous pre-handler with the same Application source.
    pub fn new(context: InwardApplicationContext, factory: ActionManagerFactory, debuggable: bool,
        pre_handlers: &UncaughtExceptionPreHandlerManager, prefs: plugin_prefs::PluginPrefs)
        -> Result<Arc<Self>, CallbackFailure> {
        let privileged=StringArraySet::from_collection(None)?;
        for value in &factory.privileged{privileged.add(Some(value))?;}
        let this = Arc::new_cyclic(|owner| Self { context: context.clone(), factory, debuggable, prefs,
            monitor: Monitor::new(), managers: Mutex::new(Vec::new()), _privileged:privileged,listening: AtomicBool::new(false),
            receiver: NativeBroadcastReceiverObject::new_with_source("com.android.systemui.shared.plugins.PluginManagerImpl",
                Box::new(PluginReceiver(owner.clone())), Some(context.source_binding().reference())) });
        this.receiver.bind_source_binding(context.source_binding())?;
        let application = context.rooted()?;
        // The original anonymous handler captures this SAME manager strongly.
        // The manager does not store pre_handlers, so there is no reverse ring.
        pre_handlers.register_handler(Arc::new(PluginExceptionHandler(this.clone())),
            &application.application_reference())?;
        Ok(this)
    }
    /// Records the action, creates/loads its manager, publishes the same listener
    /// map entry, then starts the original broadcast registrations.
    pub fn add_listener(&self, action: &[u16], listener: Arc<dyn PluginListener>, allow_multiple: bool)
        -> Result<(), CallbackFailure> {
        self.prefs.add_action(action)?;
        let manager = self.factory.create(action, listener.clone(), allow_multiple, self.debuggable)?;
        manager.load_all()?;
        let retired = {
            let _monitor = self.monitor.enter();
            let key = listener.listener_key()?;
            let mut entries = lock(&self.managers);
            match entry_index(&entries, key) {
                Ok(index) => Some(std::mem::replace(&mut entries[index].manager, manager)),
                Err(index) => {
                    entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    entries.insert(index, ManagerEntry { key, _listener: listener, manager });
                    None
                },
            }
        };
        drop(retired); // original replacement does not destroy the old manager
        self.start_listening()
    }
    /// Removes the same canonical listener entry and destroys its actual manager;
    /// broadcast listeners stop only after the original map becomes empty.
    pub fn remove_listener(&self, listener: &Arc<dyn PluginListener>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let key = listener.listener_key()?;
        if entry_index(&lock(&self.managers), key).is_err() { return Ok(()); }
        let key = listener.listener_key()?;
        let retired = {
            let mut entries = lock(&self.managers);
            let index = entry_index(&entries, key)
                .map_err(|_| native_throwable_sdk::null_pointer_failure())?;
            entries.remove(index)
        };
        let ManagerEntry { _listener: key_owner, manager, .. } = retired;
        drop(key_owner);
        manager.destroy()?;
        let empty = lock(&self.managers).is_empty();
        if empty { self.stop_listening()?; }
        drop(manager);
        Ok(())
    }
    fn start_listening(&self) -> Result<(), CallbackFailure> {
        if self.listening.load(Ordering::Relaxed) { return Ok(()); }
        self.listening.store(true, Ordering::Relaxed);
        let application = self.context.rooted()?;
        let context = Context::from_borrowed(application.as_abi());
        let mut filter = IntentFilter::default();
        for action in ["android.intent.action.PACKAGE_ADDED", "android.intent.action.PACKAGE_CHANGED",
            "android.intent.action.PACKAGE_REPLACED", "android.intent.action.PACKAGE_REMOVED"] { filter.add_action(action); }
        filter.add_data_scheme("package");
        context.register_receiver(&self.receiver, ReceiverRegistrationSpec { filter: filter.clone(),
            flags: 0, required_permission: None }, None).map_err(native_context_sdk::Error::into_callback_failure)?;
        filter.add_action("com.android.systemui.action.PLUGIN_CHANGED");
        filter.add_action("com.android.systemui.action.DISABLE_PLUGIN");
        filter.add_data_scheme("package");
        context.register_receiver(&self.receiver, ReceiverRegistrationSpec { filter,
            flags: 2, required_permission: Some("com.android.systemui.permission.PLUGIN".to_owned()) }, None)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let mut filter = IntentFilter::default(); filter.add_action("android.intent.action.USER_UNLOCKED");
        context.register_receiver(&self.receiver, ReceiverRegistrationSpec { filter,
            flags: 0, required_permission: None }, None).map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(())
    }
    fn stop_listening(&self) -> Result<(), CallbackFailure> {
        if !self.listening.load(Ordering::Relaxed) { return Ok(()); }
        self.listening.store(false, Ordering::Relaxed);
        let application = self.context.rooted()?;
        Context::from_borrowed(application.as_abi()).unregister_receiver(&self.receiver)
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    fn on_receive(&self, intent: &Intent) -> Result<(), CallbackFailure> {
        if intent.action.as_deref() == Some("android.intent.action.USER_UNLOCKED") {
            let _monitor = self.monitor.enter();
            let count = lock(&self.managers).len();
            for index in 0..count { self.manager_at(index)?.load_all()?; }
        } else if intent.action.as_deref() == Some("com.android.systemui.action.DISABLE_PLUGIN") {
            return Err(CallbackFailure::new(Unpaired("explicit plugin disable notification is not a selected constructor sender")));
        } else {
            // Actual package broadcasts supply their package-name URI. The
            // selected package grammar has no percent escapes; arbitrary Uri
            // and explicit component mutation remain an unpaired branch.
            let package = intent.data.scheme_specific_part.as_deref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let package = units(package);
            let component = native_component_name_sdk::ComponentName::unflatten(Some(&package))?;
            if intent.action.as_deref() == Some("android.intent.action.PACKAGE_REPLACED") && component.is_some() {
                return Err(CallbackFailure::new(Unpaired("explicit component plugin re-enable is not selected by package broadcasts")));
            }
            let _monitor = self.monitor.enter();
            let reload = matches!(intent.action.as_deref(), Some("android.intent.action.PACKAGE_ADDED") |
                Some("android.intent.action.PACKAGE_CHANGED") | Some("android.intent.action.PACKAGE_REPLACED"));
            let count = lock(&self.managers).len();
            for index in 0..count {
                let manager = self.manager_at(index)?;
                if reload { manager.reload_package(package.clone())?; } else { manager.package_removed(package.clone())?; }
            }
        }
        Ok(())
    }
    fn manager_at(&self, index: usize) -> Result<Arc<PluginActionManager>, CallbackFailure> {
        lock(&self.managers).get(index).map(|entry| entry.manager.clone())
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))
    }
}
struct PluginReceiver(Weak<PluginManager>);
impl NativeBroadcastReceiver for PluginReceiver {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(Unpaired("original Plugin receiver owner is retired")))?;
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain_manager, release_manager) }))
    }
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _: &mut BroadcastPendingResult, _: &Reference) -> Result<(), ReceiverCallbackError> {
        self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Original(CallbackFailure::new(
            Unpaired("published receiver source no longer roots its original manager"))))?
            .on_receive(&delivery.intent).map_err(ReceiverCallbackError::Original)
    }
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn retain_manager(data: *const c_void) { Arc::increment_strong_count(data.cast::<PluginManager>()); }
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn release_manager(data: *const c_void) { drop(Arc::from_raw(data.cast::<PluginManager>())); }
struct PluginExceptionHandler(Arc<PluginManager>);
impl ExceptionHandler for PluginExceptionHandler {
    fn uncaught_exception(&self, _: Option<&native_thread_client::Thread>, _: &native_thread_client::UncaughtFailure)
        -> Result<(), CallbackFailure> {
        if native_system_properties_read_sdk::get_boolean("plugin.debugging", false)? { return Ok(()); }
        // Registration/constructor does not invoke the handler. A real crash
        // must preserve getStackTrace/getCause even with no active instances;
        // never replace that positive path by a fabricated empty stack.
        Err(CallbackFailure::new(Unpaired("Plugin crash stack inspection requires the original Throwable stack-element API")))
    }
}
fn units(text: &str) -> Vec<u16> { text.to_utf16_vec() }
fn warning(tag: &str, text: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::warning_nullable(native_log_output::MAIN, Some(&units(tag)), Some(text)).map(|_| ())
}
