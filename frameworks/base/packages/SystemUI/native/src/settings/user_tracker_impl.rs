// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Actual UserTrackerImpl: its initialized fields, original registrations and
//! asynchronous observer callbacks. It is not a second user authority/cache.
use super::user_tracker::UserTracker;
use crate::{concurrency::executor_impl::{ExecutorImpl, Runnable},
    dump_manager::{Dumpable, DumpManager}};
use native_activity_manager_user_sdk::{UserSwitchObserver, UserSwitchReply};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult, Context, IntentFilter,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
    ReceiverRegistrationSpec, UserManager, UserProfile};
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::{CallbackFailure, Handler, Looper};
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, MutexGuard, Weak, atomic::{AtomicBool, Ordering}};

const TAG: &str = "UserTrackerImpl";
const ACTIONS: [&str; 6] = [
    "android.intent.action.USER_INFO_CHANGED",
    "android.intent.action.MANAGED_PROFILE_AVAILABLE",
    "android.intent.action.MANAGED_PROFILE_UNAVAILABLE",
    "android.intent.action.MANAGED_PROFILE_ADDED",
    "android.intent.action.MANAGED_PROFILE_REMOVED",
    "android.intent.action.MANAGED_PROFILE_UNLOCKED",
];

/// Original UserTracker.Callback defaults. A callback overriding the latch
/// overload owns its countDown; the default decrements only after success.
pub trait Callback: Send + Sync + 'static {
    fn on_user_changing(&self, _user: i32, _context: &Context) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_user_changing_with_latch(&self, user: i32, context: &Context, latch: &Arc<CountDownLatch>)
        -> Result<(), CallbackFailure> {
        self.on_user_changing(user, context)?;
        latch.count_down();
        Ok(())
    }
    fn on_user_changed(&self, _user: i32, _context: &Context) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_profiles_changed(&self, _profiles: &Arc<Vec<UserProfile>>) -> Result<(), CallbackFailure> { Ok(()) }
}
#[derive(Clone)]
struct DataItem { callback: Weak<dyn Callback>, executor: Arc<ExecutorImpl> }
struct Fields {
    user_id: i32,
    user_handle: i32,
    user_context: Context,
    profiles: Arc<Vec<UserProfile>>,
}

pub struct UserTrackerImpl {
    context: InwardApplicationContext,
    user_manager: UserManager,
    activity_manager: binder::SpIBinder,
    // DumpManager strongly owns this Dumpable after registration, so its
    // registrant's reverse edge is weak; no application/code back-root is held.
    dump_manager: Weak<DumpManager>,
    background_handler: Handler,
    initialized: AtomicBool,
    monitor: ReentrantMutex<()>,
    fields: Mutex<Fields>,
    callbacks: Mutex<Vec<DataItem>>,
}
impl Dumpable for UserTrackerImpl {}
impl UserTrackerImpl {
    pub fn new(context: InwardApplicationContext, user_manager: UserManager, activity_manager: binder::SpIBinder,
        dump_manager: &Arc<DumpManager>, background_handler: Handler)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let base = Context::from_borrowed(source.as_abi());
        // Original delegated field initializers read Context.userId/UserHandle
        // before initialize; userProfiles starts as the actual empty list.
        let user = base.registration_user_id();
        Ok(Arc::new(Self { context, user_manager, activity_manager, dump_manager: Arc::downgrade(dump_manager),
            background_handler, initialized: AtomicBool::new(false),
            monitor: ReentrantMutex::new(()),
            fields: Mutex::new(Fields { user_id: user, user_handle: user,
                user_context: base, profiles: Arc::new(Vec::new()) }),
            callbacks: Mutex::new(Vec::new()) }))
    }

    /// Original provider: ActivityManager.getCurrentUser is evaluated BEFORE
    /// UserTrackerImpl construction, then initialize with that actual result.
    pub fn provide(context: InwardApplicationContext, user_manager: UserManager, activity_manager: binder::SpIBinder,
        dump_manager: &Arc<DumpManager>, background_handler: Handler)
        -> Result<Arc<Self>, CallbackFailure> {
        let user = native_activity_manager_user_sdk::current_user_id()?;
        let tracker = Self::new(context, user_manager, activity_manager, dump_manager, background_handler)?;
        tracker.initialize(user)?;
        Ok(tracker)
    }
    pub fn initialize(self: &Arc<Self>, starting_user: i32) -> Result<(), CallbackFailure> {
        if self.initialized.load(Ordering::Relaxed) { return Ok(()); }
        // Commit first, including a later query/registration failure. There is
        // no rollback to a fake uninitialized/successful provider state.
        self.initialized.store(true, Ordering::Relaxed);
        self.set_user_id_internal(starting_user)?;

        let source = self.context.rooted()?;
        let root = source.application_reference();
        let context = Context::from_borrowed(source.as_abi());
        let mut filter = IntentFilter::default();
        filter.actions.extend(ACTIONS.iter().map(|value| (*value).to_owned()));
        let receiver = NativeBroadcastReceiverObject::new_with_source(
            "com.android.systemui.settings.UserTrackerImpl", Box::new(Receiver(self.clone())), Some(&root));
        context.register_receiver_for_all_users(&receiver, ReceiverRegistrationSpec {
            filter, required_permission: None, flags: 0 }, Some(&self.background_handler))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        // Only the actual external Frame Record owns the receiver. Keeping it
        // in UserTracker would add a reverse receiver→Application/code cycle.
        let observer = native_activity_manager_user_sdk::new_user_switch_observer(
            Arc::new(Observer(self.clone())), &root)?;
        native_activity_manager_user_sdk::register_user_switch_observer(&self.activity_manager,
            Some(&observer), Some(TAG))?;
        // The observer is likewise owned by the real UserController registry;
        // a failure leaves the already accepted receiver registration intact.
        self.dump_manager.upgrade().ok_or_else(retired_component)?
            .register_dumpable(TAG, self.clone())
    }
    fn initialized(&self, property: &str) -> Result<(), CallbackFailure> {
        if self.initialized.load(Ordering::Relaxed) { Ok(()) }
        else { Err(native_throwable_sdk::illegal_state_message(Some(
            &format!("Must initialize before getting {property}").encode_utf16().collect::<Vec<_>>()))) }
    }
    pub fn user_context(&self) -> Result<Context, CallbackFailure> {
        self.initialized("userContext")?;
        let _monitor = self.monitor.lock();
        Ok(lock(&self.fields).user_context.clone())
    }
    pub fn user_profiles(&self) -> Result<Arc<Vec<UserProfile>>, CallbackFailure> {
        self.initialized("userProfiles")?;
        let _monitor = self.monitor.lock();
        Ok(lock(&self.fields).profiles.clone())
    }
    pub fn create_current_user_context(&self, context: &Context) -> Result<Context, CallbackFailure> {
        let _monitor = self.monitor.lock();
        self.initialized("userHandle")?;
        let user_handle = lock(&self.fields).user_handle;
        // The original reentrant monitor still covers the real Context call;
        // no Rust Fields borrow/guard survives a synchronous reentrant getter.
        context.create_context_as_user(user_handle, 0)
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    fn set_user_id_internal(&self, user: i32) -> Result<(Context, Vec<UserProfile>), CallbackFailure> {
        let source = self.context.rooted()?;
        // Query precedes UserHandle and Context construction. The stored deep
        // copy and callback's original query list are separate, as in Kotlin.
        let profiles = self.user_manager.profiles(user)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let context = Context::from_borrowed(source.as_abi()).create_context_as_user(user, 0)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let retired = {
            let _monitor = self.monitor.lock();
            let mut fields = lock(&self.fields);
            fields.user_id = user;
            fields.user_handle = user;
            let old_context = std::mem::replace(&mut fields.user_context, context.clone());
            let old_profiles = std::mem::replace(&mut fields.profiles, Arc::new(
                profiles.iter().map(copy_profile).collect()));
            (old_context, old_profiles)
        };
        drop(retired);
        Ok((context, profiles))
    }
    fn before_user_switching(&self, user: i32) -> Result<(), CallbackFailure> {
        assert_not_main_thread()?;
        self.set_user_id_internal(user).map(|_| ())
    }
    fn user_switching(self: &Arc<Self>, user: i32) -> Result<(), CallbackFailure> {
        assert_not_main_thread()?;
        info(&format!("Switching to user {user}"))?;
        let list = lock(&self.callbacks).clone();
        let latch = Arc::new(CountDownLatch::new(list.len() as i32)
            .map_err(|original| unsafe { CallbackFailure::from_uncaught(original) })?);
        for item in list {
            if let Some(callback) = item.callback.upgrade() {
                let tracker = self.clone();
                let latch = latch.clone();
                let source = self.context.rooted()?.application_reference();
                item.executor.execute_with_source(Runnable::new(move || {
                    // Original getters are evaluated by the callback's own
                    // executor, not snapshotted on this Binder worker.
                    callback.on_user_changing_with_latch(tracker.user_id()?,
                        &tracker.user_context()?, &latch)
                }), &source)?;
            } else { latch.count_down(); }
        }
        latch.await_interruptibly().map_err(|error|
            unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })
    }
    fn user_switch_complete(self: &Arc<Self>, user: i32) -> Result<(), CallbackFailure> {
        assert_not_main_thread()?;
        info(&format!("Switched to user {user}"))?;
        self.notify_subscribers(move |tracker, callback| {
            callback.on_user_changed(user, &tracker.user_context()?)?;
            callback.on_profiles_changed(&tracker.user_profiles()?)
        })
    }
    fn profiles_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        assert_not_main_thread()?;
        let source = self.context.rooted()?;
        let profiles = Arc::new(self.user_manager.profiles(self.user_id()?)
            .map_err(native_context_sdk::Error::into_callback_failure)?);
        let retired = {
            let _monitor = self.monitor.lock();
            let mut fields = lock(&self.fields);
            std::mem::replace(&mut fields.profiles, Arc::new(
                profiles.iter().map(copy_profile).collect()))
        };
        drop(retired);
        drop(source);
        self.notify_subscribers(move |_, callback| callback.on_profiles_changed(&profiles))
    }
    pub fn add_callback(&self, callback: &Arc<dyn Callback>, executor: Arc<ExecutorImpl>) {
        lock(&self.callbacks).push(DataItem { callback: Arc::downgrade(callback), executor });
    }
    pub fn remove_callback(&self, callback: &Arc<dyn Callback>) {
        let mut entries = lock(&self.callbacks);
        entries.retain(|item| item.callback.upgrade().map_or(false, |existing|
            !std::ptr::eq(Arc::as_ptr(&existing) as *const (), Arc::as_ptr(callback) as *const ())));
    }
    fn notify_subscribers(self: &Arc<Self>, action: impl Fn(&Self, &dyn Callback)
        -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Result<(), CallbackFailure> {
        let list = lock(&self.callbacks).clone();
        let action = Arc::new(action);
        for item in list {
            if item.callback.upgrade().is_some() {
                let tracker = self.clone();
                let action = action.clone();
                let source = self.context.rooted()?.application_reference();
                item.executor.execute_with_source(Runnable::new(move || {
                    // Original second Weak.get inside the queued Runnable.
                    item.callback.upgrade().map_or(Ok(()), |callback| action(&tracker, &*callback))
                }), &source)?;
            }
        }
        Ok(())
    }
}
impl UserTracker for UserTrackerImpl {
    fn user_id(&self) -> Result<i32, CallbackFailure> {
        self.initialized("userId")?;
        let _monitor = self.monitor.lock();
        Ok(lock(&self.fields).user_id)
    }
}
// Original profiles.map { UserInfo(it) }: this consumer's saved snapshot is
// independent of the service-returned list passed to callbacks. Copy all
// selected owner-returned fields, not an invented Clone trait on the AIDL DTO
// or a second UserInfo/UserManager state/cache.
fn copy_profile(profile: &UserProfile) -> UserProfile {
    UserProfile {
        id: profile.id,
        serialNumber: profile.serialNumber,
        name: profile.name.clone(),
        flags: profile.flags,
        userType: profile.userType.clone(),
        creationTimeMillis: profile.creationTimeMillis,
        lastLoggedInTimeMillis: profile.lastLoggedInTimeMillis,
        lastEnteredForegroundTimeMillis: profile.lastEnteredForegroundTimeMillis,
        profileGroupId: profile.profileGroupId,
        profileBadge: profile.profileBadge,
        restrictedProfileParentId: profile.restrictedProfileParentId,
        partial: profile.partial,
        preCreated: profile.preCreated,
        guestToRemove: profile.guestToRemove,
    }
}
struct Receiver(Arc<UserTrackerImpl>);
impl NativeBroadcastReceiver for Receiver {
    // The SDK receiver is a facet of this actual UserTrackerImpl, not another
    // Java object allocation. Its inherited Object hash/toString identity is
    // that SAME retained tracker, even after the issuing SDK envelope retires.
    fn hash_code(&self, _sdk_identity: i32) -> i32 {
        Arc::as_ptr(&self.0) as usize as i32
    }
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _outer: &Reference) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref().map_or(false, |action| ACTIONS.contains(&action)) {
            self.0.profiles_changed().map_err(ReceiverCallbackError::Original)?;
        }
        Ok(())
    }
}
struct Observer(Arc<UserTrackerImpl>);
impl UserSwitchObserver for Observer {
    fn binder_class(&self) -> &'static str {
        // Exact class declaration in the original Kotlin SystemUI-core jar;
        // not the superclass used to implement its inherited empty methods.
        "com.android.systemui.settings.UserTrackerImpl$registerUserSwitchObserver$1"
    }
    fn on_before_user_switching(&self, user: i32) -> Result<(), CallbackFailure> {
        self.0.before_user_switching(user)
    }
    fn on_user_switching(&self, user: i32, reply: Option<UserSwitchReply>) -> Result<(), CallbackFailure> {
        self.0.user_switching(user)?;
        // NOT SynchronousUserSwitchObserver's finally: the original reply runs
        // only after handleUserSwitching and latch.await complete successfully.
        if let Some(reply) = reply { reply.send_result_null()?; }
        Ok(())
    }
    fn on_user_switch_complete(&self, user: i32) -> Result<(), CallbackFailure> {
        self.0.user_switch_complete(user)
    }
}
fn assert_not_main_thread() -> Result<(), CallbackFailure> {
    if Looper::is_current_main_thread() {
        Err(native_throwable_sdk::illegal_state_message(Some(
            &"should not be called from the main thread.".encode_utf16().collect::<Vec<_>>())))
    } else { Ok(()) }
}
fn info(message: &str) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = TAG.encode_utf16().collect();
    let message: Vec<u16> = message.encode_utf16().collect();
    native_log_output::info_nullable(native_log_output::MAIN, Some(&tag), Some(&message)).map(|_| ())
}
fn retired_component() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "Native UserTracker's original DumpManager was retired"))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
