// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The Framework IME's NavigationBarFrame, NavigationBarView and visible key buttons.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
use crate::native_abstract_input_method_service::service::{self, InputMethodService};
use native_application_abi::SourceLease;
use native_color_state_list_client::ColorStateList;
use crate::native_frame_layout::FrameLayout;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use crate::native_layout_inflater::LayoutInflaterReference;
use crate::native_motion_event::MotionEvent;
use native_system_resources_client::{
    ClassifiedXmlResourceError, ResourceReadError, Resources, XmlResourceParser,
};
use native_throwable_sdk::null_pointer_failure;
use crate::native_view::{
    ConstructorResources, ImageViewSuperclass, LayoutParamsObject, OnTouchListener,
    QueuedActionRoot, QueuedViewAction, View, ViewContext, ViewGroup, ViewObject, ViewReference,
};
use std::sync::{Arc, Mutex, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const MATCH_PARENT: i32 = -1;
const GRAVITY_CENTER_VERTICAL: i32 = 16;
const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
const VIRTUAL_KEY: i32 = 1;
const VIRTUAL_KEY_RELEASE: i32 = 8;
const VIEW_CLICKED: i32 = 1;
const VIEW_LONG_CLICKED: i32 = 2;

pub(super) struct NavigationBarFrame {
    frame: Arc<FrameLayout>,
    back: Arc<crate::native_image_view::ImageView>,
    switcher: Arc<crate::native_image_view::ImageView>,
    legacy_background: Mutex<bool>,
}

impl NavigationBarFrame {
    pub(super) unsafe fn new(
        inflater: &LayoutInflaterReference,
        service: Weak<InputMethodService>,
    ) -> Result<Arc<Self>> {
        let context = inflater.context();
        let original = &ConstructorResources::framework();
        let resources = context.view_resources()?.ok_or_else(null_pointer_failure)?;
        let frame = group(
            context,
            original,
            "android.inputmethodservice.navigationbar.NavigationBarFrame",
        )?;
        let bar = group(
            context,
            original,
            "android.inputmethodservice.navigationbar.NavigationBarView",
        )?;
        let in_bar = group(
            context,
            original,
            "android.inputmethodservice.navigationbar.NavigationBarInflaterView",
        )?;
        bar.view()
            .set_id(resource(&resources, "id", "input_method_navigation_bar_view")? as i32);
        in_bar
            .view()
            .set_id(resource(&resources, "id", "input_method_nav_inflater")? as i32);
        for child in [&bar, &in_bar] {
            child.group().set_clip_children(false)?;
            child.group().set_clip_to_padding(false)?;
        }
        add_frame_child(frame.group(), bar.clone(), MATCH_PARENT, MATCH_PARENT, -1)?;
        add_frame_child(bar.group(), in_bar.clone(), MATCH_PARENT, MATCH_PARENT, -1)?;

        let inner_id = resource(&resources, "layout", "input_method_navigation_layout")?;
        let inner = inflater.inflate(inner_id, Some(in_bar.view().reference()?), true, original)?;
        let ends = find_group(&inner, &resources, "input_method_nav_ends_group")?;
        let center = find_group(&inner, &resources, "input_method_nav_center_group")?;

        let back = button(
            context,
            original,
            &resources,
            "input_method_nav_back",
            "ic_ime_nav_back",
        )?;
        let switcher = button(
            context,
            original,
            &resources,
            "input_method_nav_ime_switcher",
            "ic_ime_switcher",
        )?;
        let nav_button_width = resources
            .dimension(resource(
                &resources,
                "dimen",
                "input_method_navigation_key_width",
            )?)
            .map_err(ResourceReadError::into_callback_failure)?;
        let slop = crate::native_view_configuration::ViewConfiguration::get(
            context.as_ref(),
            &original.configuration,
        )?
        .scaled_touch_slop() as f32
            * 3.0;
        for (button, key) in [(&back, Button::Back), (&switcher, Button::Switcher)] {
            button.inherited_view().set_clickable(true)?;
            button
                .inherited_view()
                .set_touch_listener(Some(Arc::new_cyclic(|same| KeyButtonView {
                    same: same.clone(),
                    service: service.clone(),
                    button: key,
                    touch_slop: slop,
                    down: Mutex::new(None),
                })))?;
            let name: Vec<u16> = "android.inputmethodservice.navigationbar.ReverseLinearLayout$ReverseRelativeLayout"
                .encode_utf16().collect();
            let wrapper = crate::native_relative_layout::RelativeLayout::new_styled_with_class(
                context.clone(),
                &name,
                original,
                None,
                0,
                0,
                None,
            )?;
            wrapper.group().set_clip_children(false)?;
            wrapper.group().set_clip_to_padding(false)?;
            wrapper.set_gravity(GRAVITY_CENTER_VERTICAL)?;
            wrapper.group().add_view(
                Some(button.clone()),
                -1,
                crate::native_relative_layout::LayoutParams::new(nav_button_width, MATCH_PARENT),
            )?;
            if key == Button::Switcher {
                let spacer = crate::native_space::Space::new(context.clone(), original)?;
                let params = crate::native_linear_layout::LayoutParams::new(0, 0);
                params.set_linear_weight(1.0)?;
                ends.add_view(Some(spacer), -1, params)?;
            }
            let params = crate::native_linear_layout::LayoutParams::new(nav_button_width, MATCH_PARENT);
            ends.add_view(Some(wrapper), -1, params)?;
        }

        let handle_layout = resource(&resources, "layout", "input_method_nav_home_handle")?;
        let mut parser = resources
            .layout(handle_layout)
            .map_err(ResourceReadError::into_callback_failure)?;
        let handle = (|| {
            advance(&mut parser)?;
            let handle = View::new_styled_xml(
                context.clone(),
                &"android.inputmethodservice.navigationbar.NavigationHandle"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
                original,
                &mut parser,
                handle_layout,
            )?;
            let allocation: Arc<dyn ViewObject> = handle.clone();
            handle.bind_allocation(&allocation);
            let params =
                crate::native_linear_layout::LayoutParams::new_xml(context.as_ref(), &mut parser)?;
            handle.set_visibility(INVISIBLE)?;
            center.add_view(Some(allocation), -1, params)
        })();
        parser.close();
        handle?;
        let view = back.inherited_view().reference()?;
        let rtl = resources.configuration()?.layout_direction()? == 1;
        view.view().set_rotation(if rtl { 90.0 } else { -90.0 })?;
        Ok(Arc::new(Self {
            frame,
            back,
            switcher,
            legacy_background: Mutex::new(false),
        }))
    }

    pub(super) fn allocation(&self) -> Arc<dyn ViewObject> {
        self.frame.clone()
    }

    pub(super) fn view(&self) -> &Arc<View> {
        self.frame.view()
    }

    pub(super) unsafe fn set_switcher(&self, show: bool) -> Result {
        self.switcher
            .inherited_view()
            .set_visibility(if show { VISIBLE } else { INVISIBLE })
    }

    pub(super) unsafe fn set_dark_intensity(&self, intensity: f32) -> Result {
        // Back's and IME switcher's original single-tone values are white and translucent black.
        let fade = (1.0 - intensity.clamp(0.0, 1.0)).powf(1.0 / 2.2);
        let value = (fade * 255.0).round() as u32;
        let alpha = (255.0 - 102.0 * intensity.clamp(0.0, 1.0)).round() as u32;
        let tint = ColorStateList::value_of((alpha << 24) | (value << 16) | (value << 8) | value);
        self.back.set_image_tint_list_super(Some(tint.clone()))?;
        self.switcher.set_image_tint_list_super(Some(tint))
    }

    pub(super) unsafe fn set_legacy_background(&self, legacy: bool) -> Result {
        {
            let mut current = self
                .legacy_background
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if *current == legacy {
                return Ok(());
            }
            *current = legacy;
        }
        if legacy {
            self.view().set_background_color(0xff00_0000)
        } else {
            self.view().set_background_drawable(None)
        }
    }
}

unsafe fn add_frame_child(
    parent: &ViewGroup,
    child: Arc<dyn ViewObject>,
    width: i32,
    height: i32,
    gravity: i32,
) -> Result {
    let params = crate::native_frame_layout::LayoutParams::new(width, height);
    params.set_frame_gravity(gravity)?;
    parent.add_view(Some(child), -1, params)
}

unsafe fn group(
    context: &Arc<dyn ViewContext>,
    original: &ConstructorResources,
    name: &str,
) -> Result<Arc<FrameLayout>> {
    FrameLayout::new_context(
        context.clone(),
        &name.encode_utf16().collect::<Vec<_>>(),
        original,
    )
}

fn find_group(root: &ViewReference, resources: &Resources, name: &str) -> Result<Arc<ViewGroup>> {
    root.find_view_by_id(resource(resources, "id", name)? as i32)?
        .ok_or_else(null_pointer_failure)?
        .allocation()?
        .inherited_group()
        .ok_or_else(null_pointer_failure)
}

unsafe fn button(
    context: &Arc<dyn ViewContext>,
    original: &ConstructorResources,
    resources: &Resources,
    layout: &str,
    icon: &str,
) -> Result<Arc<crate::native_image_view::ImageView>> {
    let layout = resource(resources, "layout", layout)?;
    let mut parser = resources
        .layout(layout)
        .map_err(ResourceReadError::into_callback_failure)?;
    let button = (|| {
        advance(&mut parser)?;
        crate::native_image_view::ImageView::new_styled_with_class(
            context.clone(),
            &"android.inputmethodservice.navigationbar.KeyButtonView"
                .encode_utf16()
                .collect::<Vec<_>>(),
            original,
            Some(&mut parser),
            layout,
            None,
        )
    })();
    parser.close();
    let button = button?;
    let theme = context.view_theme()?;
    let icon = resources
        .drawable_for_density(resource(resources, "drawable", icon)?, 0, theme.as_ref())?
        .ok_or_else(null_pointer_failure)?;
    let drawable = crate::native_graphics_drawable::sdk::acquire(icon.as_reference())?;
    button.set_image_drawable_super(Some(drawable))?;
    Ok(button)
}

pub(super) fn resource(resources: &Resources, kind: &str, name: &str) -> Result<u32> {
    let id = resources
        .named_identifier(name, kind, "android")
        .map_err(ResourceReadError::into_callback_failure)?;
    if id == 0 {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Framework IME navigation resource {kind}/{name}"),
        )));
    }
    Ok(id)
}

fn advance(parser: &mut XmlResourceParser) -> Result {
    loop {
        let event = parser.next_event_typed().map_err(|error| match error {
            ClassifiedXmlResourceError::Parser(error)
            | ClassifiedXmlResourceError::Resource(error) => error.into_callback_failure(),
        })?;
        match event.event_type {
            2 => return Ok(()),
            1 => {
                return Err(service::unpaired(
                    "IME navigation layout has no root element",
                ))
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Back,
    Switcher,
}

struct Down {
    time: i64,
    x: f32,
    y: f32,
    tracking: bool,
    pressed: bool,
    long_clicked: bool,
    long_press: Arc<CheckLongPress>,
}

struct KeyButtonView {
    same: Weak<Self>,
    service: Weak<InputMethodService>,
    button: Button,
    touch_slop: f32,
    down: Mutex<Option<Down>>,
}

impl OnTouchListener for KeyButtonView {
    unsafe fn on_touch(&self, view: &ViewReference, event: &MotionEvent) -> Result<bool> {
        let service = self.service.upgrade().ok_or_else(null_pointer_failure)?;
        let (_, _source) = service.active()?;
        match event.action_masked() {
            0 => {
                let point = event.point(0)?;
                let long_press = Arc::new(CheckLongPress {
                    button: self.same.clone(),
                    view: Arc::downgrade(view.view()),
                    token: CallbackToken::new(),
                });
                let mut down = Down {
                    time: native_system_clock_client::uptime_millis(),
                    x: point.raw_x,
                    y: point.raw_y,
                    tracking: false,
                    pressed: true,
                    long_clicked: false,
                    long_press: long_press.clone(),
                };
                view.allocation()?.set_pressed(true)?;
                if self.button == Button::Back {
                    down.tracking = service.dispatch_nav_back(0, down.time, down.time, 0)?;
                } else {
                    view.view().perform_haptic_feedback(VIRTUAL_KEY, 0)?;
                }
                let previous = self
                    .down
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(down);
                if let Some(previous) = previous {
                    view.remove_queued_action(previous.long_press.as_ref())?;
                }
                let delay =
                    i64::from(crate::native_view_configuration::ViewConfiguration::long_press_timeout()?);
                view.post_queued_action(long_press, delay)?;
            }
            2 => {
                let move_to = event.point(0)?;
                let canceled = {
                    let mut down = self
                        .down
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    down.as_mut().and_then(|down| {
                        if down.pressed
                            && ((move_to.raw_x - down.x).abs() > self.touch_slop
                                || (move_to.raw_y - down.y).abs() > self.touch_slop)
                        {
                            down.pressed = false;
                            Some(down.long_press.clone())
                        } else {
                            None
                        }
                    })
                };
                if let Some(canceled) = canceled {
                    view.allocation()?.set_pressed(false)?;
                    view.remove_queued_action(canceled.as_ref())?;
                }
            }
            action @ (1 | 3) => {
                let down = self
                    .down
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                view.allocation()?.set_pressed(false)?;
                if let Some(down) = down {
                    let clicked = action == 1 && down.pressed && !down.long_clicked;
                    let now = native_system_clock_client::uptime_millis();
                    if action == 1 && !down.long_clicked && now - down.time > 150 {
                        view.view()
                            .perform_haptic_feedback(VIRTUAL_KEY_RELEASE, 0)?;
                    }
                    view.remove_queued_action(down.long_press.as_ref())?;
                    if self.button == Button::Back {
                        let flags = if clicked {
                            if down.tracking {
                                0x200
                            } else {
                                0
                            }
                        } else {
                            0x20
                        };
                        service.dispatch_nav_back(1, down.time, now, flags)?;
                    } else if clicked {
                        service.show_nav_ime_picker()?;
                    }
                    if clicked {
                        view.allocation()?.send_accessibility_event(VIEW_CLICKED)?;
                    }
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

struct CheckLongPress {
    button: Weak<KeyButtonView>,
    view: Weak<View>,
    token: CallbackToken,
}

impl QueuedViewAction for CheckLongPress {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let button = self.button.upgrade().ok_or_else(null_pointer_failure)?;
        let service = button.service.upgrade().ok_or_else(null_pointer_failure)?;
        let source = service.callbacks()?.active_reference()?;
        Ok(Some(QueuedActionRoot::new(
            Arc::new((button, service)),
            Some(SourceLease::Foreign(source)),
        )))
    }

    unsafe fn run(&self) -> Result {
        let (Some(button), Some(view)) = (self.button.upgrade(), self.view.upgrade()) else {
            return Ok(());
        };
        if !view.is_attached_to_window() || !view.is_pressed() {
            return Ok(());
        }
        let time = {
            let mut state = button
                .down
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(down) = state
                .as_mut()
                .filter(|down| down.long_press.token == self.token)
            else {
                return Ok(());
            };
            down.long_clicked = true;
            down.time
        };
        if button.button == Button::Back {
            let service = button.service.upgrade().ok_or_else(null_pointer_failure)?;
            let (_, _source) = service.active()?;
            service.dispatch_nav_back(
                0,
                time,
                native_system_clock_client::uptime_millis(),
                0x80,
            )?;
            view.reference()?
                .allocation()?
                .send_accessibility_event(VIEW_LONG_CLICKED)?;
        }
        Ok(())
    }
}
