// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/PreBootBroadcaster.java
// Copyright (C) 2016 The Android Open Source Project

//! AMS PreBootBroadcaster: one Package snapshot query and serial ordered result barriers.
//!
//! The original class is an IIntentReceiver result target. BroadcastQueue owns delivery and
//! calls this target on its existing application FgThread; there is no private worker or copy of
//! Package's receiver registry here.

use super::broadcast::{BroadcastDelivery, BroadcastLocalResultReceiver};
use super::user_controller::{UserControllerAuthority, UserControllerLifecycleEffects};
#[cfg(not(target_os = "android"))]
use super::user_controller::ignore_closed_handler;
use native_framework::native_handler_runtime::CallbackFailure;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::Handler;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime_owner::{self as handler_owner, RustMessageDispatcher};
#[cfg(target_os = "android")]
use native_framework::native_message_client::Message;
#[cfg(not(target_os = "android"))]
use native_framework::native_handler_runtime::{MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::ComponentName;
use crate::native_ui_thread::UiThread;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}

#[cfg(target_os = "android")]
fn log_pre_boot_start(user_id: i32) {
    const ACTION: &str = "android.intent.action.PRE_BOOT_COMPLETED";
    extern "C" {
        fn native_activity_manager_log_user_broadcast(user_id: i32, action: *const u8, len: usize);
    }
    unsafe { native_activity_manager_log_user_broadcast(user_id, ACTION.as_ptr(), ACTION.len()); }
}

#[cfg(not(target_os = "android"))]
fn log_pre_boot_start(_user_id: i32) {}

#[cfg(target_os = "android")]
fn log_pre_boot_target(user_id: i32, package_name: &str) {
    extern "C" {
        fn native_activity_manager_log_pre_boot(user_id: i32,
            package: *const u8, package_len: usize);
    }
    unsafe { native_activity_manager_log_pre_boot(user_id,
        package_name.as_ptr(), package_name.len()); }
}

#[cfg(not(target_os = "android"))]
fn log_pre_boot_target(_user_id: i32, _package_name: &str) {}

/// UserController owns the completion; this object owns only one PRE_BOOT send sequence.
pub(crate) struct PreBootBroadcaster {
    self_weak: Weak<Self>,
    users: UserControllerAuthority,
    effects: Arc<dyn UserControllerLifecycleEffects>,
    user_id: u32,
    generation: u64,
    quiet: bool,
    targets: Vec<ComponentName>,
    index: Mutex<usize>,
    #[cfg(target_os = "android")]
    ui_handler: Handler,
    #[cfg(not(target_os = "android"))]
    ui_events: TypedHandler<PreBootUiEvent>,
}

#[cfg(not(target_os = "android"))]
enum PreBootUiEvent { Show { max: usize, index: usize }, Hide }

struct PreBootUiDispatcher {
    effects: Arc<dyn UserControllerLifecycleEffects>,
    user_id: i32,
}

#[cfg(not(target_os = "android"))]
impl TypedEventDispatcher<PreBootUiEvent> for PreBootUiDispatcher {
    fn dispatch(&self, event: PreBootUiEvent) {
        if let Err(error) = self.try_dispatch(event) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PreBootBroadcaster",
                &format!("PRE_BOOT UI message failed: {error}"));
        }
    }

    fn try_dispatch(&self, event: PreBootUiEvent) -> Result<(), CallbackFailure> {
        match event {
            PreBootUiEvent::Show { max, index } =>
                self.effects.pre_boot_progress_show(self.user_id, max, index),
            PreBootUiEvent::Hide => self.effects.pre_boot_progress_hide(self.user_id),
        }
    }
}

#[cfg(target_os = "android")]
impl RustMessageDispatcher for PreBootUiDispatcher {
    fn class_name(&self) -> &'static str {
        // The original Handler is anonymous. Publish this actual Native receiver's
        // immutable diagnostic descriptor, not an invented Java synthetic class name.
        std::any::type_name::<Self>()
    }

    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> Result<(), handler_owner::CallbackFailure> {
        let message = Message::from_borrowed(raw);
        let fields = message.scalars();
        let result = match fields.what {
            1 => self.effects.pre_boot_progress_show(self.user_id,
                fields.arg1 as usize, fields.arg2 as usize),
            2 => self.effects.pre_boot_progress_hide(self.user_id),
            _ => Ok(()),
        };
        // The original Message target roots this broadcaster and its actual effects. Keep
        // that same outward Message through any failure's readout and final release RETURN.
        result.map_err(|failure| handler_owner::CallbackFailure::from_owned_runtime_handle(
            failure.into_owned_handle()))
    }
}

impl PreBootBroadcaster {
    /// Query after RUNNING_UNLOCKED and start the first target from the original caller thread.
    pub(crate) fn start(users: UserControllerAuthority, user_id: u32, generation: u64,
        quiet: bool, effects: Arc<dyn UserControllerLifecycleEffects>)
        -> Result<(), CallbackFailure> {
        let signed_user_id = i32::try_from(user_id)
            .map_err(|_| failure("PRE_BOOT user ID exceeds signed Android range"))?;
        log_pre_boot_start(signed_user_id);
        let ui = UiThread::process_shared().map_err(CallbackFailure::new)?;
        // Java initializes mHandler before the constructor queries PackageManager.
        #[cfg(target_os = "android")]
        let ui_handler = unsafe { Handler::from_owned_native_handle(
            handler_owner::new_rust_message_handler_on_owned_queue(
                ui.queue().into_owned_native_handle(), true, Arc::new(PreBootUiDispatcher {
                    effects: effects.clone(), user_id: signed_user_id,
                }))) };
        #[cfg(not(target_os = "android"))]
        let ui_handler = ui.create_handler(true, false);
        let targets = effects.query_pre_boot_receivers(user_id)?;
        let broadcaster = Arc::new_cyclic(|weak| Self {
            self_weak: weak.clone(), users, effects: effects.clone(), user_id, generation, quiet,
            targets, index: Mutex::new(0),
            #[cfg(target_os = "android")]
            ui_handler,
            #[cfg(not(target_os = "android"))]
            ui_events: ui_handler.typed(Arc::new(PreBootUiDispatcher {
                effects: effects.clone(), user_id: signed_user_id,
            })),
        });
        broadcaster.send_next()
    }

    fn send_next(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let index = *lock_unpoisoned(&self.index);
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=preboot.send_next broadcaster_local={} user={} generation={} index={index} count={} payload=REDACTED",
                    Arc::as_ptr(self) as usize, self.user_id, self.generation, self.targets.len()));
        }
        let user_id = i32::try_from(self.user_id)
            .map_err(|_| failure("PRE_BOOT user ID exceeds signed Android range"))?;
        let finished = index >= self.targets.len();
        let stopped = !finished && !self.users.is_user_running_with_flags(user_id, 0)
            .map_err(failure)?;
        if finished || stopped {
            if stopped {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PreBootBroadcaster",
                    &format!("User {user_id} is no longer running; skipping remaining receivers"));
            }
            // MSG_HIDE is posted even in quiet mode, matching the original sendNext tail.
            self.post_hide()?;
            if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                    &format!("DIAG tail phase=preboot.finish_user.call broadcaster_local={} user={} generation={} finished={finished} stopped={stopped} payload=REDACTED",
                        Arc::as_ptr(self) as usize, self.user_id, self.generation));
            }
            let result = self.users.finish_user_unlocked_completed(self.user_id, self.generation);
            if result.is_err() || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                    &format!("DIAG tail phase=preboot.finish_user.return broadcaster_local={} user={} generation={} ok={} payload=REDACTED",
                        Arc::as_ptr(self) as usize, self.user_id, self.generation, result.is_ok()));
            }
            return result;
        }
        if !self.quiet {
            self.post_show(self.targets.len(), index)?;
        }
        let component = self.targets[index].clone();
        *lock_unpoisoned(&self.index) += 1;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PreBootBroadcaster",
            &format!("Pre-boot of {} for user {user_id}", component));
        log_pre_boot_target(user_id, component.package_name());
        // The local result receiver is held by this BroadcastRecord until every selected
        // manifest/registered target is terminal. It is not a success shortcut.
        let result_to: Arc<dyn BroadcastLocalResultReceiver> = self.clone();
        self.effects.broadcast_pre_boot_receiver(user_id, component, result_to)
    }

    #[cfg(target_os = "android")]
    fn post_show(self: &Arc<Self>, max: usize, index: usize) -> Result<(), CallbackFailure> {
        // Original obtainMessage(MSG_SHOW, mTargets.size(), mIndex): all other fields
        // retain Message.obtain's actual defaults, including null callback and obj.
        let message = Message::obtain();
        message.set_target(Some(&self.ui_handler));
        message.set_what(1);
        message.set_arg1(max as i32);
        message.set_arg2(index as i32);
        self.send_ui_message(message)
    }

    #[cfg(target_os = "android")]
    fn post_hide(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let message = Message::obtain();
        message.set_target(Some(&self.ui_handler));
        message.set_what(2);
        self.send_ui_message(message)
    }

    #[cfg(target_os = "android")]
    fn send_ui_message(self: &Arc<Self>, message: Message) -> Result<(), CallbackFailure> {
        // Only the escaping Handler/Message roots the original enclosing broadcaster.
        // Its inward Handler retains only the existing effects, never a self-cycle.
        let result = unsafe {
            let target = handler_owner::handler_with_source_lease(
                self.ui_handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(self.clone()));
            native_framework::native_message::send_to_handler_delayed(message.as_raw(), target, 0)
        };
        // sendToTarget ignores false. Throwable/opaque failures stay the original CF.
        result.map(|_| ()).map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure) })
    }

    #[cfg(not(target_os = "android"))]
    fn post_show(&self, max: usize, index: usize) -> Result<(), CallbackFailure> {
        ignore_closed_handler(self.ui_events.send(PreBootUiEvent::Show { max, index },
            MessageOptions { what: 1, ..MessageOptions::default() }))
    }

    #[cfg(not(target_os = "android"))]
    fn post_hide(&self) -> Result<(), CallbackFailure> {
        ignore_closed_handler(self.ui_events.send(PreBootUiEvent::Hide,
            MessageOptions { what: 2, ..MessageOptions::default() }))
    }
}

impl BroadcastLocalResultReceiver for PreBootBroadcaster {
    fn perform_receive(&self, _delivery: BroadcastDelivery) -> Result<(), CallbackFailure> {
        let Some(this) = self.self_weak.upgrade() else {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=preboot.callback broadcaster_local={} user={} generation={} rooted=false payload=REDACTED",
                    self as *const Self as usize, self.user_id, self.generation));
            return Ok(());
        };
        if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                &format!("DIAG tail phase=preboot.callback broadcaster_local={} user={} generation={} rooted=true payload=REDACTED",
                    self as *const Self as usize, self.user_id, self.generation));
        }
        this.send_next()
    }
}
