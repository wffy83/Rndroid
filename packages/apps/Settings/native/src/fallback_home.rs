// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/apps/Settings/src/com/android/settings/FallbackHome.java
// Copyright (C) 2015 The Android Open Source Project

//! Original Settings FallbackHome policy and derived Activity lifecycle.
//! This isolated component uses only SDK References to the resident Framework owners;
//! its member back-edges are inward, while queued/active calls root the same Activity image.
use native_wallpaper_manager_client::HINT_SUPPORTS_DARK_TEXT;

// View.java's API-34 System UI flags. These bits are passed to the real decor View, not held in
// a second Window state or interpreted as a new native UI policy.
const HIDE_NAVIGATION: i32 = 0x0000_0002;
const FULLSCREEN: i32 = 0x0000_0004;
const LIGHT_NAVIGATION_BAR: i32 = 0x0000_0010;
const LAYOUT_HIDE_NAVIGATION: i32 = 0x0000_0200;
const LAYOUT_FULLSCREEN: i32 = 0x0000_0400;
const IMMERSIVE_STICKY: i32 = 0x0000_1000;
const LIGHT_STATUS_BAR: i32 = 0x0000_2000;

/// `config_progressTimeoutFallbackHome` is clamped immediately after Resources.getInteger.
pub fn progress_timeout(resource_value: i32) -> i32 {
    resource_value.max(0)
}

/// Original theme/initial decor branch after Settings.Global.DEVICE_PROVISIONED is read.
/// The caller must still call `setTheme` before WallpaperManager lookup when false.
pub fn initial_visibility_flags(provisioned: bool) -> i32 {
    if provisioned {
        LAYOUT_FULLSCREEN | LAYOUT_HIDE_NAVIGATION
    } else {
        FULLSCREEN | HIDE_NAVIGATION | IMMERSIVE_STICKY
    }
}

/// FallbackHome's color callback/background result preserves all unrelated current View flags.
/// The caller passes the actual getSystemUiVisibility value in the callback branch and the
/// original initial flags in the background AsyncTask branch.
pub fn update_visibility_flags_from_colors(color_hints: i32, flags: i32) -> i32 {
    if color_hints & HINT_SUPPORTS_DARK_TEXT != 0 {
        flags | LIGHT_STATUS_BAR | LIGHT_NAVIGATION_BAR
    } else {
        flags & !LIGHT_STATUS_BAR & !LIGHT_NAVIGATION_BAR
    }
}


use native_activity_client::Activity;
use native_async_task_executor::{AsyncTask, AsyncTaskSubclass};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, LocalTypedEventDispatcher,
    LocalTypedHandler, MessageOptions,
};
use native_wallpaper_manager_client::{
    ContextWallpaperManager, LocalColorListener, RootedLocalColorListener, WallpaperManagerBinding,
};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}, sync::Arc};

const TAG: &str = "FallbackHome";
const FLAG_SYSTEM: i32 = 1;

/// The real derived Activity object, allocated once by Settings' AppComponentFactory.
/// No Handler/Wallpaper callback holds an inward strong Rc of this allocation.
pub struct FallbackHome {
    // Immutable original superclass SDK object. Only the resource getter may
    // project this field from a retained foreign instance without borrowing Rc
    // or any of the adjacent main-local Cell/RefCell members.
    pub(crate) base: Activity,
    progress_timeout: Cell<i32>,
    provisioned: Cell<bool>,
    wall_manager: RefCell<Option<WallpaperManagerBinding>>,
    colors_changed: LocalColorListener,
    // The original anonymous BroadcastReceiver is a member identity only. Its
    // registered dispatcher/Args retain the actual outer Activity in Frame.
    user_unlocked_receiver: once_cell::unsync::OnceCell<native_context_sdk::NativeBroadcastReceiverObject>,
    progress_runnable: CallbackToken,
    handler: once_cell::unsync::OnceCell<LocalTypedHandler<PendingMessage>>,
}

enum PendingMessage {
    MaybeFinish { activity: SharedReference },
    ProgressTimeout { activity: SharedReference },
}
struct MainDispatcher(Weak<FallbackHome>);
impl LocalTypedEventDispatcher<PendingMessage> for MainDispatcher {
    fn try_dispatch(&self, event: PendingMessage) -> Result<(), CallbackFailure> {
        // Each original Message/Runnable owns the same component/image capability.
        // That root proves this Weak remains promotable; missing identity is not an
        // Android permission to discard a callback after unregister/onDestroy.
        let home = self.0.upgrade().ok_or_else(|| invariant("queued Activity root lost its component"))?;
        match event {
            PendingMessage::MaybeFinish { activity } => {
                // This message was constructed from the original lifecycle or receiver lease.
                unsafe { ActiveFallbackHome::from_callback(&home, activity.as_reference()) }.maybe_finish()
            }
            PendingMessage::ProgressTimeout { activity: _activity } => home.progress_timeout_runnable(),
        }
    }
}

impl FallbackHome {
    /// Actual superclass constructor, then the original final listener/Runnable/Handler.
    /// # Safety
    /// AppComponentFactory executes on the original published main Looper. The returned
    /// Rc is paired once with that factory's actual component Reference before callbacks.
    pub fn new() -> Result<Rc<Self>, CallbackFailure> {
        let base = Activity::new()?;
        let progress_runnable = CallbackToken::new();
        let home = Rc::new_cyclic(|weak: &Weak<Self>| {
            let same_home = weak.clone();
            let colors_changed = LocalColorListener::new(move |hints, _which, _user, activity| {
                let home = same_home.upgrade()
                    .ok_or_else(|| invariant("Wallpaper snapshot root lost its Activity"))?;
                unsafe { ActiveFallbackHome::from_callback(&home, activity) }.on_colors_changed(hints)
            });
            Self { base, progress_timeout: Cell::new(0), provisioned: Cell::new(false),
                wall_manager: RefCell::new(None), colors_changed, progress_runnable,
                user_unlocked_receiver: once_cell::unsync::OnceCell::new(),
                handler: once_cell::unsync::OnceCell::new() }
        });
        let receiver = native_context_sdk::NativeBroadcastReceiverObject::new(
            "com.android.settings.FallbackHome$2", Box::new(
                UserUnlockedReceiver { home: Rc::as_ptr(&home) as usize,
                    owner: std::thread::current().id() }));
        home.user_unlocked_receiver.set(receiver)
            .unwrap_or_else(|_| unreachable!("one original anonymous receiver"));
        let current = Handler::new_current()?;
        let bound = current.typed_local(Rc::new(MainDispatcher(Rc::downgrade(&home))))
            .map_err(CallbackFailure::new)?;
        home.handler.set(bound).unwrap_or_else(|_| unreachable!("one original final Handler"));
        Ok(home)
    }

    /// Original superclass object, not the main-H Record or a reconstructed Activity.
    pub fn base(&self) -> &Activity { &self.base }

    fn handler(&self) -> &LocalTypedHandler<PendingMessage> {
        self.handler.get().expect("original final Handler constructed before publication")
    }

    /// The original final progress Runnable, on the same Handler/Activity owner.
    /// It does not substitute a timed alpha write for ValueAnimator.start, and
    /// obtaining the animation interpolator stays after alpha/duration setters.
    fn progress_timeout_runnable(&self)
        -> Result<(), CallbackFailure> {
        let inflated = { self.base.layout_inflater()?.inflate(
            native_settings_fallback_home_resources::FINISHING_BOOT_LAYOUT, None) }?;
        let view = inflated.view();
        self.base.set_content_view(Some(view))?;
        view.set_alpha(0.0)?;
        let animator = view.animate()?;
        animator.alpha(1.0)?;
        animator.set_duration(500)?;
        let interpolator = self.base.load_interpolator(native_settings_fallback_home_resources::FAST_OUT_SLOW_IN)?;
        animator.set_interpolator(interpolator.as_ref())?;
        animator.start()?;
        self.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .add_flags(0x0000_0080)
    }

    /// onPause leaves AsyncTask, Wallpaper registration and queued maybeFinish active.
    pub fn on_pause(&self) -> Result<(), CallbackFailure> {
        self.base.on_pause()?;
        let _ = self.handler().handler().remove_callbacks(self.progress_runnable, None);
        Ok(())
    }

    fn register_user_unlocked_receiver(&self) -> Result<(), CallbackFailure> {
        let mut filter = native_context_sdk::IntentFilter::default();
        filter.add_action("android.intent.action.USER_UNLOCKED");
        let receiver = self.user_unlocked_receiver.get()
            .expect("original anonymous receiver constructed before Handler/publication");
        // The inherited public overload supplies no scheduler/permission/flags. The
        // actual base fills package, attribution, user and receiver identity itself.
        // Java ignores the actual nullable sticky result here, without unregistering.
        let _ = self.base.register_receiver(receiver,
            native_context_sdk::ReceiverRegistrationSpec { filter,
                required_permission: None, flags: 0 }, None)?;
        Ok(())
    }

    fn unregister_user_unlocked_receiver(&self) -> Result<(), CallbackFailure> {
        self.base.unregister_receiver(self.user_unlocked_receiver.get()
            .expect("same original receiver identity"))
    }
}

/// Scoped FallbackHome callback with its original component and code retained.
pub(crate) struct ActiveFallbackHome<'a> {
    home: &'a FallbackHome,
    activity: &'a Reference,
}

impl<'a> ActiveFallbackHome<'a> {
    pub(crate) fn from_lifecycle(home: &'a FallbackHome,
        activity: &'a native_application_abi::ActivityCallbackArgument) -> Self {
        Self { home, activity: activity.as_reference() }
    }

    /// # Safety
    /// The callback runs on this Activity's owner thread. Its issuer paired
    /// this Settings allocation with the complete Activity lease for the call.
    pub(crate) unsafe fn from_callback(home: &'a FallbackHome, activity: &'a Reference) -> Self {
        Self { home, activity }
    }

    fn shared_activity(&self) -> SharedReference {
        // This issuer retains the original MAIN-local component through its retirement queue.
        unsafe { SharedReference::from_owned(self.activity.clone()) }
    }

    fn color_listener(&self) -> RootedLocalColorListener {
        // The active lease roots the exact Activity that owns this listener.
        unsafe { self.home.colors_changed.rooted(self.activity) }
    }

    /// Runs onCreate with the original component lease for its receiver and callbacks.
    pub(crate) fn on_create(&self) -> Result<(), CallbackFailure> {
        let home = self.home;
        let resources = home.base.resources()?;
        home.progress_timeout.set(progress_timeout(resources
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .integer(native_settings_fallback_home_resources::PROGRESS_TIMEOUT)
            .map_err(resource_failure)?));
        let resolver = home.base.content_resolver()?;
        home.provisioned.set(native_settings_app_sdk::global_int(
            &resolver, "device_provisioned", 0)? != 0);
        if !home.provisioned.get() {
            home.base.set_theme(native_settings_fallback_home_resources::SETUP_WIZARD_THEME)?;
        }
        let flags = initial_visibility_flags(home.provisioned.get());
        let manager = home.base.wallpaper_manager()?;
        *home.wall_manager.borrow_mut() = manager.map(ContextWallpaperManager::into_inward_binding);
        if home.wall_manager.borrow().is_none() {
            native_log_output::warning(native_log_output::MAIN, TAG,
                "Wallpaper manager isn't ready, can't listen to color changes!");
        } else {
            self.load_wallpaper_colors(flags)?;
        }
        home.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .decor_view()?.set_system_ui_visibility(flags)?;
        home.register_user_unlocked_receiver()?;
        self.maybe_finish()
    }

    /// Original onResume superclass call occurs before testing the stored provisioned bit.
    pub(crate) fn on_resume(&self) -> Result<(), CallbackFailure> {
        let home = self.home;
        home.base.on_resume()?;
        if home.provisioned.get() {
            let options = MessageOptions { callback_token: Some(home.progress_runnable),
                ..MessageOptions::default() };
            ignored_send(home.handler().send_delayed_with_source(
                PendingMessage::ProgressTimeout { activity: self.shared_activity() },
                home.progress_timeout.get() as u64, options, self.activity))?;
        }
        Ok(())
    }

    /// Explicit unregister/removal follows super.onDestroy, with no destructor substitute.
    pub(crate) fn on_destroy(&self) -> Result<(), CallbackFailure> {
        let home = self.home;
        home.base.on_destroy()?;
        home.unregister_user_unlocked_receiver()?;
        let binding = home.wall_manager.borrow().clone();
        if let Some(binding) = binding {
            let manager = binding.rooted()?;
            let listener = self.color_listener();
            manager.remove_color_listener(&listener)?;
        }
        Ok(())
    }

    /// Original listener callback: null colors do nothing, otherwise read current Decor
    /// flags, commit the new bits, then explicitly remove this same listener identity.
    fn on_colors_changed(&self, hints: Option<i32>) -> Result<(), CallbackFailure> {
        let home = self.home;
        let Some(hints) = hints else { return Ok(()); };
        let decor = home.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .decor_view()?;
        let flags = decor.system_ui_visibility()?;
        decor.set_system_ui_visibility(update_visibility_flags_from_colors(hints, flags))?;
        let binding = home.wall_manager.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        binding.rooted()?.remove_color_listener(&self.color_listener())
    }

    /// Original serial AsyncTask execute; Work owns only opaque rooted transports.
    fn load_wallpaper_colors(&self, flags: i32) -> Result<(), CallbackFailure> {
        let home = self.home;
        let binding = home.wall_manager.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let work = Arc::new(WallpaperWork {
            home: home as *const FallbackHome as usize,
            manager: binding.rooted()?,
            listener: self.color_listener(),
            flags,
            activity: self.shared_activity(),
        });
        let task = AsyncTask::new(work.clone(), &work.activity)
            .map_err(|_| invariant("AsyncTask main InternalHandler is not published"))?;
        task.execute(None)
    }

    /// A matching package retries. A missing ResolveInfo propagates the original null failure.
    fn maybe_finish(&self) -> Result<(), CallbackFailure> {
        let home = self.home;
        let user = home.base.user_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !user.is_user_unlocked().map_err(|error| error.into_callback_failure())? {
            return Ok(());
        }
        let home_intent = native_intent_sdk::Intent::new_action(Some(
            &"android.intent.action.MAIN".encode_utf16().collect::<Vec<_>>()))?;
        home_intent.add_category(Some(&"android.intent.category.HOME".encode_utf16().collect::<Vec<_>>()))?;
        let home_info = home.base.package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .resolve_activity_info(Some(&home_intent), 0)?;
        // Objects.equals evaluates getPackageName before dereferencing its second argument.
        let package = home.base.package_name()?;
        let resolved_home = home_info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if package.encode_utf16().eq(resolved_home.package_name()?) {
            native_log_output::debug(native_log_output::MAIN, TAG,
                "User unlocked but no home; let's hope someone enables one soon?");
            ignored_send(home.handler().send_delayed_with_source(
                PendingMessage::MaybeFinish { activity: self.shared_activity() }, 500,
                MessageOptions { what: 0, ..MessageOptions::default() }, self.activity))?;
        } else {
            native_log_output::debug(native_log_output::MAIN, TAG,
                "User unlocked and real home found; let's go!");
            home.base.power_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .user_activity(native_handler_runtime::uptime_millis() as i64, false)
                .map_err(|error| error.into_callback_failure())?;
            home.base.finish()?;
        }
        Ok(())
    }
}

// An inward edge, not an APP-held registration/root. Send+Sync does not grant access
// to the Rc/Cell/RefCell component from other threads: the original dispatcher owner
// is checked before interpreting its address. This object's foreign release never
// owns or releases an Rc<FallbackHome> on a worker.
struct UserUnlockedReceiver { home: usize, owner: std::thread::ThreadId }
impl native_context_sdk::NativeBroadcastReceiver for UserUnlockedReceiver {
    fn on_receive(&self, _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        _delivery: &native_context_sdk::BroadcastDelivery,
        _pending: &mut native_context_sdk::BroadcastPendingResult, actual_outer: &Reference)
        -> Result<(), native_context_sdk::ReceiverCallbackError> {
        if std::thread::current().id() != self.owner {
            return Err(native_context_sdk::ReceiverCallbackError::Original(
                invariant("FallbackHome receiver is not on its original dispatcher owner")));
        }
        // Only this receiver's real Context registration invokes this branch. Frame's
        // active Args retains that registration's same outer component/image until
        // onReceive and foreign release return; it is not an unrooted raw self.
        let home = unsafe { &*(self.home as *const FallbackHome) };
        unsafe { ActiveFallbackHome::from_callback(home, actual_outer) }.maybe_finish()
            .map_err(native_context_sdk::ReceiverCallbackError::Original)
    }
}

// Work is immutable Send+Sync. APP-local Rc/Weak never enters the pool. The original
// component Reference's main-local retirement keeps home/listener/code alive on all
// worker, rejected, queue-removal and main-result release paths.
struct WallpaperWork {
    home: usize,
    manager: ContextWallpaperManager,
    listener: RootedLocalColorListener,
    flags: i32,
    activity: SharedReference,
}

impl AsyncTaskSubclass for WallpaperWork {
    type Params = ();
    type Output = i32;

    fn do_in_background(
        self: &Arc<Self>, _parameters: Option<&Self::Params>,
    ) -> Result<Option<Arc<Self::Output>>, CallbackFailure> {
        match self.manager.color_hints(FLAG_SYSTEM)? {
            Some(hints) => Ok(Some(Arc::new(update_visibility_flags_from_colors(hints, self.flags)))),
            None => {
                self.manager.add_color_listener(&self.listener)?;
                Ok(None)
            }
        }
    }

    fn on_post_execute(&self, flags: Option<Arc<Self::Output>>) -> Result<(), CallbackFailure> {
        let Some(flags) = flags else { return Ok(()); };
        if !native_handler_runtime::Looper::is_current_main_thread() {
            return Err(invariant("FallbackHome wallpaper result reached another owner"));
        }
        // The retained activity roots this original component until this MAIN callback returns.
        let home = unsafe { &*(self.home as *const FallbackHome) };
        home.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .decor_view()?.set_system_ui_visibility(*flags)
    }
}

fn ignored_send(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        // Handler.send/post's boolean rejection is ignored by these original call sites.
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(original)) => Err(original),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

#[derive(Debug)]
struct Invariant(&'static str);
impl std::fmt::Display for Invariant {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "FallbackHome actual component invariant: {}", self.0)
    }
}
impl std::error::Error for Invariant {}
fn invariant(message: &'static str) -> CallbackFailure { CallbackFailure::new(Invariant(message)) }
