// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityOptions.java
// Copyright (C) 2012 The Android Open Source Project

//! ActivityOptions.toBundle/fromBundle for Home and task launches.
use super::{default_fields, ActivityOptions, ActivityOptionsReference};
use binder::binder_impl::{BorrowedParcel, Parcel};
use binder::{StatusCode, SpIBinder};
use super::Snapshot;
use crate::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue, ScalarValue, StorageSessionParcelable,
    SyncIntReadError};
use native_handler_runtime::CallbackFailure;
use crate::native_remote_animation::RemoteAnimationAdapter;
use crate::native_remote_transition::RemoteTransition;
use std::sync::{Arc, Mutex};

const BAL: &str = "android.pendingIntent.backgroundActivityAllowed";
const BAL_PERMISSION: &str = "android.pendingIntent.backgroundActivityAllowedByPermission";
const DISPLAY: &str = "android.activity.launchDisplayId";
const DISPLAY_AREA: &str = "android.activity.launchTaskDisplayAreaToken";
const WINDOWING: &str = "android.activity.windowingMode";
const ACTIVITY_TYPE: &str = "android.activity.activityType";
const SPLASH: &str = "android.activity.splashScreenStyle";
const BUBBLE: &str = "android.activity.launchTypeBubble";
const DISMISS_KEYGUARD: &str = "android.activity.dismissKeyguard";
const CREATOR_BAL: &str = "android.activity.pendingIntentCreatorBackgroundActivityStartMode";
const FREEZE: &str = "android.activity.freezeRecentTasksReordering";
const TRANSIENT_LAUNCH: &str = "android.activity.transientLaunch";
const DISABLE_STARTING: &str = "android.activity.disableStarting";
const COOKIE: &str = "android.activity.launchCookie";
const ROOT_TASK: &str = "android.activity.launchRootTaskToken";
const DISALLOW_ENTER_PIP: &str = "android:activity.disallowEnterPictureInPictureWhileLaunching";
const ANIMATION_TYPE: &str = "android:activity.animType";
const REMOTE_ADAPTER: &str = "android:activity.remoteAnimationAdapter";
const REMOTE_TRANSITION: &str = "android:activity.remoteTransition";
const ADAPTER_CLASS: &str = "android.view.RemoteAnimationAdapter";
const TRANSITION_CLASS: &str = "android.window.RemoteTransition";
/// Animation type set by ActivityOptions.makeRemoteAnimation.
pub const ANIM_REMOTE_ANIMATION: i32 = 13;

/// Parses only direct app launch keys approved by the ATMS preflight.
pub fn snapshot_from_bundle(bundle: &Bundle) -> Result<Snapshot, String> {
    let mut snapshot = Snapshot {
        background_activity_launch_allowed: None,
        splash_screen_style: 0,
    };
    for (key, value) in bundle
        .scalar_entries()
        .map_err(|error| format!("ActivityOptions Bundle: {error:?}"))?
    {
        match (key.as_str(), value) {
            (SPLASH, ScalarValue::Integer(style)) => {
                snapshot.splash_screen_style = style;
            }
            (BAL, ScalarValue::Boolean(allowed)) => {
                snapshot.background_activity_launch_allowed = Some(allowed);
            }
            _ => return Err(format!("unadmitted ActivityOptions key or value: {key}")),
        }
    }
    Ok(snapshot)
}

impl ActivityOptionsReference {
    /// Original ActivityOptions.abort for the existing basic and remote options.
    /// These constructors never assign mAnimationStartedListener. Custom and
    /// thumbnail constructors have separate listener arguments.
    pub fn abort(&self) -> Result<(), CallbackFailure> {
        let animation_type = self.0.lock().unwrap_or_else(|error| error.into_inner()).animation_type;
        match animation_type {
            -1 | 0 | ANIM_REMOTE_ANIMATION => Ok(()),
            _ => Err(unpaired("ActivityOptions.abort needs the custom or thumbnail animation listener")),
        }
    }

    /// SafeActivityOptions checks the actual caller's permission for this field.
    pub fn disable_starting_window(&self) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).disable_starting_window
    }

    /// Whether to freeze the order of the task list for a quick-switch session.
    pub fn freeze_recent_tasks_reordering(&self) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).freeze_recent_tasks_reordering
    }

    /// Original ActivityOptions.getTransientLaunch on the decoded options.
    pub fn transient_launch(&self) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).transient_launch
    }

    /// Retains the launch cookie from the original options.
    pub fn launch_cookie(&self) -> Option<SpIBinder> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).launch_cookie.clone()
    }

    /// Retains the selected root's original WindowContainerToken binder.
    pub fn launch_root_task(&self) -> Option<SpIBinder> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).launch_root_task.clone()
    }

    /// Whether launching this task should suppress automatic entry into picture-in-picture.
    pub fn disallow_enter_picture_in_picture_while_launching(&self) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
            .disallow_enter_picture_in_picture_while_launching
    }

    /// Original adapter, retaining its actual Binder runner and calling identity field.
    pub fn remote_animation_adapter(&self) -> Option<Arc<RemoteAnimationAdapter>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).remote_animation.clone()
    }

    /// Original remote transition supplied by the caller for the task switch.
    pub fn remote_transition(&self) -> Option<Arc<RemoteTransition>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).remote_transition.clone()
    }

    /// ActivityRecord.takeOptions removes remote endpoints before giving options to the app.
    pub fn strip_remote_endpoints(&self) {
        let (animation, transition) = {
            let mut fields = self.0.lock().unwrap_or_else(|error| error.into_inner());
            (fields.remote_animation.take(), fields.remote_transition.take())
        };
        drop(animation);
        drop(transition);
    }
}

fn parcel_failure(error: StatusCode) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(error.into())
}
fn unpaired(detail: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, detail))
}
fn integer(bundle: &Bundle, key: &str, default: i32) -> Result<i32, CallbackFailure> {
    bundle.sync_get_int(key, default).map_err(|error| match error {
        SyncIntReadError::Parcel(error) => parcel_failure(error),
        SyncIntReadError::Output(error) => error.into_callback_failure(),
    })
}

/// Captures the fields used by one toBundle. Parcelable writers run after releasing the
/// options monitor, including a logical remote's first publication of its native Binder.
pub(super) struct LaunchOptionsFields {
    component: crate::native_component_options::State,
    animation: i32,
    display: i32,
    windowing: i32,
    kind: i32,
    splash: i32,
    bubble: bool,
    dismiss: bool,
    creator_bal: i32,
    freeze: bool,
    transient_launch: bool,
    disable_starting: bool,
    cookie: Option<SpIBinder>,
    token: Option<SpIBinder>,
    root_task: Option<SpIBinder>,
    disallow_enter_pip: bool,
    remote_animation: Option<Arc<RemoteAnimationAdapter>>,
    remote_transition: Option<Arc<RemoteTransition>>,
}

impl LaunchOptionsFields {
    pub(super) fn capture(fields: &ActivityOptions) -> Self {
        Self {
            component: fields.component, animation: fields.animation_type,
            display: fields.launch_display_id, windowing: fields.launch_windowing_mode,
            kind: fields.launch_activity_type, splash: fields.splash_screen_style,
            bubble: fields.launched_from_bubble, dismiss: fields.dismiss_keyguard,
            creator_bal: fields.pending_intent_creator_background_activity_start_mode,
            freeze: fields.freeze_recent_tasks_reordering, transient_launch: fields.transient_launch,
            disable_starting: fields.disable_starting_window,
            cookie: fields.launch_cookie.clone(), token: fields.launch_task_display_area.clone(), root_task: fields.launch_root_task.clone(),
            disallow_enter_pip: fields.disallow_enter_picture_in_picture_while_launching,
            remote_animation: fields.remote_animation.clone(), remote_transition: fields.remote_transition.clone(),
        }
    }

    pub(super) fn to_bundle(&self) -> Result<Bundle, CallbackFailure> {
        write_launch_fields(self)
    }
}

/// Original toBundle's key conditions on this same admitted options object.
pub fn to_launch_bundle(options: &ActivityOptionsReference) -> Result<Bundle, CallbackFailure> {
    let snapshot = LaunchOptionsFields::capture(&options.0.lock().unwrap_or_else(|error| error.into_inner()));
    snapshot.to_bundle()
}

fn write_launch_fields(fields: &LaunchOptionsFields) -> Result<Bundle, CallbackFailure> {
    if !matches!(fields.animation, -1 | 0 | ANIM_REMOTE_ANIMATION) {
        return Err(unpaired("ActivityOptions launch Bundle animation type is not paired"));
    }
    let animation_body = fields.remote_animation.as_ref().map(|animation| {
        let mut parcel = Parcel::new();
        animation.write_body(&mut parcel.borrowed())?;
        Ok::<_, CallbackFailure>(parcel)
    }).transpose()?;
    let transition_body = fields.remote_transition.as_ref().map(|transition| {
        let mut parcel = Parcel::new();
        transition.write(&mut parcel.borrowed())?;
        Ok::<_, CallbackFailure>(parcel)
    }).transpose()?;
    let append_animation = |target: &mut BorrowedParcel<'_>| append_body(target, animation_body.as_ref());
    let append_transition = |target: &mut BorrowedParcel<'_>| append_body(target, transition_body.as_ref());
    let &LaunchOptionsFields { component, animation, display, windowing, kind, splash, bubble, dismiss,
        creator_bal, freeze, transient_launch, disable_starting, ref cookie, ref token, ref root_task,
        disallow_enter_pip, .. } = fields;
    let mut entries = Vec::new();
    if let Some(allowed) = component.bal_allowed() {
        entries.push(BundleWriteEntry { key: BAL,
            value: BundleWriteValue::Boolean(allowed) });
    }
    if component.bal_allowed_by_permission {
        entries.push(BundleWriteEntry { key: BAL_PERMISSION, value: BundleWriteValue::Boolean(true) });
    }
    if display != -1 { entries.push(BundleWriteEntry { key: DISPLAY,
        value: BundleWriteValue::Integer(display) }); }
    if let Some(token) = token.as_ref() {
        entries.push(BundleWriteEntry { key: DISPLAY_AREA, value: BundleWriteValue::BinderParcelable {
            class_name: "android.window.WindowContainerToken", binder: token } });
    }
    if windowing != 0 { entries.push(BundleWriteEntry { key: WINDOWING,
        value: BundleWriteValue::Integer(windowing) }); }
    if kind != 0 { entries.push(BundleWriteEntry { key: ACTIVITY_TYPE,
        value: BundleWriteValue::Integer(kind) }); }
    if bubble { entries.push(BundleWriteEntry { key: BUBBLE, value: BundleWriteValue::Boolean(true) }); }
    if dismiss { entries.push(BundleWriteEntry { key: DISMISS_KEYGUARD,
        value: BundleWriteValue::Boolean(true) }); }
    if splash != 0 { entries.push(BundleWriteEntry { key: SPLASH,
        value: BundleWriteValue::Integer(splash) }); }
    if creator_bal != 0 { entries.push(BundleWriteEntry { key: CREATOR_BAL,
        value: BundleWriteValue::Integer(creator_bal) }); }
    if freeze {
        entries.push(BundleWriteEntry { key: FREEZE, value: BundleWriteValue::Boolean(true) });
    }
    if transient_launch {
        entries.push(BundleWriteEntry { key: TRANSIENT_LAUNCH, value: BundleWriteValue::Boolean(true) });
    }
    if disable_starting {
        entries.push(BundleWriteEntry { key: DISABLE_STARTING, value: BundleWriteValue::Boolean(true) });
    }
    if let Some(cookie) = cookie.as_ref() {
        entries.push(BundleWriteEntry { key: COOKIE, value: BundleWriteValue::Binder(cookie) });
    }
    if let Some(token) = root_task.as_ref() {
        entries.push(BundleWriteEntry { key: ROOT_TASK, value: BundleWriteValue::BinderParcelable {
            class_name: "android.window.WindowContainerToken", binder: token,
        }});
    }
    if disallow_enter_pip {
        entries.push(BundleWriteEntry { key: DISALLOW_ENTER_PIP, value: BundleWriteValue::Boolean(true) });
    }
    if animation != -1 {
        entries.push(BundleWriteEntry { key: ANIMATION_TYPE, value: BundleWriteValue::Integer(animation) });
    }
    if animation_body.is_some() {
        entries.push(BundleWriteEntry { key: REMOTE_ADAPTER, value: BundleWriteValue::Parcelable {
            class_name: ADAPTER_CLASS, write: &append_animation,
        }});
    }
    if transition_body.is_some() {
        entries.push(BundleWriteEntry { key: REMOTE_TRANSITION, value: BundleWriteValue::Parcelable {
            class_name: TRANSITION_CLASS, write: &append_transition,
        }});
    }
    Bundle::from_original_typed_entries(&entries)
}

fn append_body(target: &mut BorrowedParcel<'_>, body: Option<&Parcel>) -> Result<(), StatusCode> {
    let body = body.ok_or(StatusCode::BAD_VALUE)?;
    target.append_from(body, 0, body.get_data_size())
}

/// Original constructor from a received non-null Bundle; a null Bundle is handled by
/// ActivityOptions.fromBundle before this call. No unsupported option is silently erased.
pub fn from_launch_bundle(bundle: &Bundle) -> Result<ActivityOptionsReference, CallbackFailure> {
    read_launch_fields(bundle, false)
}

/// Recent-task activation carries the remote endpoints to SafeActivityOptions for permission checks.
pub fn from_recents_launch_bundle(bundle: &Bundle) -> Result<ActivityOptionsReference, CallbackFailure> {
    read_launch_fields(bundle, true)
}

/// WOC's transient Recents fast-path predicate over the original options Bundle.
pub fn transient_launch_requested(bundle: &Bundle) -> Result<bool, CallbackFailure> {
    bundle.sync_get_boolean(TRANSIENT_LAUNCH, false).map_err(parcel_failure)
}

fn read_launch_fields(bundle: &Bundle, allow_remote: bool) -> Result<ActivityOptionsReference, CallbackFailure> {
    if bundle.parcelled_keys().map_err(parcel_failure)?.iter().any(|key|
        !matches!(key.as_deref(), Some(BAL | BAL_PERMISSION | DISPLAY | DISPLAY_AREA |
            WINDOWING | ACTIVITY_TYPE | BUBBLE | SPLASH | DISMISS_KEYGUARD | CREATOR_BAL |
            FREEZE | TRANSIENT_LAUNCH | DISABLE_STARTING | COOKIE | ROOT_TASK | DISALLOW_ENTER_PIP))
        && !(allow_remote && matches!(key.as_deref(), Some(ANIMATION_TYPE | REMOTE_ADAPTER | REMOTE_TRANSITION)))) {
        return Err(unpaired("ActivityOptions launch Bundle contains unsupported launch options"));
    }
    let mut fields = default_fields();
    if bundle.sync_contains_key(BAL).map_err(parcel_failure)? {
        fields.component.set_bal(bundle.sync_get_boolean(BAL, false)
            .map_err(parcel_failure)?);
    }
    fields.component.bal_allowed_by_permission = bundle.sync_get_boolean(BAL_PERMISSION, false)
        .map_err(parcel_failure)?;
    // All other constructor keys absent in this admitted owner retain their original
    // defaults, not values inferred from this launch's display/user or selected Activity.
    fields.launch_display_id = integer(bundle, DISPLAY, -1)?;
    fields.launch_task_display_area = read_window_container_token(bundle, DISPLAY_AREA)?;
    fields.launch_windowing_mode = integer(bundle, WINDOWING, 0)?;
    fields.launch_activity_type = integer(bundle, ACTIVITY_TYPE, 0)?;
    fields.launched_from_bubble = bundle.sync_get_boolean(BUBBLE, false).map_err(parcel_failure)?;
    fields.splash_screen_style = integer(bundle, SPLASH, 0)?;
    fields.dismiss_keyguard = bundle.sync_get_boolean(DISMISS_KEYGUARD, false).map_err(parcel_failure)?;
    fields.pending_intent_creator_background_activity_start_mode = integer(bundle, CREATOR_BAL, 0)?;
    fields.freeze_recent_tasks_reordering = bundle.sync_get_boolean(FREEZE, false).map_err(parcel_failure)?;
    fields.transient_launch = transient_launch_requested(bundle)?;
    fields.disable_starting_window = bundle.sync_get_boolean(DISABLE_STARTING, false).map_err(parcel_failure)?;
    fields.launch_cookie = bundle.get_binder(COOKIE)?;
    fields.launch_root_task = read_window_container_token(bundle, ROOT_TASK)?;
    fields.disallow_enter_picture_in_picture_while_launching = bundle
        .sync_get_boolean(DISALLOW_ENTER_PIP, false).map_err(parcel_failure)?;
    fields.animation_type = integer(bundle, ANIMATION_TYPE, -1)?;
    if !matches!(fields.animation_type, -1 | 0 | ANIM_REMOTE_ANIMATION) {
        return Err(unpaired("ActivityOptions launch Bundle animation type is not paired"));
    }
    fields.remote_animation = read_parcelable(bundle, REMOTE_ADAPTER, ADAPTER_CLASS,
        RemoteAnimationAdapter::read_body)?;
    fields.remote_transition = read_parcelable(bundle, REMOTE_TRANSITION, TRANSITION_CLASS,
        |parcel| Ok(Arc::new(RemoteTransition::read(parcel)?)))?;
    Ok(ActivityOptionsReference(Arc::new(Mutex::new(fields))))
}

fn read_parcelable<T>(bundle: &Bundle, key: &str, class: &str,
    read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T, CallbackFailure>)
    -> Result<Option<T>, CallbackFailure> {
    match bundle.parcelable_body_for_class(key, class).map_err(parcel_failure)? {
        StorageSessionParcelable::Value(body) => body.as_ref().map(|parcel| read(parcel.borrowed_ref())).transpose(),
        StorageSessionParcelable::TypeWarning => Err(unpaired("ActivityOptions remote animation Bundle typeWarning is not paired")),
    }
}

fn read_window_container_token(bundle: &Bundle, key: &str) -> Result<Option<SpIBinder>, CallbackFailure> {
    match bundle.parcelable_body_for_class(key, "android.window.WindowContainerToken")
        .map_err(parcel_failure)? {
        StorageSessionParcelable::Value(None) => Ok(None),
        StorageSessionParcelable::Value(Some(body)) => {
            let token = native_binder_death::proxy::read_strong_binder(body.borrowed_ref());
            // A present WindowContainerToken with null internal interface needs its
            // later original dereference, distinct from an absent Parcelable.
            token.map(Some).ok_or_else(|| unpaired(
                "WindowContainerToken null internal interface in ActivityOptions is not paired"))
        }
        StorageSessionParcelable::TypeWarning => Err(unpaired(
            "ActivityOptions WindowContainerToken Bundle typeWarning is not paired")),
    }
}
