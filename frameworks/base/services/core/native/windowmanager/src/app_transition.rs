// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original AppTransition field initializers and reached constructor body.
//! The same ordered listeners and Handler timeout used by DisplayContent launch.

use crate::window_manager::app_transition_notifier::AppTransitionNotifier;
use crate::window_manager::display_content::{DisplayContent, FixedRotationTransitionListener};
use crate::window_manager::display_policy_app_transition_listener::DisplayPolicyAppTransitionListener;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler,
    HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_phone_window_manager::PolicyAppTransitionListener;
use native_framework::native_rect::Rect;
use native_framework::native_system_resources_client::styleables;
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::RustThreadPool as ThreadPool;
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::FixedThreadPool as ThreadPool;
use native_framework::native_transition_animation::TransitionAnimation;
use once_cell::sync::OnceCell;
use std::any::Any;
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::sync::{Arc, Mutex, Weak};

type AnyError = Box<dyn Error + Send + Sync>;
const TAG: &str = "WindowManager"; // TAG_WITH_CLASS_NAME is false in this tree.
const TRANSIT_OLD_UNSET: i32 = -1;

fn transition_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
}

// One callback identity is reused for removeCallbacks and every original post.
struct TimeoutRunnable;
impl TypedEventDispatcher<Arc<AppTransition>> for TimeoutRunnable {
    fn dispatch(&self, owner: Arc<AppTransition>) {
        self.try_dispatch(owner).expect("AppTransition timeout callback failed");
    }
    fn try_dispatch(&self, owner: Arc<AppTransition>) -> Result<(), CallbackFailure> {
        let service = owner.service.get().and_then(Weak::upgrade)
            .ok_or_else(|| transition_failure("AppTransition.mService released"))?;
        let global = service.global_lock_for_animator()?;
        global.with_lock(|| {
            let display = owner.display_content.get().and_then(Weak::upgrade);
            let Some(display) = display else { return Ok(()); };
            let mut index = 0;
            loop {
                let listener = owner.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .listeners.get(index).cloned();
                let Some(listener) = listener else { break; };
                if let AppTransitionListenerIdentity::FixedRotation(listener) = listener {
                    listener.on_app_transition_timeout_locked()?;
                }
                // Other registered classes inherit the empty timeout callback.
                index += 1;
            }
            if owner.is_transition_set() || display.has_app_transition_participants()? {
                owner.set_state(3)?; // APP_STATE_TIMEOUT
                service.perform_surface_placement_locked()?;
            }
            Ok(())
        })
    }
}

#[derive(Clone)]
enum AppTransitionListenerIdentity {
    ActivityManager(Arc<AppTransitionNotifier>),
    FixedRotation(Arc<FixedRotationTransitionListener>),
    DisplayPolicy(Arc<DisplayPolicyAppTransitionListener>),
    PhonePolicy(Arc<PolicyAppTransitionListener>),
}

#[allow(dead_code)]
struct AppTransitionInitialFields {
    next_app_transition_requests: Vec<i32>,
    next_app_transition_flags: i32,
    next_app_transition_animations_specs: BTreeMap<i32, Arc<dyn Any + Send + Sync>>,
    tmp_rect: Rect,
    app_transition_state: i32,
    next_app_transition_type: i32,
    next_app_transition_override_requested: bool,
    fetching_app_transition_specs: bool,
    last_used_app_transition: i32,
    last_opening_app: Option<String>,
    last_closing_app: Option<String>,
    last_changing_app: Option<String>,
    // The original listener list is initially empty. Registration appends the
    // exact WMS/DisplayContent listener Arcs in the following constructor slots.
    listeners: Vec<AppTransitionListenerIdentity>,
    default_executor: ThreadPool,
    timeout: CallbackToken,
}

/// One final AppTransition identity, allocated before its field initializers.
#[allow(dead_code)]
pub(in crate::window_manager) struct AppTransition {
    fields: Mutex<AppTransitionInitialFields>,
    context: OnceCell<NativeApplicationContext>,
    service: OnceCell<Weak<WindowManagerService>>,
    handler: OnceCell<Handler>,
    display_content: OnceCell<Weak<DisplayContent>>,
    transition_animation: OnceCell<TransitionAnimation>,
    grid_layout_recents_enabled: OnceCell<bool>,
    default_window_animation_style_res_id: OnceCell<i32>,
}

impl AppTransition {
    /// Original loadAnimationAttr delegates resource selection to this same
    /// per-display TransitionAnimation. No second AttributeCache/Theme is kept.
    pub(in crate::window_manager) fn load_window_animation_attr(&self,
        params: &native_framework::native_window_manager_layout_params::WindowAttributes,
        attr: usize) -> Result<Option<Arc<native_framework::native_view_animation::Animation>>, CallbackFailure> {
        let transition = self.transition_animation.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match transition.app_animation_attr_resource(Some(params), attr as i32, 0)? {
            Some(selected) => transition.load_selected_animation(&selected),
            None => Ok(None),
        }
    }

    /// Original live ascending listener loop. Drop the member borrow before
    /// each virtual callback, retaining that same listener until it returns.
    pub(in crate::window_manager) fn notify_app_transition_finished_locked(&self, token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .listeners.get(index).cloned();
            let Some(listener) = listener else { return Ok(()); };
            match listener {
                AppTransitionListenerIdentity::ActivityManager(listener) =>
                    listener.on_app_transition_finished_locked(token)?,
                AppTransitionListenerIdentity::FixedRotation(listener) =>
                    listener.on_app_transition_finished_locked(token)?,
                AppTransitionListenerIdentity::DisplayPolicy(listener) =>
                    listener.on_finished().map_err(|error| match error {
                        HandlerError::CallbackFailed(original) => original,
                        error => CallbackFailure::new(error),
                    })?,
                AppTransitionListenerIdentity::PhonePolicy(listener) => listener.on_finished(token)?,
            }
            index += 1;
        }
    }

    pub(in crate::window_manager) fn contains_transit_request(&self, request: i32) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_app_transition_requests.contains(&request)
    }
    pub(in crate::window_manager) fn first_app_transition(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_app_transition_requests.iter().copied().find(|request|
                *request != 0 && !matches!(*request, 7 | 8 | 9)).unwrap_or(0)
    }
    pub(in crate::window_manager) fn clips_after_app_animation(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        !fields.next_app_transition_requests.contains(&5)
            && !fields.next_app_transition_requests.contains(&7)
            && fields.next_app_transition_type != 8
    }
    pub(in crate::window_manager) fn can_skip_first_app_animation_frame(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.next_app_transition_type != 1 && !fields.next_app_transition_override_requested
            && fields.next_app_transition_type != 7 && fields.next_app_transition_type != 8
            && !fields.next_app_transition_requests.contains(&7)
    }
    pub(in crate::window_manager) fn load_selected_app_animation(&self,
        selected: &native_framework::native_transition_animation::SelectedAnimationResource)
        -> Result<Option<Arc<native_framework::native_view_animation::Animation>>, CallbackFailure> {
        self.transition_animation.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .load_selected_animation(selected)
    }
    pub(in crate::window_manager) fn keyguard_transition(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.next_app_transition_requests.contains(&7) { return 7; }
        let unocclude = fields.next_app_transition_requests.iter().position(|request| *request == 9);
        let occlude = fields.next_app_transition_requests.iter().position(|request| *request == 8);
        if unocclude.is_some() && unocclude < occlude { return 0; }
        if unocclude.is_some() { 9 } else if occlude.is_some() { 8 } else { 0 }
    }
    pub(in crate::window_manager) fn set_last_app_transition(&self, transit: i32,
        opening: Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>,
        closing: Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>,
        changing: Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_used_app_transition = transit;
        let opening = opening.map_or_else(|| Ok("null".to_owned()), |record| record.diagnostic_string())?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_opening_app = Some(opening);
        let closing = closing.map_or_else(|| Ok("null".to_owned()), |record| record.diagnostic_string())?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_closing_app = Some(closing);
        let changing = changing.map_or_else(|| Ok("null".to_owned()), |record| record.diagnostic_string())?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_changing_app = Some(changing);
        Ok(())
    }
    pub(in crate::window_manager) fn app_animation_attr_resource(&self,
        params: Option<&native_framework::native_window_manager_layout_params::WindowAttributes>,
        attr: i32, transit: i32, customize: bool)
        -> Result<Option<native_framework::native_transition_animation::SelectedAnimationResource>, CallbackFailure> {
        let animation = self.transition_animation.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if customize { animation.app_animation_attr_resource(params, attr, transit) }
        else { animation.default_app_animation_attr_resource(attr, transit) }
    }

    pub(in crate::window_manager) fn is_transition_set(&self) -> bool {
        !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_app_transition_requests.is_empty()
    }

    fn update_booster(&self) -> Result<(), CallbackFailure> {
        let service = self.service.get().and_then(Weak::upgrade)
            .ok_or_else(|| transition_failure("AppTransition.mService released"))?;
        // Original needsBoosting evaluates the recents-controller query before the OR.
        let recents_running = service.has_recents_animation_controller();
        let needs_boosting = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !fields.next_app_transition_requests.is_empty()
                || fields.app_transition_state == 1 || fields.app_transition_state == 2
                || recents_running
        };
        crate::window_manager::initialize_class().map_err(transition_failure)?
            .priority_booster().set_app_transition_running(needs_boosting)
            .map_err(CallbackFailure::new)
    }

    fn set_state(&self, state: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_transition_state = state;
        self.update_booster()
    }

    pub(in crate::window_manager) fn set_ready(&self) -> Result<(), CallbackFailure> { self.set_state(1) }

    pub(in crate::window_manager) fn prepare_app_transition(self: &Arc<Self>, transit: i32, flags: i32)
        -> Result<bool, CallbackFailure> {
        let display = self.display_content.get().and_then(Weak::upgrade)
            .ok_or_else(|| transition_failure("AppTransition.mDisplayContent released"))?;
        if display.transition_controller_for_activity_start()?.is_shell_transitions_enabled() {
            return Ok(false);
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.next_app_transition_requests.push(transit);
            fields.next_app_transition_flags |= flags;
        }
        self.update_booster()?;
        let token = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).timeout;
        let handler = self.handler.get().ok_or_else(|| transition_failure("AppTransition.mHandler null"))?;
        handler.remove_callbacks(token, None);
        match handler.typed(Arc::new(TimeoutRunnable)).send_delayed(Arc::clone(self), 5_000,
            MessageOptions { callback_token: Some(token), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => (),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let running = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_transition_state == 2;
        if running { return Ok(false); }
        self.set_state(0)?;
        let mut index = 0;
        loop {
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .listeners.get(index).cloned();
            let Some(listener) = listener else { break; };
            match listener {
                AppTransitionListenerIdentity::DisplayPolicy(listener) => {
                    listener.on_pending().map_err(CallbackFailure::new)?;
                }
                // The ActivityManager, fixed-rotation and PhonePolicy classes do not
                // override AppTransitionListener.onAppTransitionPendingLocked.
                AppTransitionListenerIdentity::ActivityManager(_)
                | AppTransitionListenerIdentity::FixedRotation(_)
                | AppTransitionListenerIdentity::PhonePolicy(_) => (),
            }
            index += 1;
        }
        Ok(true)
    }

    pub(in crate::window_manager) fn is_ready_or_running_for_placement(&self) -> (bool, bool) {
        let state = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_transition_state;
        (state == 1 || state == 3, state == 2)
    }
    pub(in crate::window_manager) fn is_ready(&self) -> bool { self.is_ready_or_running_for_placement().0 }
    pub(in crate::window_manager) fn is_running(&self) -> bool { self.is_ready_or_running_for_placement().1 }
    pub(in crate::window_manager) fn is_timeout(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_transition_state == 3
    }
    pub(in crate::window_manager) fn is_fetching_specs(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fetching_app_transition_specs
    }
    pub(in crate::window_manager) fn set_idle(&self) -> Result<(), CallbackFailure> { self.set_state(0) }
    pub(in crate::window_manager) fn remove_timeout(&self) -> Result<(), CallbackFailure> {
        let token = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).timeout;
        self.handler.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .remove_callbacks(token, None);
        Ok(())
    }
    pub(in crate::window_manager) fn good_to_go(&self, transit: i32,
        opening: Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>) -> Result<i32, CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.next_app_transition_flags = 0;
            fields.next_app_transition_requests.clear();
        }
        self.set_state(2)?;
        let animating = opening.map(|opening| crate::window_manager::display_area::app_transition_animating_container(
            opening.clone() as Arc<dyn crate::window_manager::display_area::DisplayAreaObject>, -1)).transpose()?.flatten();
        let animation = animating.map(|container| container.app_transition_animation()).transpose()?.flatten();
        let start = match &animation {
            Some(animation) => animation.status_bar_transition_start_time()?,
            None => native_framework::native_handler_runtime::uptime_millis() as i64,
        };
        let mut redo = 0;
        let mut index = 0;
        loop {
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .listeners.get(index).cloned();
            let Some(listener) = listener else { break; };
            redo |= match listener {
                AppTransitionListenerIdentity::ActivityManager(_)
                | AppTransitionListenerIdentity::FixedRotation(_) => 0,
                AppTransitionListenerIdentity::DisplayPolicy(listener) =>
                    listener.on_starting(start, 120).map_err(|error| match error {
                        HandlerError::CallbackFailed(original) => original,
                        error => CallbackFailure::new(error),
                    })?,
                AppTransitionListenerIdentity::PhonePolicy(listener) => listener.on_starting(start, 120)?,
            };
            index += 1;
        }
        if animation.is_some() && matches!(transit, 8 | 10 | 16 | 12) {
            let display = self.display_content.get().and_then(Weak::upgrade)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if display.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?
                .should_attach_nav_bar_for_app_transition()
                && !self.service.get().and_then(Weak::upgrade)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .has_recents_animation_controller() {
                return Err(transition_failure("actual NavBarFadeAnimationController sequential animation is not paired"));
            }
        }
        Ok(redo)
    }
    /// clear(true) resets overrides, not running-state or transition requests.
    /// Only the original default override has a producer in this selected path.
    pub(in crate::window_manager) fn clear_animation_override(&self) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.next_app_transition_type = 0;
            fields.next_app_transition_override_requested = false;
            std::mem::take(&mut fields.next_app_transition_animations_specs)
        };
        drop(retired);
    }
    pub(in crate::window_manager) fn has_animation_override(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_app_transition_type != 0
    }
    pub(in crate::window_manager) fn is_idle(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_transition_state == 0
    }
    pub(in crate::window_manager) fn transit_flags(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_app_transition_flags
    }
    /// Runs Java field initializers before the Context/service/Handler/display
    /// assignments and TransitionAnimation constructor, then two live reads.
    pub(in crate::window_manager) fn new(context: NativeApplicationContext,
        service: &Arc<WindowManagerService>, display: &Arc<DisplayContent>)
        -> Result<Arc<Self>, AnyError> {
        let owner = Arc::new(Self {
            fields: Mutex::new(AppTransitionInitialFields {
                next_app_transition_requests: Vec::new(),
                next_app_transition_flags: 0,
                next_app_transition_animations_specs: BTreeMap::new(),
                tmp_rect: Rect::default(),
                app_transition_state: 0,
                next_app_transition_type: 0,
                next_app_transition_override_requested: false,
                fetching_app_transition_specs: false,
                last_used_app_transition: TRANSIT_OLD_UNSET,
                last_opening_app: None, last_closing_app: None, last_changing_app: None,
                listeners: Vec::new(),
                // Executors.newSingleThreadExecutor is an unbounded-LBQ,
                // one-worker TPE. Its worker is not started by construction.
                #[cfg(native_services_image)]
                default_executor: ThreadPool::lbq_with_default_factory(1, 1, 0)
                    .expect("valid one-worker AppTransition executor"),
                #[cfg(not(native_services_image))]
                default_executor: unsafe { ThreadPool::new(1) }
                    .expect("valid one-worker AppTransition executor"),
                timeout: CallbackToken::new(),
            }),
            context: OnceCell::new(),
            service: OnceCell::new(),
            handler: OnceCell::new(),
            display_content: OnceCell::new(),
            transition_animation: OnceCell::new(),
            grid_layout_recents_enabled: OnceCell::new(),
            default_window_animation_style_res_id: OnceCell::new(),
        });
        assert!(owner.context.set(context.clone()).is_ok());
        assert!(owner.service.set(Arc::downgrade(service)).is_ok());
        assert!(owner.handler.set(service.new_app_transition_handler()).is_ok());
        assert!(owner.display_content.set(Arc::downgrade(display)).is_ok());
        let transition = TransitionAnimation::new(context.clone(),
            native_framework::native_protolog_client::wm_debug_anim_enabled(), TAG)?;
        assert!(owner.transition_animation.set(transition).is_ok());
        let grid = native_framework::native_system_properties::get_boolean("ro.recents.grid", false)?;
        assert!(owner.grid_layout_recents_enabled.set(grid).is_ok());
        let mut window_style = context.obtain_styled_attributes_null(&styleables::WINDOW, 0, 0)?;
        let style = window_style.get_resource_id(
            styleables::WINDOW_WINDOWANIMATIONSTYLE, 0)?;
        assert!(owner.default_window_animation_style_res_id.set(style).is_ok());
        window_style.recycle()?;
        Ok(owner)
    }

    /// Java registerListenerLocked appends without invoking the listener.
    pub(in crate::window_manager) fn register_activity_manager_listener_locked(
        &self, listener: Arc<AppTransitionNotifier>,
    ) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listeners.push(AppTransitionListenerIdentity::ActivityManager(listener));
    }

    /// Same ordered list and same FixedRotationTransitionListener Arc as the
    /// DisplayContent field initializer; append has no synchronous callback.
    pub(in crate::window_manager) fn register_fixed_rotation_listener_locked(
        &self, listener: Arc<FixedRotationTransitionListener>,
    ) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listeners.push(AppTransitionListenerIdentity::FixedRotation(listener));
    }

    /// DisplayPolicy appends this exact listener after registering its gestures, then passes
    /// the same Arc to the ATMS-owned TransitionController's legacy-listener list.
    pub(in crate::window_manager) fn register_display_policy_listener_locked(
        &self, listener: Arc<DisplayPolicyAppTransitionListener>,
    ) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listeners.push(AppTransitionListenerIdentity::DisplayPolicy(listener));
    }

    /// WindowManagerInternal.LocalService appends Policy's one anonymous listener to the same
    /// ordered AppTransition list. No event is dispatched synchronously by registration.
    pub(in crate::window_manager) fn register_phone_policy_listener_locked(
        &self, listener: Arc<PolicyAppTransitionListener>,
    ) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listeners.push(AppTransitionListenerIdentity::PhonePolicy(listener));
    }
}
