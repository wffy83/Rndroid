// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PipMediaController.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PipMediaController construction, escaped receiver and initial no-active-session delivery.
use crate::display_layout::context_resources;
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Context, IntentFilter, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_remote_action_sdk::RemoteAction;
use once_cell::sync::OnceCell;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, Weak},
};
mod resources {
    include!(concat!(env!("OUT_DIR"), "/pip_media_resource_ids.rs"));
}
const ACTIONS: [&str; 4] = [
    "com.android.wm.shell.pip.PLAY",
    "com.android.wm.shell.pip.PAUSE",
    "com.android.wm.shell.pip.NEXT",
    "com.android.wm.shell.pip.PREV",
];
/// SAME Media object, registered before its action/manager final constructor assignments.
pub struct PipMediaController {
    context: InwardApplicationContext,
    main_handler: Handler,
    _executor: HandlerExecutor,
    receiver: NativeBroadcastReceiverObject,
    pause: OnceCell<RemoteAction>,
    play: OnceCell<RemoteAction>,
    next: OnceCell<RemoteAction>,
    previous: OnceCell<RemoteAction>,
    _manager: OnceCell<native_context_sdk::MediaSessionManager>,
    // Original mMediaController is null until actual resolved-active-session producer assigns it.
    // No active-session producer/getter is manufactured by this constructor component.
    controller: Mutex<Option<native_application_abi::LocalFieldValue>>,
    _action_listeners: Mutex<Vec<native_application_abi::LocalFieldValue>>,
    _metadata_listeners: Mutex<Vec<native_application_abi::LocalFieldValue>>,
    _token_listeners: Mutex<Vec<native_application_abi::LocalFieldValue>>,
    source: SourceBinding,
}
struct MediaReceiver(Weak<PipMediaController>);
struct RegistrationRoot {
    _owner: Arc<PipMediaController>,
    _source: SharedReference,
}
impl NativeBroadcastReceiver for MediaReceiver {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(retired)?;
        let source = owner.source.rooted_shared().ok_or_else(retired)?;
        let root = Arc::new(RegistrationRoot {
            _owner: owner,
            _source: source,
        });
        Ok(Some(unsafe { Reference::from_raw_parts(
            Arc::into_raw(root).cast(),
            retain,
            release,
        ) }))
    }
    fn on_receive(
        &self,
        _receiver: &NativeBroadcastReceiverObject,
        _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _outer: &Reference,
    ) -> Result<(), ReceiverCallbackError> {
        let owner = self
            .0
            .upgrade()
            .ok_or_else(|| ReceiverCallbackError::Original(retired()))?;
        let absent = owner
            .controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none();
        if absent {
            return Ok(());
        } // Original guard, no transport lookup or action when no active controller.
        Err(ReceiverCallbackError::Diagnostic(
            "PipMediaController active MediaController transport is not paired".into(),
        ))
    }
}
impl PipMediaController {
    /// Original receiver field initializer -> Context/Handler/HandlerExecutor -> registration -> four actions -> manager.
    pub fn new(
        context: InwardApplicationContext,
        main_handler: Handler,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same: &Weak<Self>| Self {
            receiver: NativeBroadcastReceiverObject::new_with_source(
                "com.android.wm.shell.pip.PipMediaController$1",
                Box::new(MediaReceiver(same.clone())),
                Some(source.reference()),
            ),
            context,
            _executor: HandlerExecutor::new(&main_handler),
            main_handler,
            pause: OnceCell::new(),
            play: OnceCell::new(),
            next: OnceCell::new(),
            previous: OnceCell::new(),
            _manager: OnceCell::new(),
            controller: Mutex::new(None),
            _action_listeners: Mutex::new(Vec::new()),
            _metadata_listeners: Mutex::new(Vec::new()),
            _token_listeners: Mutex::new(Vec::new()),
            source,
        });
        {
            let app = owner.context.rooted()?;
            let sdk = Context::from_borrowed(app.as_abi());
            let mut filter = IntentFilter::default();
            for action in ACTIONS {
                filter.add_action(action);
            }
            sdk.register_receiver_for_all_users(
                &owner.receiver,
                ReceiverRegistrationSpec {
                    filter,
                    required_permission: Some("com.android.systemui.permission.SELF".into()),
                    flags: 2,
                },
                Some(&owner.main_handler),
            )
            .map_err(native_context_sdk::Error::into_callback_failure)?;
            let pause = owner.default_action(
                resources::PIP_PAUSE,
                resources::PIP_IC_PAUSE_WHITE,
                ACTIONS[1],
            )?;
            assert!(
                owner.pause.set(pause).is_ok(),
                "original pause assignment once"
            );
            let play = owner.default_action(
                resources::PIP_PLAY,
                resources::PIP_IC_PLAY_ARROW_WHITE,
                ACTIONS[0],
            )?;
            assert!(
                owner.play.set(play).is_ok(),
                "original play assignment once"
            );
            let next = owner.default_action(
                resources::PIP_SKIP_TO_NEXT,
                resources::PIP_IC_SKIP_NEXT_WHITE,
                ACTIONS[2],
            )?;
            assert!(
                owner.next.set(next).is_ok(),
                "original next assignment once"
            );
            let previous = owner.default_action(
                resources::PIP_SKIP_TO_PREV,
                resources::PIP_IC_SKIP_PREVIOUS_WHITE,
                ACTIONS[3],
            )?;
            assert!(
                owner.previous.set(previous).is_ok(),
                "original previous assignment once"
            );
            let manager = sdk
                .media_session_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            assert!(
                owner._manager.set(manager).is_ok(),
                "original final manager assignment once"
            );
        }
        Ok(owner)
    }
    fn default_action(
        &self,
        title_id: u32,
        icon_id: u32,
        action: &str,
    ) -> Result<RemoteAction, CallbackFailure> {
        let app = self.context.rooted()?;
        let sdk = Context::from_borrowed(app.as_abi());
        // Original getString -> new Intent(action) -> setPackage(getPackageName) -> Icon -> PI -> RemoteAction.
        let title = context_resources(&sdk)?
            .string(title_id)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        let package = sdk.package_name();
        let icon = native_icon_sdk::Icon::create_resource(Some(sdk.as_abi()), icon_id as i32)?;
        let intent = native_context_sdk::get_broadcast_update_current_packaged_action(
            sdk.as_abi(),
            0,
            Some(action),
            Some(&package),
        )?;
        let title: Vec<_> = title.encode_utf16().collect();
        RemoteAction::new(Some(&icon), Some(&title), Some(&title), intent.as_ref())
    }
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RegistrationRoot>());
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RegistrationRoot>()));
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::NotConnected,
        "PipMediaController actual source retired",
    ))
}
