// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LoadedApk.mServices/mUnboundServices, retained with the existing shared LoadedApk fields.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ContextDirectories, ContextServiceCache, NativeApplicationContext, ContextResources};
use binder::SpIBinder;
use native_handler_runtime::Executor;
use native_handler_runtime::Handler;
use crate::native_intent::ComponentName;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex};

/// Android ServiceConnection callbacks. Native component owners retain their own semantics.
pub trait NativeServiceConnectionCallbacks: Send + Sync + 'static {
    /// Constructor-issued identity of the original API object, when this is
    /// a declared SDK facet. Native-only implementations retain their actual
    /// Arc identity. Neither dispatcher nor adapter allocation is an API key.
    fn original_identity(&self) -> Option<usize> { None }
    /// Original Object.toString for this exact ServiceConnection. The APP API
    /// declaration supplies its canonical class/hash override, not an adapter
    /// address, trait vtable or a successful fabricated diagnostic string.
    fn to_string_units(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "ServiceConnection original Object.toString is not paired")))
    }
    /// Retain the callback's original enclosing component for an outward dispatch source.
    /// Resident callbacks may point weakly inward; the Message/Runnable owns this root until
    /// its actual queue retirement, including rejection. Existing strongly-owned callbacks
    /// need no additional root. This does not create a second ServiceConnection identity.
    fn retain_owner_for_dispatch(&self)
        -> Result<Option<Arc<dyn std::any::Any + Send + Sync>>, native_handler_runtime::CallbackFailure> {
        Ok(None)
    }
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder) -> Result<(), String>;
    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String>;
    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String>;
    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String>;
    fn on_service_connected_typed(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.on_service_connected(component, endpoint).map_err(local_callback_failure)
    }
    fn on_service_disconnected_typed(&self, component: &ComponentName)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.on_service_disconnected(component).map_err(local_callback_failure)
    }
    fn on_binding_died_typed(&self, component: &ComponentName)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.on_binding_died(component).map_err(local_callback_failure)
    }
    fn on_null_binding_typed(&self, component: &ComponentName)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.on_null_binding(component).map_err(local_callback_failure)
    }
    /// Same ComponentName allocated by the original Binder unmarshalling and
    /// held by RunConnection/DeathMonitor. SDK callbacks must not republish a
    /// new component object for each invocation. Native value consumers retain
    /// their existing method bodies through this ordinary same-owner facet.
    fn on_service_connected_original(&self, component: &Arc<ComponentName>, endpoint: &SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.on_service_connected_typed(component, endpoint)
    }
    fn on_service_disconnected_original(&self, component: &Arc<ComponentName>)
        -> Result<(), native_handler_runtime::CallbackFailure> { self.on_service_disconnected_typed(component) }
    fn on_binding_died_original(&self, component: &Arc<ComponentName>)
        -> Result<(), native_handler_runtime::CallbackFailure> { self.on_binding_died_typed(component) }
    fn on_null_binding_original(&self, component: &Arc<ComponentName>)
        -> Result<(), native_handler_runtime::CallbackFailure> { self.on_null_binding_typed(component) }
}
fn local_callback_failure(message: String) -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other, message))
}

/// The callback object identity is independent from each Context's IServiceConnection dispatcher.
#[derive(Clone)]
pub struct NativeServiceConnection {
    callbacks: Arc<dyn NativeServiceConnectionCallbacks>,
    identity: ConnectionIdentity,
}

#[derive(Clone, PartialEq, Eq)]
enum ConnectionIdentity { Declared(usize), Resident(usize) }

impl NativeServiceConnection {
    pub fn new(callbacks: Arc<dyn NativeServiceConnectionCallbacks>) -> Self {
        // Read the immutable allocating-object fact before any mServices/data
        // lock. No virtual callback or APP loan occurs during key comparison.
        let identity = callbacks.original_identity().map(ConnectionIdentity::Declared)
            .unwrap_or_else(|| ConnectionIdentity::Resident(Arc::as_ptr(&callbacks).cast::<()>() as usize));
        Self { callbacks, identity }
    }
    pub fn callbacks(&self) -> &Arc<dyn NativeServiceConnectionCallbacks> { &self.callbacks }
}

/// Original nullable Handler/Executor alternatives; matching means object identity.
#[derive(Clone)]
pub enum ServiceDispatcherTarget {
    Handler(Handler),
    Executor(Arc<dyn Executor>),
    Direct,
}

impl ServiceDispatcherTarget {
    pub fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Handler(a), Self::Handler(b)) => a.is_same_handler(b),
            (Self::Executor(a), Self::Executor(b)) => same_object(a, b),
            (Self::Direct, Self::Direct) => true,
            _ => false,
        }
    }
}

/// Framework-internal dispatcher operations; component code never implements this interface.
pub trait LoadedApkServiceDispatcher: Send + Sync {
    fn as_binder(&self) -> SpIBinder;
    fn forget(&self);
    fn report_registration_leak(&self, who: &[u16], what: &str, strict_mode: bool)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

// Retain Context-local fields without a strong backreference to the LoadedApk that owns this
// map. Context/LoadedApk's Java cycle is folded, not copied into a permanent Arc cycle.
struct ContextIdentity {
    services: Arc<ContextServiceCache>,
    _resources: Arc<Mutex<Option<ContextResources>>>,
    _directories: Arc<ReentrantMutex<std::cell::RefCell<ContextDirectories>>>,
}

impl ContextIdentity {
    fn new(context: &NativeApplicationContext) -> Self {
        Self { services: context.services.clone(), _resources: context.system_resources.clone(),
            _directories: context.directories.clone() }
    }
    fn matches(&self, context: &NativeApplicationContext) -> bool {
        Arc::ptr_eq(&self.services, &context.services)
    }
}

struct Binding {
    connection: NativeServiceConnection,
    target: ServiceDispatcherTarget,
    flags: u64,
    dispatcher: Arc<dyn LoadedApkServiceDispatcher>,
    unbind_location: Option<String>,
}

struct ContextBindings { context: ContextIdentity, bindings: Vec<Binding> }

#[derive(Default)]
struct State { services: Vec<ContextBindings>, unbound: Vec<ContextBindings> }

#[derive(Default)]
pub(super) struct LoadedApkServices {
    monitor: ReentrantMutex<()>,
    state: Mutex<State>,
}

impl LoadedApkServices {
    pub(super) fn release_inward_graph(&self) {
        let retired = {
            let _monitor = self.monitor.lock();
            std::mem::take(&mut *super::lock_unpoisoned(&self.state))
        };
        // The same process-owner lifetime cut as mReceivers, not Android
        // unbind/forget, construction rollback or a shortened callback root.
        // Accepted RunConnection dispatchers retain their actual independent
        // callback/component source through queue retirement and release RETURN.
        drop(retired);
    }
    /// LoadedApk.removeContextRegistrations service half, under the same
    /// original mServices monitor. Remove precedes every callback/Binder call;
    /// an error neither rolls that removal back nor clears mUnboundServices.
    pub(super) fn remove_context(&self, context: &NativeApplicationContext,
        mut cleanup: impl FnMut(&Arc<dyn LoadedApkServiceDispatcher>)
            -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.lock();
        let removed = {
            let mut state = super::lock_unpoisoned(&self.state);
            state.services.iter().position(|row| row.context.matches(context))
                .map(|index| state.services.remove(index))
        };
        if let Some(row) = &removed {
            for binding in &row.bindings { cleanup(&binding.dispatcher)?; }
        }
        let unbound = {
            let mut state = super::lock_unpoisoned(&self.state);
            state.unbound.iter().position(|row| row.context.matches(context))
                .map(|index| state.unbound.remove(index))
        };
        // Keep the actual removed array through all callbacks. No storage
        // guard spans code/root retirement; the original monitor is retained.
        drop(unbound); drop(removed); Ok(())
    }
    pub(super) fn remove_empty_context_for_cleanup(&self,
        context: &NativeApplicationContext) -> Result<(), String> {
        let _monitor = self.monitor.lock();
        let mut state = super::lock_unpoisoned(&self.state);
        if state.services.iter().any(|row| row.context.matches(context)
            && !row.bindings.is_empty()) {
            return Err("LoadedApk.removeContextRegistrations service unbind/StrictMode branch is unfinished".into());
        }
        state.services.retain(|row| !row.context.matches(context));
        state.unbound.retain(|row| !row.context.matches(context));
        Ok(())
    }
    pub(super) fn get<F>(&self, context: &NativeApplicationContext, connection: &NativeServiceConnection,
        target: ServiceDispatcherTarget, flags: u64, create: F)
        -> Result<Arc<dyn LoadedApkServiceDispatcher>, String>
    where F: FnOnce() -> Arc<dyn LoadedApkServiceDispatcher> {
        let _monitor = self.monitor.lock();
        {
            let state = super::lock_unpoisoned(&self.state);
            if let Some(binding) = find(&state.services, context, connection) {
                if !binding.target.matches(&target) {
                    return Err("ServiceConnection registered with differing Handler or Executor".to_owned());
                }
                return Ok(binding.dispatcher.clone());
            }
        }
        let dispatcher = create();
        let old = insert(&mut super::lock_unpoisoned(&self.state).services, context,
            Binding { connection: connection.clone(), target, flags, dispatcher: dispatcher.clone(),
                unbind_location: None });
        drop(old);
        Ok(dispatcher)
    }

    pub(super) fn lookup(&self, context: &NativeApplicationContext, connection: &NativeServiceConnection)
        -> Option<Arc<dyn LoadedApkServiceDispatcher>> {
        let _monitor = self.monitor.lock();
        find(&super::lock_unpoisoned(&self.state).services, context, connection)
            .map(|binding| binding.dispatcher.clone())
    }

    pub(super) fn forget(&self, context: &NativeApplicationContext, connection: &NativeServiceConnection)
        -> Result<SpIBinder, String> {
        let _monitor = self.monitor.lock();
        let removed = {
            let mut state = super::lock_unpoisoned(&self.state);
            state.services.iter_mut().find(|row| row.context.matches(context)).and_then(|row|
                row.bindings.iter().position(|binding| same_connection(&binding.connection,
                    connection)).map(|index| row.bindings.remove(index)))
        };
        if let Some(mut binding) = removed {
            binding.dispatcher.forget();
            let endpoint = binding.dispatcher.as_binder();
            let mut state = super::lock_unpoisoned(&self.state);
            let empty = state.services.iter().position(|row| row.context.matches(context)
                && row.bindings.is_empty()).map(|index| state.services.remove(index));
            let old = if binding.flags & 2 != 0 { // Context.BIND_DEBUG_UNBIND
                binding.unbind_location = Some(format!("Originally unbound here:\n{}",
                    std::backtrace::Backtrace::force_capture()));
                insert(&mut state.unbound, context, binding)
            } else { Some(binding) };
            drop(state);
            drop(old);
            drop(empty);
            return Ok(endpoint);
        }
        let state = super::lock_unpoisoned(&self.state);
        if let Some(binding) = find(&state.unbound, context, connection) {
            return Err(format!("Unbinding ServiceConnection that was already unbound; {}",
                binding.unbind_location.as_deref().unwrap_or_default()));
        }
        Err("ServiceConnection not registered".to_owned())
    }

    /// Original API miss expression is evaluated under mServices, not after
    /// releasing that monitor. No data guard spans the actual Object callback.
    pub(super) fn forget_api(&self, context: &NativeApplicationContext, connection: &NativeServiceConnection)
        -> Result<SpIBinder, native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.lock();
        match self.forget(context, connection) {
            Ok(endpoint) => Ok(endpoint),
            Err(_) => {
                let debug_unbound = {
                    let state = super::lock_unpoisoned(&self.state);
                    find(&state.unbound, context, connection).is_some()
                };
                if debug_unbound { return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "ServiceDispatcher original DEBUG_UNBIND Throwable location is unpaired"))); }
                let mut message: Vec<u16> = "Service not registered: ".to_utf16_vec();
                message.extend(connection.callbacks.to_string_units()?);
                Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
            }
        }
    }
}

impl NativeApplicationContext {
    /// Actual ContextImpl API entry, retaining its original mMainThread
    /// projection. No service lookup or alternate registration owner is used.
    /// # Safety
    /// Borrow the original Context/component and any supplied canonical Intent
    /// and connection under their existing owner contracts through return.
    /// Accepted callbacks retain their independent dispatch source/code through
    /// delivery, rejected submission and final foreign release RETURN.
    pub unsafe fn bind_service_sdk(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.receiver_registrar()?.bind_service(self, intent, connection, flags, None)
    }
    /// Explicit-user ContextImpl.bindServiceAsUser on the same LoadedApk and Context.
    /// # Safety
    /// Same canonical connection and Intent as bind_service_sdk; user is the actual
    /// UserHandle identifier. AMS remains the cross-user permission authority.
    pub unsafe fn bind_service_as_user_sdk(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.receiver_registrar()?.bind_service(self, intent, connection, flags, Some(user))
    }
    /// Original same-Context LoadedApk forget followed by AMS unbind.
    /// # Safety
    /// Any supplied connection is the original same-cohort object, borrowed with
    /// this Context/component through forget, IPC and failure return. Its source/code
    /// stays valid through existing dispatcher and accepted-callback retirement.
    pub unsafe fn unbind_service_sdk(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.receiver_registrar()?.unbind_service(self, connection)
    }
    pub fn forget_service_dispatcher_sdk(&self, connection: &NativeServiceConnection)
        -> Result<SpIBinder, native_handler_runtime::CallbackFailure> {
        self.inner.service_bindings.forget_api(self, connection)
    }
    pub fn remove_service_registrations(&self,
        cleanup: impl FnMut(&Arc<dyn LoadedApkServiceDispatcher>)
            -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.inner.service_bindings.remove_context(self, cleanup)
    }
}

fn find<'a>(rows: &'a [ContextBindings], context: &NativeApplicationContext,
    connection: &NativeServiceConnection) -> Option<&'a Binding> {
    rows.iter().find(|row| row.context.matches(context)).and_then(|row| row.bindings.iter()
        .find(|binding| same_connection(&binding.connection, connection)))
}

fn insert(rows: &mut Vec<ContextBindings>, context: &NativeApplicationContext, binding: Binding)
    -> Option<Binding> {
    let index = rows.iter().position(|row| row.context.matches(context)).unwrap_or_else(|| {
        rows.push(ContextBindings { context: ContextIdentity::new(context), bindings: Vec::new() });
        rows.len() - 1
    });
    let values = &mut rows[index].bindings;
    if let Some(index) = values.iter().position(|value|
        same_connection(&value.connection, &binding.connection)) {
        Some(std::mem::replace(&mut values[index], binding))
    } else { values.push(binding); None }
}

// Trait vtables may be duplicated across codegen units; only the callback/executor object is
// the Android identity, never its Native trait metadata.
fn same_object<T: ?Sized>(a: &Arc<T>, b: &Arc<T>) -> bool {
    std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>())
}

fn same_connection(a: &NativeServiceConnection, b: &NativeServiceConnection) -> bool {
    a.identity == b.identity
}
