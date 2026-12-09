// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CollapsedStatusBarFragment disable and view visibility lifecycle.
use crate::{command_queue::{CommandCallback, CommandQueue}, status_bar_content_insets_provider::ids};
use crate::status_bar_state_controller::{StateListener, StatusBarStateController};
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{View, ViewEndAction, ViewMember};
use std::sync::{Arc, Mutex, PoisonError, Weak};

const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
const GONE: i32 = 8;
const DISABLE_NOTIFICATION_ICONS: i32 = 0x0002_0000;
const DISABLE_SYSTEM_INFO: i32 = 0x0010_0000;
const DISABLE_CLOCK: i32 = 0x0080_0000;
const DISABLE2_SYSTEM_ICONS: i32 = 1 << 1;
const FADE_IN_DELAY: i64 = 50;
const FADE_IN_DURATION: i64 = 320;
const FADE_OUT_DURATION: i64 = 160;

/// Snapshot of the original shade, keyguard, heads-up and ongoing-call owners.
#[derive(Clone, Copy)]
pub struct VisibilityInputs {
    pub shade_closed: bool,
    pub shade_hides_icons: bool,
    pub keyguard_showing: bool,
    pub keyguard_fading: Option<(i64, i64)>,
    pub launch_transition_fading: bool,
    pub dozing: bool,
    pub in_keyguard_state: bool,
    pub heads_up_visible: bool,
    pub hide_for_secure_camera: bool,
    pub hide_for_dream: bool,
    pub transitioning_to_occluded: bool,
    pub ongoing_call: bool,
    pub system_event_animating: bool,
}

/// Actual fragment dependencies. Inline status bar children remain owned by their original View tree.
pub trait CollapsedStatusBarInputs: Send + Sync {
    fn visibility_inputs(&self) -> Result<VisibilityInputs, CallbackFailure>;
    // The basic UI profile defers the notification icon producer. The original
    // anchor stays empty until that feature is part of the active component.
    fn notification_inner_area(&self) -> Result<Option<ViewMember>, CallbackFailure>;
    fn operator_name_view(&self) -> Result<Option<ViewMember>, CallbackFailure>;
    fn notify_chip_visibility_changed(&self, visible: bool) -> Result<(), CallbackFailure>;
}

#[derive(Clone, Copy)]
struct VisibilityModel {
    clock: bool,
    notifications: bool,
    ongoing_call_chip: bool,
    system_info: bool,
}

impl VisibilityModel {
    fn from_disable_flags(first: i32, second: i32) -> Self {
        Self {
            clock: first & DISABLE_CLOCK == 0,
            notifications: first & DISABLE_NOTIFICATION_ICONS == 0,
            ongoing_call_chip: true,
            system_info: first & DISABLE_SYSTEM_INFO == 0 && second & DISABLE2_SYSTEM_ICONS == 0,
        }
    }

    fn modify(self, inputs: VisibilityInputs, hide_for_bouncer: bool) -> Self {
        let hidden = (!inputs.shade_closed && inputs.shade_hides_icons)
            || inputs.hide_for_secure_camera || inputs.hide_for_dream
            || inputs.transitioning_to_occluded || hide_for_bouncer;
        let exempt = inputs.launch_transition_fading || inputs.keyguard_fading.is_some()
            || inputs.in_keyguard_state && inputs.heads_up_visible;
        if hidden && !exempt {
            return Self { clock: false, notifications: false, ongoing_call_chip: false, system_info: false };
        }
        Self {
            clock: self.clock && !inputs.heads_up_visible,
            ongoing_call_chip: inputs.ongoing_call && !inputs.heads_up_visible,
            ..self
        }
    }
}

struct Fields {
    system: VisibilityModel,
    current: VisibilityModel,
}

pub(crate) struct CollapsedStatusBarVisibility {
    display: i32,
    inputs: Arc<dyn CollapsedStatusBarInputs>,
    bouncer_icons: Arc<crate::status_bar_hide_icons_for_bouncer_manager::StatusBarHideIconsForBouncerManager>,
    views: Children,
    fields: Mutex<Fields>,
    queue: Weak<CommandQueue>,
    state: Weak<StatusBarStateController>,
    callback: Arc<VisibilityCallback>,
}

struct Children {
    end: ViewMember,
    clock: ViewMember,
    notification_area: Option<ViewMember>,
    chip: ViewMember,
    operator_name: Option<ViewMember>,
}

struct VisibilityCallback(Weak<CollapsedStatusBarVisibility>);

impl CollapsedStatusBarVisibility {
    /// Binds the real children, including moving NotificationIconAreaController's
    /// single original inner area from a previous fragment to the new anchor.
    pub(crate) fn new(display: i32, bar: &View, queue: &Arc<CommandQueue>,
        inputs: Arc<dyn CollapsedStatusBarInputs>,
        bouncer_icons: Arc<crate::status_bar_hide_icons_for_bouncer_manager::StatusBarHideIconsForBouncerManager>,
        state: &Arc<StatusBarStateController>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let find = |id| -> Result<ViewMember, CallbackFailure> {
            Ok(bar.find_view_by_id(id)?.ok_or_else(null_pointer_failure)?.into_member())
        };
        let area = inputs.notification_inner_area()?;
        if let Some(area) = &area {
            let anchor = find(ids::NOTIFICATION_ICON_AREA as i32)?;
            area.with_rooted(|area| {
                if let Some(parent) = area.view().parent()? { parent.remove_view(Some(area.view()))?; }
                anchor.with_rooted(|anchor| anchor.view().add_view_default(Some(area.view())))
            })?;
        }
        let children = Children {
            end: find(ids::STATUS_BAR_END_SIDE_CONTENT as i32)?,
            clock: find(ids::CLOCK as i32)?,
            notification_area: area,
            chip: find(ids::ONGOING_CALL_CHIP as i32)?,
            operator_name: inputs.operator_name_view()?,
        };
        let original = VisibilityModel::from_disable_flags(0, 0);
        let value = Arc::new_cyclic(|same| Self {
            display, inputs, bouncer_icons, views: children,
            fields: Mutex::new(Fields { system: original, current: original }),
            queue: Arc::downgrade(queue),
            state: Arc::downgrade(state),
            callback: Arc::new(VisibilityCallback(same.clone())),
        });
        let initial = value.inputs.visibility_inputs()?;
        let visible = original.modify(initial, value.bouncer_icons.should_hide_status_bar_icons());
        value.set_system_info(visible.system_info, false, initial)?;
        value.update_notification_area(visible, false, initial)?;
        value.set_clock(visible.clock, false, initial)?;
        value.fields.lock().unwrap_or_else(PoisonError::into_inner).current = visible;
        Ok(value)
    }

    pub(crate) fn resume(&self) -> Result<(), CallbackFailure> {
        let queue = self.queue.upgrade().ok_or_else(null_pointer_failure)?;
        let state = self.state.upgrade().ok_or_else(null_pointer_failure)?;
        let command: Arc<dyn CommandCallback> = self.callback.clone();
        if let Err(failure) = queue.add_callback(command.clone()) {
            queue.remove_callback(&command);
            return Err(failure);
        }
        state.add_callback(self.callback.clone(), i32::MAX);
        Ok(())
    }

    pub(crate) fn pause(&self) {
        if let Some(queue) = self.queue.upgrade() {
            let callback: Arc<dyn CommandCallback> = self.callback.clone();
            queue.remove_callback(&callback);
        }
        if let Some(state) = self.state.upgrade() {
            let callback: Arc<dyn StateListener> = self.callback.clone();
            state.remove_callback(&callback);
        }
    }

    pub(crate) fn update(&self, animate: bool) -> Result<(), CallbackFailure> {
        let inputs = self.inputs.visibility_inputs()?;
        let (old, new) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let new = fields.system.modify(inputs, self.bouncer_icons.should_hide_status_bar_icons());
            let old = std::mem::replace(&mut fields.current, new);
            (old, new)
        };
        if old.system_info != new.system_info {
            self.set_system_info(new.system_info, animate, inputs)?;
        }
        if old.notifications != new.notifications || old.ongoing_call_chip != new.ongoing_call_chip {
            self.update_notification_area(new, animate, inputs)?;
        }
        let clock = self.views.clock.with_rooted(|clock| clock.view().visibility())?;
        if old.clock != new.clock || clock != clock_hidden_mode(inputs) {
            self.set_clock(new.clock, animate, inputs)?;
        }
        Ok(())
    }

    fn set_system_info(&self, show: bool, animate: bool, inputs: VisibilityInputs)
        -> Result<(), CallbackFailure> {
        self.views.end.with_rooted(|end| {
            if show && inputs.system_event_animating {
                end.view().set_visibility(VISIBLE)
            } else {
                change_visibility(&self.views.end, show, INVISIBLE, animate, inputs.keyguard_fading)
            }
        })?;
        if let Some(operator) = &self.views.operator_name {
            change_visibility(operator, show, INVISIBLE, animate, inputs.keyguard_fading)?;
        }
        Ok(())
    }

    fn set_clock(&self, show: bool, animate: bool, inputs: VisibilityInputs)
        -> Result<(), CallbackFailure> {
        change_visibility(&self.views.clock, show, clock_hidden_mode(inputs), animate, inputs.keyguard_fading)
    }

    fn update_notification_area(&self, model: VisibilityModel, animate: bool, inputs: VisibilityInputs)
        -> Result<(), CallbackFailure> {
        let show_notifications = model.notifications && !model.ongoing_call_chip;
        let show_chip = model.notifications && model.ongoing_call_chip;
        if let Some(area) = &self.views.notification_area {
            change_visibility(area, show_notifications, INVISIBLE, animate, inputs.keyguard_fading)?;
        }
        change_visibility(&self.views.chip, show_chip, GONE, animate, inputs.keyguard_fading)?;
        self.inputs.notify_chip_visibility_changed(show_chip)
    }

    pub(crate) fn destroy_view(&self) -> Result<(), CallbackFailure> {
        self.pause();
        let children = [&self.views.clock, &self.views.end, &self.views.chip];
        for child in children.into_iter().chain(self.views.notification_area.iter()).chain(self.views.operator_name.iter()) {
            child.with_rooted(|view| {
                let animator = view.view().animate()?;
                animator.cancel()?;
                animator.with_end_action(None)?;
                Ok(())
            })?;
        }
        Ok(())
    }
}

impl StateListener for VisibilityCallback {
    fn on_state_changed(&self, _state: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.update(false)?; }
        Ok(())
    }
    fn on_dozing_changed(&self, _is_dozing: bool) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.update(false)?; }
        Ok(())
    }
}

impl CommandCallback for VisibilityCallback {
    fn disable(&self, display: i32, first: i32, second: i32, animate: bool)
        -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            if owner.display == display {
                owner.fields.lock().unwrap_or_else(PoisonError::into_inner).system =
                    VisibilityModel::from_disable_flags(first, second);
                owner.update(animate)?;
            }
        }
        Ok(())
    }
}

fn clock_hidden_mode(inputs: VisibilityInputs) -> i32 {
    if !inputs.shade_closed && !inputs.keyguard_showing && !inputs.dozing { INVISIBLE } else { GONE }
}

fn change_visibility(member: &ViewMember, show: bool, hidden: i32, animate: bool,
    keyguard_fading: Option<(i64, i64)>) -> Result<(), CallbackFailure> {
    member.with_rooted(|root| {
        let view = root.view();
        let animator = view.animate()?;
        animator.cancel()?;
        if show { view.set_visibility(VISIBLE)?; }
        if !animate {
            view.set_alpha(if show { 1.0 } else { 0.0 })?;
            if !show { view.set_visibility(hidden)?; }
            return Ok(());
        }
        if show {
            let (curve, delay, duration) = if let Some((delay, duration)) = keyguard_fading {
                (Interpolator::cubic(0.0, 0.0, 0.2, 1.0), delay, duration)
            } else {
                (Interpolator::cubic(0.4, 0.0, 1.0, 1.0), FADE_IN_DELAY, FADE_IN_DURATION)
            };
            let curve = curve.map_err(CallbackFailure::new)?;
            animator.alpha(1.0)?.set_duration(duration)?.set_start_delay(delay)?
                .set_interpolator(Some(&curve))?.with_end_action(None)?;
            if keyguard_fading.is_some() { animator.start()?; }
        } else {
            let curve = Interpolator::cubic(0.0, 0.0, 0.8, 1.0).map_err(CallbackFailure::new)?;
            let target = root.weak_binding()?;
            let action = ViewEndAction::new(&target, move |view| view.set_visibility(hidden));
            animator.alpha(0.0)?.set_duration(FADE_OUT_DURATION)?.set_start_delay(0)?
                .set_interpolator(Some(&curve))?.with_end_action(Some(&action))?;
        }
        Ok(())
    })
}
