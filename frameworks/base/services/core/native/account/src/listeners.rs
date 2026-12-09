// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccountManager's two original listener maps and postToHandler, not an AMS callback Binder.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock, Account, AccountManager};
use native_application_abi::Reference;
use native_core_oj::native_integer_hash_map::{HashMap, Key};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use std::{
    cmp::Ordering,
    sync::Arc,
};

/// Original listener object. Identity/hash are constructor metadata of the selected
/// anonymous consumer (which inherits Object equality), never a callback-address key.
pub trait AccountsUpdateListener: Send + Sync {
    fn identity(&self) -> usize;
    fn identity_hash_code(&self) -> i32;
    fn on_accounts_updated(
        &self,
        accounts: &[Arc<crate::native_account_framework_values::AccountObject>],
    ) -> Result<(), CallbackFailure>;
}

/// Inward fields of the actual constructor Context. The cached manager must not
/// store an outward Context/cache root; each real queue publication acquires one.
pub trait AccountListenerContext: Send + Sync {
    fn user_id(&self) -> u32;
    fn op_package_name(&self) -> Result<String, CallbackFailure>;
    fn queue_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure>;
}

/// Same Runtime-allocated mAccountsChangedBroadcastReceiver. Its resident body
/// points inward to this manager; actual LoadedApk/Args publish an outward Context.
pub trait AccountsChangedReceiver: Send + Sync {
    /// Context is an actual ContextImpl-issued native_reference, kept live until return.
    fn register(&self, context: &Reference) -> Result<(), CallbackFailure>;
    fn unregister(&self, context: &Reference) -> Result<(), CallbackFailure>;
}

#[derive(Clone, Copy)]
struct ListenerKey {
    identity: usize,
    hash: i32,
}
impl PartialEq for ListenerKey {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}
impl Eq for ListenerKey {}
impl Key for ListenerKey {
    fn class_hash(&self) -> i32 {
        self.hash
    }
    // Native allocation identity replaces Object's VM-only identity tie break;
    // the actual callback subclass has no Comparable or equals override.
    fn compare(&self, other: &Self) -> Ordering {
        self.identity.cmp(&other.identity)
    }
    fn comparable_order(&self,_:&Self)->Option<Ordering>{None}
}
fn key(listener: &dyn AccountsUpdateListener) -> ListenerKey {
    ListenerKey {
        identity: listener.identity(),
        hash: listener.identity_hash_code(),
    }
}
#[derive(Clone, Eq, PartialEq)]
struct TypeKey(Option<String>);
impl Key for TypeKey {
    fn class_hash(&self) -> i32 {
        self.0.as_deref().map_or(0, Key::class_hash)
    }
    fn compare(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Key::compare(a, b),
            _ => self.0.is_some().cmp(&other.0.is_some()),
        }
    }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{if self.0.is_some()&&other.0.is_some(){Some(self.compare(other))}else{None}}
}
type Types = HashMap<TypeKey, ()>;
#[derive(Clone)]
struct Slot {
    listener: Arc<dyn AccountsUpdateListener>,
    handler: Option<Handler>,
}
struct Fields {
    // Slot Clone only retains Listener/Handler Arc fields (including the
    // Handler's resident messenger-cache Arc); Types Clone retains its fields
    // Arc and Types itself stores unit. No foreign retain is called by Clone.
    handlers: HashMap<ListenerKey, Slot>,
    types: HashMap<ListenerKey, Option<Types>>,
}
pub(super) struct Listeners {
    monitor: native_monitor_client::Monitor,
    fields: Fields,
}
impl Listeners {
    pub(super) fn new() -> Self {
        Self {
            monitor: native_monitor_client::Monitor::new(),
            fields: Fields {
                handlers: unsafe { HashMap::new() },
                types: unsafe { HashMap::new() },
            },
        }
    }
}
fn argument(text: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&text.to_utf16_vec()))
}
fn state(text: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&text.to_utf16_vec()))
}
fn oom(_: std::collections::TryReserveError) -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}

impl AccountManager {
    /// Constructor-only publication before the CachedServiceFetcher exposes this manager.
    pub fn set_accounts_changed_receiver(&self, receiver: Arc<dyn AccountsChangedReceiver>) {
        let previous = lock(&self.receiver).replace(receiver);
        assert!(
            previous.is_none(),
            "one original AccountManager receiver allocation"
        );
    }

    /// Same retained service and live Context opPackageName used by original getAccounts().
    pub fn current_accounts(&self) -> Result<Vec<Account>, CallbackFailure> {
        let user = self.listener_context.user_id();
        let package = self.listener_context.op_package_name()?;
        self.get_accounts(user, &package)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }

    /// Same cached Account objects; each original listener post copies only array slots.
    pub fn current_account_objects(
        &self,
    ) -> Result<Arc<Vec<Arc<crate::native_account_framework_values::AccountObject>>>, CallbackFailure>
    {
        let user = self.listener_context.user_id();
        let package = self.listener_context.op_package_name()?;
        self.account_array(user, &package)
            .map(|value| value.objects.clone())
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }

    /// Original add; all map/receiver/service operations stay under the same reentrant
    /// monitor. Extra Rust field loans end before allocation errors, Binder or callbacks.
    pub fn add_on_accounts_updated_listener(
        self: &Arc<Self>,
        listener: Option<Arc<dyn AccountsUpdateListener>>,
        handler: Option<&Handler>,
        update_immediately: bool,
        account_types: Option<&[Option<String>]>,
        context: &Reference,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(|| argument("the listener is null"))?;
        let listener_key = key(listener.as_ref());
        {
            let _monitor = self.listeners.monitor.enter();
            let present = self.listeners.fields
                .handlers
                .get_key(&listener_key)
                .is_some();
            if present {
                return Err(state("this listener is already added"));
            }
            let was_empty = self.listeners.fields.handlers.is_empty();
            let handlers=self.listeners.fields.handlers.clone();
            drop(handlers.put(listener_key,Slot{listener:listener.clone(),handler:handler.cloned()})?);
            // Original HashSet(Arrays.asList(accountTypes)) is built AFTER the
            // first map.put. Failure preserves that first committed table entry.
            let types = account_types
                .map(|values| {
                    let capacity = ((values.len() as f32 / 0.75) as usize + 1).max(16);
                    let types = unsafe { Types::with_capacity(capacity) };
                    for value in values {
                        types.put(TypeKey(value.clone()), ())?;
                    }
                    Ok::<_, CallbackFailure>(types)
                })
                .transpose()?;
            let map=self.listeners.fields.types.clone();
            drop(map.put(listener_key,types)?);
            if was_empty {
                let receiver = lock(&self.receiver).clone();
                receiver
                    .expect("constructor published the same receiver")
                    .register(context)?;
            }
            let package = self.listener_context.op_package_name()?;
            self.register_account_listener(account_types, &package)
                .map_err(native_binder_death::failure::status_to_callback_failure)?;
        }
        if update_immediately {
            let accounts = self.current_account_objects()?;
            self.post_to_handler(handler, listener, &accounts)?;
        }
        Ok(())
    }

    /// Original remove commits both table removals before unregisterReceiver and
    /// service decrement. No Drop/unwind invents an unregister or rolls back a prefix.
    pub fn remove_on_accounts_updated_listener(
        self: &Arc<Self>,
        listener: Option<&dyn AccountsUpdateListener>,
        context: &Reference,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(|| argument("listener is null"))?;
        let listener_key = key(listener);
        let _monitor = self.listeners.monitor.enter();
        let present = self.listeners.fields
            .handlers
            .get_key(&listener_key)
            .is_some();
        if !present {
            crate::native_log_output::error_record(
                crate::native_log_output::MAIN,
                "AccountManager",
                "Listener was not previously added",
            );
            return Ok(());
        }
        let(handler_map,type_map)={let fields=&self.listeners.fields;(fields.handlers.clone(),fields.types.clone())};
        let account_types=type_map.get_key(&listener_key).flatten()
            .map(|types|types.copied_keys().into_iter().map(|kind|kind.0).collect::<Vec<_>>());
        let retired_handler=handler_map.remove_key(&listener_key)?;
        let retired_types=type_map.remove_key(&listener_key)?;
        let empty=handler_map.is_empty();
        drop(retired_handler);
        drop(retired_types);
        if empty {
            let receiver = lock(&self.receiver).clone();
            receiver
                .expect("constructor published the same receiver")
                .unregister(context)?;
        }
        let package = self.listener_context.op_package_name()?;
        self.unregister_account_listener(account_types.as_deref(), &package)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }

    /// Original BroadcastReceiver ignores Intent and gets accounts exactly once,
    /// before taking the listener monitor. Each listener receives a fresh array.
    pub fn accounts_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let accounts = self.current_account_objects()?;
        let _monitor = self.listeners.monitor.enter();
        let handlers=self.listeners.fields.handlers.clone();
        for entry in handlers.iter_entries(){
            let(_,slot)=entry?;
            let(listener,handler)=(slot.listener,slot.handler);
            self.post_to_handler(handler.as_ref(), listener, &accounts)?;
        }
        Ok(())
    }

    fn post_to_handler(
        self: &Arc<Self>,
        handler: Option<&Handler>,
        listener: Arc<dyn AccountsUpdateListener>,
        accounts: &[Arc<crate::native_account_framework_values::AccountObject>],
    ) -> Result<(), CallbackFailure> {
        let mut copied = Vec::new();
        copied.try_reserve_exact(accounts.len()).map_err(oom)?;
        copied.extend_from_slice(accounts);
        let handler = handler.unwrap_or(&self.main_handler);
        let posted = Arc::new(AccountUpdate {
            manager: self.clone(),
            listener,
            accounts: copied,
            _context: self.listener_context.queue_root()?,
        });
        match HandlerExecutor::new(handler).execute_fallible(move || {
            posted
                .run()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignores Handler.post(false)
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Only called by the pre-existing external ActivityThread graph-owner exit,
    /// not Android remove/unregister. Accepted Args/Runnables keep independent roots.
    pub fn release_inward_listener_graph(&self) {
        let _monitor = self.listeners.monitor.enter();
        // The original maps remain the same instances. Clearing also invalidates
        // an accepted live iterator while its own node loans remain independently held.
        self.listeners.fields.handlers.clear();
        self.listeners.fields.types.clear();
    }
}

struct AccountUpdate {
    manager: Arc<AccountManager>,
    listener: Arc<dyn AccountsUpdateListener>,
    accounts: Vec<Arc<crate::native_account_framework_values::AccountObject>>,
    // LAST: queued consumer/foreign destructors complete before its Context/cache root.
    _context: Arc<dyn Send + Sync>,
}
impl AccountUpdate {
    fn run(&self) -> Result<(), CallbackFailure> {
        let key = key(self.listener.as_ref());
        let _monitor = self.manager.listeners.monitor.enter();
        let present = self.manager.listeners.fields
            .handlers
            .get_key(&key)
            .is_some();
        if !present {
            return Ok(());
        }
        let filter = {
            let fields = &self.manager.listeners.fields;
            fields
                .types
                .get_key(&key)
                .flatten()
                .map(|types| {
                    self.accounts
                        .iter()
                        .filter(|account| {
                            // Service Account.type is a String; null in the registered Set
                            // never equals this nonnull field, including the empty String.
                            let text = String::from_utf16(account.account_type())
                                .expect("Account service UTF-8 projection");
                            types.get_key(&TypeKey(Some(text))).is_some()
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
        };
        match self
            .listener
            .on_accounts_updated(filter.as_deref().unwrap_or(&self.accounts))
        {
            Err(original)
                if matches!(
                    native_throwable_sdk::catch_membership(&original),
                    Some(native_throwable_sdk::CatchMembership::DatabaseException(
                        1..=17
                    ))
                ) =>
            {
                log_sql_exception(&original)
            }
            result => result,
        }
    }
}

fn log_sql_exception(original: &CallbackFailure) -> Result<(), CallbackFailure> {
    let Some(readout) = native_throwable_sdk::borrowed_readout(original) else {
        return Err(original.clone());
    };
    let tag: Vec<u16> = "AccountManager".to_utf16_vec();
    let message: Vec<u16> = "Can't update accounts".to_utf16_vec();
    let mut written = -1;
    let failure = unsafe {
        crate::native_log_output::native_log_sdk_error_cause(
            tag.as_ptr(),
            tag.len(),
            message.as_ptr(),
            message.len(),
            readout,
            &mut written,
        )
    };
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
