// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserCache and its process-local user profile maps.
use crate::util::simple_broadcast_receiver::SimpleBroadcastReceiver;
use native_application_abi::{Reference, SourceBinding};
use native_application_client::{ApplicationContext, InwardApplicationContext};
use native_context_sdk::{Context, Intent, UserManager};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_systemui_shared::listener_list::{ListenerError, ListenerList, Traversal};
use native_user_handle_sdk::UserHandle;
use native_view_client::OwnerBackedge;
use std::sync::{Arc, Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;

pub trait OnUserChangeListener: Send + Sync {
    fn run(&self) -> Result<()>;
}
impl<F: Fn() -> Result<()> + Send + Sync> OnUserChangeListener for F { fn run(&self) -> Result<()> { self() } }
pub type UserChangeCommand = Arc<dyn OnUserChangeListener>;
fn identity(command: &UserChangeCommand) -> u64 { Arc::as_ptr(command).cast::<()>() as usize as u64 }
#[derive(Default)]
struct Maps {
    users: Option<std::collections::HashMap<i64, UserHandle>>,
    user_to_serial: Option<Vec<(i32, UserHandle, i64)>>,
}
pub struct UserCache {
    context: once_cell::sync::OnceCell<InwardApplicationContext>,
    manager: Mutex<Option<UserManager>>,
    listeners: ListenerList<dyn OnUserChangeListener>,
    receiver: SimpleBroadcastReceiver,
    monitor: Monitor,
    maps: Mutex<Maps>,
    source: Mutex<Option<OwnerBackedge>>,
}
impl UserCache {
    pub fn new(context: ApplicationContext, source: &SourceBinding) -> Result<Arc<Self>> {
        let inward = context.clone().into_inward(source)?;
        // Original listener ArrayList field precedes SimpleBroadcastReceiver.
        let listeners = ListenerList::default();
        let same = Arc::new_cyclic(|owner| Self {
            context: once_cell::sync::OnceCell::new(), manager: Mutex::new(None), listeners,
            receiver: SimpleBroadcastReceiver::new_with_outward_reference(owner.clone(), Self::on_receive, source, Self::rooted),
            monitor: Monitor::new(), maps: Mutex::new(Maps::default()),
            source: Mutex::new(None),
        });
        same.context.set(inward).unwrap_or_else(|_| unreachable!("original final mContext"));
        *lock(&same.source) = Some(OwnerBackedge::new(&Arc::downgrade(&same)));
        same.receiver.bind_source(source)?;
        let manager = Context::from_borrowed(context.as_abi()).user_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        *lock(&same.manager) = manager; Ok(same)
    }
    fn context(&self) -> &InwardApplicationContext { self.context.get().expect("constructor mContext store") }
    fn manager(&self) -> Result<UserManager> { lock(&self.manager).clone().ok_or_else(native_throwable_sdk::null_pointer_failure) }
    pub fn original_source(&self) -> OwnerBackedge { lock(&self.source).as_ref().expect("source before first escape").clone() }
    fn rooted(&self) -> Result<Reference> { self.original_source().rooted() }
    pub fn add_user_change_listener(self: &Arc<Self>, incoming: Option<UserChangeCommand>) -> Result<Arc<UserChangeRegistration>> {
        let _monitor = self.monitor.enter();
        let result = (|| {
            if self.listeners.is_empty() {
                let application = self.context().rooted()?;
                self.receiver.register(&Context::from(&application), &[
                    "android.intent.action.MANAGED_PROFILE_ADDED", "android.intent.action.MANAGED_PROFILE_REMOVED"])?;
                self.enable_and_reset_cache()?;
            }
            self.listeners.add(incoming.as_ref().map(|command| (identity(command), command.clone())))
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            // Original lambda allocation is AFTER add; a later failure keeps
            // registration, initialized maps and the already-added command.
            UserChangeRegistration::new(self.clone(), incoming)
        })(); result
    }
    fn enable_and_reset_cache(&self) -> Result<()> {
        let _monitor = self.monitor.enter();
        let mut users = std::collections::HashMap::new();
        users.try_reserve(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let retired = lock(&self.maps).users.replace(users);
        drop(retired);
        let retired = lock(&self.maps).user_to_serial.replace(Vec::new());
        drop(retired);
        let manager = self.manager()?;
        for user in manager.user_profile_objects()? {
            let serial = manager.serial_number_for_user(Some(user.identifier()?))
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            {
                let mut maps = lock(&self.maps);
                let users = maps.users.as_mut().expect("forward cache initialized");
                if !users.contains_key(&serial) {
                    users.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                }
                users.insert(serial, user.clone());
            }
            let key = user.hash_code()?;
            let mut maps = lock(&self.maps);
            let reverse = maps.user_to_serial.as_mut().expect("reverse cache initialized");
            match reverse.binary_search_by_key(&key, |(identifier, _, _)| *identifier) {
                Ok(index) => reverse[index].2 = serial,
                Err(index) => {
                    reverse.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    reverse.insert(index, (key, user, serial));
                }
            }
        }
        Ok(())
    }
    fn remove_user_change_listener(&self, incoming: &Option<UserChangeCommand>) -> Result<()> {
        let _monitor = self.monitor.enter();
        let result: Result<()> = (|| {
            self.listeners.remove(incoming.as_ref().map(identity));
            if self.listeners.is_empty() {
                let application = self.context().rooted()?;
                self.receiver.unregister_receiver(&Context::from(&application))?;
                // Unregister failure leaves original map fields unchanged.
                let old = { let mut maps = lock(&self.maps); (maps.users.take(), maps.user_to_serial.take()) }; drop(old);
            } Ok(())
        })(); result
    }
    fn on_receive(&self, _: &Intent) -> Result<()> {
        let result:Result<()> = (|| {
            self.enable_and_reset_cache()?;
            self.listeners.visit(Traversal::FailFastForEach, ListenerError::into_callback_failure,
                |command| command.run())
        })(); result
    }
    pub fn serial_number_for_user(&self, user: i32) -> Result<i64> {
        {
            let _monitor = self.monitor.enter();
            if lock(&self.maps).user_to_serial.is_some() {
                let query = UserHandle::of(user)?;
                return self.cached_serial_number(&query);
            }
        }
        self.manager()?.serial_number_for_user(Some(user)).map_err(native_context_sdk::Error::into_callback_failure)
    }

    /// Looks up the original handle returned by the UserManager, preserving its identity.
    pub fn serial_number_for_user_object(&self, user: &UserHandle) -> Result<i64> {
        {
            let _monitor = self.monitor.enter();
            if lock(&self.maps).user_to_serial.is_some() {
                return self.cached_serial_number(user);
            }
        }
        self.manager()?.serial_number_for_user(Some(user.identifier()?)).map_err(native_context_sdk::Error::into_callback_failure)
    }

    fn cached_serial_number(&self, user: &UserHandle) -> Result<i64> {
        let key = user.hash_code()?;
        let maps = lock(&self.maps);
        let reverse = maps.user_to_serial.as_ref().expect("reverse cache initialized");
        Ok(reverse.binary_search_by_key(&key, |(identifier, _, _)| *identifier)
            .ok().map_or(0, |index| reverse[index].2))
    }

    pub fn user_for_serial_number(&self, serial: i64) -> Result<Option<i32>> {
        {
            let _monitor = self.monitor.enter();
            let cached = lock(&self.maps).users.as_ref().map(|users| users.get(&serial).cloned());
            if let Some(user) = cached {
                return user.map(|user| user.identifier()).transpose();
            }
        }
        self.manager()?.user_for_serial_number(serial).map_err(native_context_sdk::Error::into_callback_failure)
    }

    /// Copies the original UserHandle keys in ascending Android ArrayMap hash order.
    pub fn user_profile_objects(&self) -> Result<Vec<UserHandle>> {
        {
            let _monitor = self.monitor.enter();
            let maps = lock(&self.maps);
            if maps.users.is_some() {
                let reverse = maps.user_to_serial.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut users = Vec::new();
                users.try_reserve_exact(reverse.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                users.extend(reverse.iter().map(|(_, user, _)| user.clone()));
                return Ok(users);
            }
        }
        self.manager()?.user_profile_objects()
    }
    /// Existing APP value-only projection; does not issue replacement UserHandles.
    pub fn user_profiles(&self) -> Result<Vec<i32>> {
        let objects = self.user_profile_objects()?;
        let mut users = Vec::new(); users.try_reserve_exact(objects.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for user in &objects { users.push(user.identifier()?); } Ok(users)
    }
}

/// Original SafeCloseable lambda: it owns the cache and the same command.
pub struct UserChangeRegistration { cache: Arc<UserCache>, command: Option<UserChangeCommand> }
impl UserChangeRegistration {
    fn new(cache: Arc<UserCache>, command: Option<UserChangeCommand>) -> Result<Arc<Self>> {
        Ok(Arc::new(Self { cache, command }))
    }
    pub fn close(&self) -> Result<()> {
        self.cache.remove_user_change_listener(&self.command)
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
