// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerService.onUnlockUser/reset recovery -> same mHandler H14 -> H6/Fg callbacks.
//! This is not a UserController state transition or a vold-reset readiness receipt.
use super::*;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
use native_framework::native_storage_listener_client::{
    FrameworkStorageVolumeValue, FrameworkVolumeBuildFacts, FrameworkVolumeDescriptionFacts,
    volume_environment_state,
};

enum Event {
    Complete {
        state: Arc<VoldState>,
        commands: TypedHandler<StorageVoldCommand>,
        user: u32,
    },
    Volume { state: Arc<VoldState>, volume: FrameworkStorageVolumeValue },
}
struct Dispatch;
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) {
        self.try_dispatch(event).expect("Storage user-unlock Handler failure");
    }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        match event {
            Event::Complete { state, commands, user } =>
                complete_unlock_user(&state, &commands, user),
            Event::Volume { state, volume } => {
                let broadcasts = lock_unpoisoned(&state.fields).broadcasts.clone();
                broadcasts.volume_broadcast(volume)
            }
        }
    }
}

fn boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}
fn posted(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

/// Same original Handler identity/Looper. The queued Message retains the same owner state,
/// not a copied user/volume authority; dispatch, cancellation, rejection and queue teardown
/// release these roots. The dispatcher itself has no inward strong reference.
fn unlock_events(commands: &TypedHandler<StorageVoldCommand>) -> TypedHandler<Event> {
    commands.handler().typed(Arc::new(Dispatch))
}

pub(super) fn post_complete_unlock_user(
    state: &Arc<VoldState>,
    commands: &TypedHandler<StorageVoldCommand>,
    user: u32,
) -> Result<(), HandlerError> {
    unlock_events(commands).send(
        Event::Complete { state: state.clone(), commands: commands.clone(), user },
        MessageOptions { what: 14, ..Default::default() })
}

impl StorageManagerVoldProducer {
    pub(crate) fn on_unlock_user(self: &Arc<Self>, user: u32) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
            "StorageManagerService", &format!("onUnlockUser {user}"));
        if user != 0 {
            return Err(boundary("Storage non-system onUnlockUser media-shared-parent branch is not paired"));
        }
        let sink = lock_unpoisoned(&self.state.fields).session_sink.clone()
            .ok_or_else(|| boundary("StorageSessionController source is unavailable"))?;
        enum Caught { Original(String), OriginalThrowable, LegacyBinder(String) }
        let mut caught = None;
        // All three original calls share one catch(Exception). A caught Session failure
        // skips both IPCs; any already stored provider/appId prefix remains published.
        let result = (|| -> Result<(), CallbackFailure> {
            use super::super::storage_session_controller::StorageSessionUnlockFailure;
            match sink.on_unlock_user(user) {
                Ok(()) => (),
                Err(StorageSessionUnlockFailure::Exception { original, message }) => {
                    caught = Some(Caught::Original(message));
                    return Err(original);
                }
                Err(StorageSessionUnlockFailure::Original(error)) => {
                    if native_framework::native_throwable_sdk::is_exception(&error) {
                        caught = Some(Caught::OriginalThrowable);
                    }
                    return Err(error);
                }
                Err(StorageSessionUnlockFailure::Failure(error)) => return Err(error),
            }
            let bridge = lock_unpoisoned(&self.state.fields).bridge.clone()
                .ok_or_else(|| boundary("Storage original vold observer is unavailable"))?;
            // Zero selects the original nullable Binder field, without reset/generation gates.
            let mut exception = 0;
            let result = match bridge.on_user_started(0, user, &mut exception) {
                Ok(()) => {
                    exception = 0;
                    bridge.storaged_on_user_started(0, user, &mut exception).map(|_| ())
                }
                Err(error) => Err(error),
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    if exception == 1 { caught = Some(Caught::LegacyBinder(error.message.clone())); }
                    Err(CallbackFailure::new(error.mutation_error()))
                }
            }
        })();
        if let Err(error) = result {
            match caught {
                Some(Caught::Original(message)) => {
                    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&error)
                        else { return Err(error); };
                    // CoreOj Throwable and all callbacks remain resident; transfer the retained
                    // same cause, not a reconstructed class/message or an APP callback lease.
                    unsafe { native_framework::native_log_wtf::wtf_exception(
                        native_framework::native_log_wtf::SYSTEM, "StorageManagerService", &message, cause) }
                        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                }
                Some(Caught::OriginalThrowable) => {
                    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&error)
                        else { return Err(error); };
                    unsafe { native_framework::native_log_wtf::wtf_throwable(
                        native_framework::native_log_wtf::SYSTEM,
                        Some(&"StorageManagerService".to_utf16_vec()), cause, true) }?;
                }
                Some(Caught::LegacyBinder(message)) => {
                    // The bridge has positive Exception facts; its richer legacy Throwable
                    // readout remains unavailable, never fabricated from diagnostic text.
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM,
                        "StorageManagerService", &message, None);
                }
                None => return Err(error),
            }
        }
        posted(post_complete_unlock_user(&self.state, &self.commands, user))
        // The positive remount-on-unlock flag is only issued by the still-unpaired user-switch
        // path. No User0 initial unlock fabricates that flag or claims remount completion.
    }
}

fn complete_unlock_user(
    state: &Arc<VoldState>,
    commands: &TypedHandler<StorageVoldCommand>,
    user: u32,
) -> Result<(), CallbackFailure> {
        // onKeyguardStateChanged(false) precedes even the duplicate-user guard. False
        // short-circuits KeyguardManager.isDeviceSecure, exactly as the original.
        let changed = {
            let mut state = lock_unpoisoned(&state.fields);
            let changed = state.secure_keyguard_showing;
            state.secure_keyguard_showing = false;
            changed
        };
        if changed {
            posted(commands.send(StorageVoldCommand::SecureKeyguardStateChanged(false),
                MessageOptions { what: 17, ..Default::default() }))?;
        }
        let _m_lock = state.monitor.enter();
        if lock_unpoisoned(&state.fields).system_unlocked_users.contains(&user) {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "StorageManagerService", &format!("completeUnlockUser called for already unlocked user:{user}"));
            return Ok(());
        }
        let mut index = 0;
        loop {
            // Original live mVolumes.size/valueAt, not a frozen whole-array clone. Retain the
            // selected original VolumeInfo before any Context/Binder admission or callback.
            let next = {
                let state = lock_unpoisoned(&state.fields);
                state.volumes.volume_order.get(index).map(|id| (id.clone(),
                    state.volumes.by_id.get(id).expect("VolumeInfo order retains entry").clone()))
            };
            let Some((id, volume)) = next else { break; };
            index += 1;
            let visible_readable = {
                let fields = lock_unpoisoned(&volume.0);
                fields.mount_user_id == Some(user as i32)
                    && matches!(fields.volume_type,
                        Some(VOLUME_TYPE_PUBLIC | VOLUME_TYPE_STUB | VOLUME_TYPE_EMULATED))
                    && fields.mount_flags & (MOUNT_FLAG_VISIBLE_FOR_READ | MOUNT_FLAG_VISIBLE_FOR_WRITE) != 0
                    && matches!(fields.volume_state, Some(2 | 3))
            };
            if !visible_readable { continue; }
            let (context, executor, callbacks) = {
                let state = lock_unpoisoned(&state.fields);
                (state.context.clone(), state.main_executor.clone(), state.callbacks.clone())
            };
            let manager = context.storage_manager(executor).map_err(boundary)?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let fields = lock_unpoisoned(&volume.0).clone();
            let user_volume = manager.build_storage_volume(FrameworkVolumeBuildFacts {
                description: FrameworkVolumeDescriptionFacts {
                    id: id.clone(), fs_uuid: fields.fs_uuid.clone(), fs_type: fields.fs_type.clone(),
                },
                volume_type: fields.volume_type.ok_or_else(||
                    boundary("original VolumeInfo constructor type is unavailable"))?,
                volume_state: fields.volume_state.unwrap_or(0), mount_flags: fields.mount_flags,
                path: fields.path, user_id: user as i32, report_unmounted: false,
                volume: Arc::new(ReturnedVolumeInfo { id, volume: volume.clone() }),
            })?;
            let path = user_volume.path.as_utf16().to_vec();
            posted(unlock_events(commands).send(Event::Volume { state: state.clone(), volume: user_volume },
                MessageOptions { what: 6, ..Default::default() }))?;
            // Read the original VolumeInfo state again after buildStorageVolume's callbacks.
            let environment = volume_environment_state(
                lock_unpoisoned(&volume.0).volume_state.unwrap_or(0)).to_owned();
            callbacks.notify_storage_state(path, environment.clone(), environment)?;
        }
        // Only the complete loop publishes this original ordered set member. A prior failure
        // keeps all already queued broadcasts/callbacks, but does not forge completion.
        lock_unpoisoned(&state.fields).system_unlocked_users.push(user);
        Ok(())
    }
