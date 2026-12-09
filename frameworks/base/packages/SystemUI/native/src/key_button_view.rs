// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/buttons/KeyButtonView.java
// Copyright (C) 2020 The Android Open Source Project

//! KeyButtonView's input behavior over its original ImageView superclass.
use crate::{navigation_bar::layout_ids, overview_proxy_service::OverviewProxyService};
use native_configuration_client::Configuration;
use native_handler_runtime::{CallbackFailure, CallbackToken, RunnableAction};
use native_image_view_client::ImageView;
use native_input_manager_global_client::InputManagerGlobal;
use native_key_event_client::KeyEvent;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_clock_client::uptime_millis;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView, XmlResourceParser};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult, ViewWeak,
};
use native_view_configuration_client::ViewConfiguration;
use std::{
    cell::{Cell, OnceCell},
    rc::{Rc, Weak},
    sync::Weak as ArcWeak,
};

pub(crate) const NAME: &str = "com.android.systemui.navigationbar.buttons.KeyButtonView";
pub(super) static CLASS: ViewClass<Rc<KeyButtonView>> = ViewClass::new();
const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_MOVE: i32 = 2;
const ACTION_CANCEL: i32 = 3;
const KEYCODE_UNKNOWN: i32 = 0;
const FLAG_FROM_SYSTEM: i32 = 0x08;
const FLAG_CANCELED: i32 = 0x20;
const FLAG_VIRTUAL_HARD_KEY: i32 = 0x40;
const FLAG_LONG_PRESS: i32 = 0x80;
const SOURCE_KEYBOARD: i32 = 0x101;
const VIRTUAL_KEYBOARD: i32 = -1;
const VIRTUAL_KEY: i32 = 1;
const VIRTUAL_KEY_RELEASE: i32 = 8;
const TYPE_VIEW_CLICKED: i32 = 1;
const TYPE_VIEW_LONG_CLICKED: i32 = 2;
const CONTENT_DESCRIPTION: u32 = 0x0101_0273;

/// Dependencies owned by the same NavigationBar/Widget graph as the source button.
/// These calls stay on SystemUI MAIN and use the original platform effect owners.
pub trait ButtonEffects {
    fn play_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure>;
    fn perform_haptic_feedback(&self, view: &View, effect: i32) -> Result<(), CallbackFailure>;
    fn log_key_event(&self, code: i32, action: i32, flags: i32, long_clicked: bool)
        -> Result<(), CallbackFailure>;
    fn abort_delayed_ripple(&self, view: &View) -> Result<(), CallbackFailure>;
    fn on_click(&self, view: &View) -> Result<bool, CallbackFailure>;
    fn on_touch(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure>;
}

#[derive(Clone, Copy)]
struct Attributes {
    code: i32,
    play_sounds: bool,
    content_description_resource: u32,
}

/// MAIN-local ImageView owner. The delayed callback and Overview link are weak inward members.
pub struct KeyButtonView {
    attributes: Cell<Attributes>,
    view: OnceCell<ViewWeak<Rc<Self>>>,
    input_manager: InputManagerGlobal,
    overview: Option<ArcWeak<OverviewProxyService>>,
    effects: Rc<dyn ButtonEffects>,
    long_press: Rc<LongPress>,
    long_press_token: CallbackToken,
    down_time: Cell<i64>,
    down_position: Cell<(i32, i32)>,
    long_clicked: Cell<bool>,
    gesture_aborted: Cell<bool>,
    key_down_sent: Cell<bool>,
}

impl KeyButtonView {
    /// Constructs the actual ImageView descendant and registers its input overrides.
    pub fn construct(context: &ConstructorContext, xml: &XmlParserSdkView,
        overview: Option<ArcWeak<OverviewProxyService>>, effects: Rc<dyn ButtonEffects>)
        -> Result<ViewResult, CallbackFailure> {
        let input_manager = InputManagerGlobal::get_instance_original()?.ok_or_else(null_pointer_failure)?;
        let fields = Rc::new_cyclic(|weak| Self {
            attributes: Cell::new(Attributes { code: KEYCODE_UNKNOWN, play_sounds: true,
                content_description_resource: 0 }),
            view: OnceCell::new(), input_manager, overview, effects,
            long_press: Rc::new(LongPress(weak.clone())), long_press_token: CallbackToken::new(),
            down_time: Cell::new(0), down_position: Cell::new((0, 0)), long_clicked: Cell::new(false),
            gesture_aborted: Cell::new(false), key_down_sent: Cell::new(false),
        });
        let name: Vec<_> = NAME.encode_utf16().collect();
        let declaration = CLASS.declare::<KeyCallbacks>(fields.clone(), NAME).with_overlapping_rendering(false);
        let view = ImageView::new_styled_subclass(context, Some(xml), &name, declaration)?;
        fields.attributes.set(Self::read_attributes(context, xml)?);
        let view = CLASS.own(view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        fields.view.set(view.downgrade()?).map_err(|_| null_pointer_failure())?;
        view.view().set_clickable(true)?;
        view.view().set_will_not_draw(false)?;
        fields.update_content_description(view.view())?;
        Ok(view.into_result())
    }

    fn read_attributes(context: &ConstructorContext, xml: &XmlParserSdkView)
        -> Result<Attributes, CallbackFailure> {
        let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
        let mut parser = XmlResourceParser::from_sdk_view(xml.clone())
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        let mut attrs = [CONTENT_DESCRIPTION, layout_ids::KEY_CODE, layout_ids::PLAY_SOUND];
        attrs.sort_unstable();
        let index = |id| attrs.binary_search(&id).expect("KeyButtonView original attribute");
        let mut styled = theme.obtain_styled_attributes_xml_classified(&mut parser, &attrs, 0, 0)?;
        let code = styled.get_integer(index(layout_ids::KEY_CODE), KEYCODE_UNKNOWN)?;
        let play_sounds = styled.get_boolean_classified(index(layout_ids::PLAY_SOUND), true)?;
        let content_description_resource = styled.get_resource_id_classified(index(CONTENT_DESCRIPTION), 0)? as u32;
        styled.recycle_classified()?;
        Ok(Attributes { code, play_sounds, content_description_resource })
    }

    fn update_content_description(&self, view: &View) -> Result<(), CallbackFailure> {
        let id = self.attributes.get().content_description_resource;
        if id != 0 {
            let resources = view.context()?.resources()?.ok_or_else(null_pointer_failure)?;
            let text = resources.string(id).map_err(ResourceReadError::into_callback_failure)?;
            view.set_content_description(Some(&text.encode_utf16().collect::<Vec<_>>()))?;
        }
        Ok(())
    }

    fn remove_long_press(&self, view: &View) -> Result<(), CallbackFailure> {
        view.remove_local_callbacks(self.long_press.clone(), self.long_press_token)?;
        Ok(())
    }

    fn check_long_press(&self, view: &View) -> Result<(), CallbackFailure> {
        if !view.is_pressed()? { return Ok(()); }
        if view.is_long_clickable()? {
            view.perform_long_click()?;
        } else if self.attributes.get().code != KEYCODE_UNKNOWN {
            self.send_event(view, ACTION_DOWN, FLAG_LONG_PRESS, uptime_millis())?;
            view.send_accessibility_event(TYPE_VIEW_LONG_CLICKED)?;
        }
        self.long_clicked.set(true);
        Ok(())
    }

    fn send_event(&self, view: &View, action: i32, flags: i32, when: i64)
        -> Result<(), CallbackFailure> {
        let code = self.attributes.get().code;
        self.effects.log_key_event(code, action, flags, self.long_clicked.get())?;
        if code == 4 && flags != FLAG_LONG_PRESS {
            let action_name = if action == ACTION_DOWN { "ACTION_DOWN" } else { "ACTION_UP" };
            native_log_output::info_record(native_log_output::MAIN, "KeyButtonView",
                &format!("Back button event: {action_name}"));
        }
        let count = i32::from(flags & FLAG_LONG_PRESS != 0);
        let key = KeyEvent::new(self.down_time.get(), when, action, code, count, 0, VIRTUAL_KEYBOARD,
            0, flags | FLAG_FROM_SYSTEM | FLAG_VIRTUAL_HARD_KEY, SOURCE_KEYBOARD);
        if let Some(display) = view.display()? {
            let id = display.id();
            if id != -1 { key.set_display_id(id)?; }
        }
        self.input_manager.inject_key_event(&key, 0)?; // INJECT_INPUT_EVENT_MODE_ASYNC
        self.key_down_sent.set(action == ACTION_DOWN);
        Ok(())
    }

    fn touch(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        if let Err(failure) = self.effects.on_touch(view, event) {
            self.finish_touch(view, Err(failure))?;
        }
        let swipe_ui = self.overview.as_ref().map(|overview| overview.upgrade().ok_or_else(null_pointer_failure))
            .transpose()?.is_some_and(|overview| overview.should_show_swipe_up_ui());
        let action = event.action()?;
        let attributes = self.attributes.get();
        let has_key = attributes.code != KEYCODE_UNKNOWN;
        if action == ACTION_DOWN { self.gesture_aborted.set(false); }
        if self.gesture_aborted.get() {
            view.set_pressed(false)?;
            return Ok(false);
        }
        match action {
            ACTION_DOWN => {
                let now = uptime_millis();
                self.down_time.set(now);
                self.long_clicked.set(false);
                view.set_pressed(true)?;
                self.down_position.set((event.x(0)? as i32, event.y(0)? as i32));
                let effects = (|| {
                    if has_key {
                        self.send_event(view, ACTION_DOWN, 0, now)?;
                    } else {
                        self.effects.perform_haptic_feedback(view, VIRTUAL_KEY)?;
                    }
                    if !swipe_ui && attributes.play_sounds {
                        self.effects.play_sound_effect(0)?;
                    }
                    self.remove_long_press(view)?;
                    view.post_delayed_local(self.long_press.clone(), self.long_press_token,
                        i64::from(ViewConfiguration::long_press_timeout()?))?;
                    Ok(())
                })();
                if effects.is_err() {
                    self.finish_touch(view, effects)?;
                }
            }
            ACTION_MOVE => {
                let (x, y) = self.down_position.get();
                let slop = 3.0 * ViewConfiguration::get(&view.context()?)?.scaled_touch_slop()? as f32;
                if ((event.x(0)? as i32).wrapping_sub(x) as f32).abs() > slop
                    || ((event.y(0)? as i32).wrapping_sub(y) as f32).abs() > slop {
                    view.set_pressed(false)?;
                    self.remove_long_press(view)?;
                }
            }
            ACTION_CANCEL => {
                view.set_pressed(false)?;
                let release = if has_key {
                    self.send_event(view, ACTION_UP, FLAG_CANCELED, uptime_millis())
                } else { Ok(()) };
                self.finish_touch(view, release)?;
            }
            ACTION_UP => {
                let click = view.is_pressed()? && !self.long_clicked.get();
                view.set_pressed(false)?;
                let release = (|| {
                    if swipe_ui {
                        if click {
                            self.effects.perform_haptic_feedback(view, VIRTUAL_KEY)?;
                            if attributes.play_sounds { self.effects.play_sound_effect(0)?; }
                        }
                    } else if uptime_millis().wrapping_sub(self.down_time.get()) > 150 && !self.long_clicked.get() {
                        self.effects.perform_haptic_feedback(view, VIRTUAL_KEY_RELEASE)?;
                    }
                    if has_key {
                        self.send_event(view, ACTION_UP, if click { 0 } else { FLAG_CANCELED }, uptime_millis())?;
                        if click { view.send_accessibility_event(TYPE_VIEW_CLICKED)?; }
                    } else if click && self.effects.on_click(view)? {
                        view.send_accessibility_event(TYPE_VIEW_CLICKED)?;
                    }
                    Ok(())
                })();
                self.finish_touch(view, release)?;
            }
            _ => {}
        }
        Ok(true)
    }

    fn finish_touch(&self, view: &View, result: Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        // An error from sound, haptic feedback or a View callback must still retire the
        // accepted Runnable and release a key whose DOWN has already crossed Binder.
        let removed = self.remove_long_press(view);
        if result.is_err() && self.key_down_sent.get() {
            let released = self.send_event(view, ACTION_UP, FLAG_CANCELED, uptime_millis());
            if let Err(second) = released {
                native_log_output::warning_record(native_log_output::MAIN, "KeyButtonView",
                    &format!("Could not release the canceled key: {second}"));
            }
        }
        result.and(removed)
    }

    /// Original ButtonInterface abort, including canceled release and ripple reset.
    pub(super) fn abort_current_gesture(&self, view: &View) -> Result<(), CallbackFailure> {
        if self.attributes.get().code != KEYCODE_UNKNOWN {
            self.send_event(view, ACTION_UP, FLAG_CANCELED, uptime_millis())?;
        }
        view.set_pressed(false)?;
        self.effects.abort_delayed_ripple(view)?;
        self.gesture_aborted.set(true);
        Ok(())
    }
}

struct KeyCallbacks;

impl ViewOverrides<Rc<KeyButtonView>> for KeyCallbacks {
    const CALLBACKS: ViewCallbacks<Rc<KeyButtonView>> = ViewCallbacks {
        on_touch_event: Some(|entry, motion| entry.fields().touch(entry.view(), motion)),
        on_configuration_changed: Some(on_configuration_changed),
        on_detached_from_window: Some(on_detached),
        ..ViewCallbacks::INHERITED
    };
}

fn on_configuration_changed(entry: ViewCallback<'_, Rc<KeyButtonView>>, _config: Option<&Configuration>)
    -> Result<(), CallbackFailure> {
    entry.fields().update_content_description(entry.view())
}

fn on_detached(entry: ViewCallback<'_, Rc<KeyButtonView>>) -> Result<(), CallbackFailure> {
    let button = entry.fields();
    let view = entry.view();
    let removal = button.remove_long_press(view);
    let release = if button.key_down_sent.get() {
        button.send_event(view, ACTION_UP, FLAG_CANCELED, uptime_millis())
    } else { Ok(()) };
    let detach = view.on_detached_from_window_super();
    removal.and(release).and(detach)
}

struct LongPress(Weak<KeyButtonView>);

impl RunnableAction for LongPress {
    fn run(&self) -> Result<(), CallbackFailure> {
        let Some(button) = self.0.upgrade() else { return Ok(()); };
        let view = button.view.get().ok_or_else(null_pointer_failure)?.rooted()?;
        button.check_long_press(view.view())
    }
}
