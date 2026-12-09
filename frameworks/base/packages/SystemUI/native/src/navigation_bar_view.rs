// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavigationBarView.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationBarView owns the real orientation hierarchies and their buttons.
use crate::{
    key_button_drawable::KeyButtonDrawable,
    key_button_view::{self, KeyButtonView},
    navigation_bar::layout_ids as ids,
    navigation_bar_inflater_view::{self as inflater, find, GESTURAL_MODE},
    navigation_dead_zone::DeadZone,
    navigation_handle,
    nearest_touch_frame,
    overview_proxy_service::OverviewProxyService,
};
use native_configuration_client::Configuration;
use native_frame_layout_client::FrameLayout;
use native_graphics_region_sdk::{Op, Region};
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember, ViewOverrides,
    ViewOwner, ViewResult,
};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Weak};

pub(crate) const NAME: &str = "com.android.systemui.navigationbar.NavigationBarView";
pub(crate) const FRAME_NAME: &str = "com.android.systemui.navigationbar.NavigationBarFrame";
pub(super) static NAVIGATION_CLASS: ViewClass<NavigationBarView> = ViewClass::new();
pub(super) static FRAME_CLASS: ViewClass<NavigationBarFrame> = ViewClass::new();
const MEASURE_SIZE: i32 = 0x3fff_ffff;
const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
const DISABLE_HOME: i32 = 0x0020_0000;
const DISABLE_BACK: i32 = 0x0040_0000;
const DISABLE_RECENTS: i32 = 0x0100_0000;
pub(crate) const HINT_BACK_ALT: i32 = 1;
pub(crate) const HINT_IME_SHOWN: i32 = 1 << 1;
pub(crate) const HINT_IME_SWITCHER: i32 = 1 << 2;
const DISPATCHED_BUTTONS: &[u32] = &[
    ids::BACK_BUTTON, ids::HOME_BUTTON, ids::HANDLE_BUTTON, ids::RECENTS_BUTTON,
    ids::IME_BUTTON, ids::ACCESSIBILITY_BUTTON, ids::MENU_CONTAINER,
];

#[derive(Clone)]
enum ButtonView {
    Key(ViewMember<Rc<KeyButtonView>>),
    Handle(ViewMember<navigation_handle::NavigationHandle>),
    Plain(ViewMember),
}

impl ButtonView {
    fn rooted(&self) -> Result<ViewResult, CallbackFailure> {
        match self {
            Self::Key(button) => button.rooted(),
            Self::Handle(handle) => handle.rooted(),
            Self::Plain(view) => view.rooted(),
        }
    }
}

struct ButtonDispatcher {
    id: u32,
    // Same original button before and after view detachment, without a
    // reverse strong link to NavigationBarView's outward graph.
    views: RefCell<Vec<ButtonView>>,
    current: RefCell<Option<ViewMember>>,
    alpha: Cell<Option<f32>>,
    dark_intensity: Cell<Option<f32>>,
    visibility: Cell<i32>,
    icon: RefCell<Option<Rc<KeyButtonDrawable>>>,
}

impl ButtonDispatcher {
    fn new(id: u32) -> Self {
        Self {
            id, views: RefCell::new(Vec::new()), current: RefCell::new(None),
            alpha: Cell::new(None), dark_intensity: Cell::new(None), visibility: Cell::new(VISIBLE),
            icon: RefCell::new(None),
        }
    }

    fn add(&self, view: &ViewResult) -> Result<(), CallbackFailure> {
        let handle = navigation_handle::CLASS.borrow(view)?;
        let member = if let Some(handle) = &handle {
            ButtonView::Handle(handle.member())
        } else if let Some(key) = key_button_view::CLASS.borrow(view)? {
            ButtonView::Key(key.member())
        } else {
            ButtonView::Plain(view.member().clone())
        };
        self.views.borrow_mut().push(member);
        if let Some(alpha) = self.alpha.get() {
            if let Some(handle) = &handle {
                handle.fields().set_alpha(handle.view(), alpha)?;
            } else {
                view.view().set_alpha(alpha)?;
            }
        }
        view.view().set_visibility(self.visibility.get())?;
        if let (Some(handle), Some(intensity)) = (handle, self.dark_intensity.get()) {
            handle.fields().set_dark_intensity(handle.view(), intensity)?;
        }
        let icon = self.icon.borrow().clone();
        if let Some(icon) = icon {
            ImageView::set_drawable(view.view(), Some(icon.drawable()))?;
        }
        Ok(())
    }

    fn clear(&self) {
        let old = std::mem::take(&mut *self.views.borrow_mut());
        drop(old);
    }

    fn select(&self, root: &View) -> Result<(), CallbackFailure> {
        let view = root.find_view_by_id(self.id as i32)?;
        let old = self.current.replace(view.as_ref().map(|view| view.member().clone()));
        drop(old);
        let icon = self.icon.borrow().clone();
        if let Some(icon) = icon {
            native_view_client::set_drawable_view_callback(icon.drawable(), view.as_ref().map(|view| view.view()))?;
        }
        if let Some(view) = view {
            view.view().set_translation_x(0.0)?;
            view.view().set_translation_y(0.0)?;
        }
        Ok(())
    }

    fn set_alpha(&self, owner: &ViewOwner<'_>, value: f32) -> Result<(), CallbackFailure> {
        let current = (self.alpha.get().unwrap_or(1.0) * 255.0) as i32;
        let next = (value * 255.0) as i32;
        if current == next {
            return Ok(());
        }
        let value = next as f32 / 255.0;
        self.alpha.set(Some(value));
        let views = self.views.borrow().clone();
        for view in views {
            match view {
                ButtonView::Handle(handle) => {
                    let handle = handle.acquire(owner)?;
                    handle.fields().set_alpha(handle.view(), value)?;
                }
                _ => view.rooted()?.view().set_alpha(value)?,
            }
        }
        Ok(())
    }

    fn set_visibility(&self, value: i32) -> Result<(), CallbackFailure> {
        if self.visibility.replace(value) == value { return Ok(()); }
        let views = self.views.borrow().clone();
        for view in views {
            view.rooted()?.view().set_visibility(value)?;
        }
        Ok(())
    }

    fn set_dark_intensity(&self, owner: &ViewOwner<'_>, value: f32) -> Result<(), CallbackFailure> {
        self.dark_intensity.set(Some(value));
        let icon = self.icon.borrow().clone();
        if let Some(icon) = icon {
            icon.set_dark_intensity(value)?;
        }
        let views = self.views.borrow().clone();
        for view in views {
            if let ButtonView::Handle(handle) = view {
                let handle = handle.acquire(owner)?;
                handle.fields().set_dark_intensity(handle.view(), value)?;
            } else {
                view.rooted()?;
            }
        }
        Ok(())
    }

    fn set_icon(&self, icon: Rc<KeyButtonDrawable>) -> Result<(), CallbackFailure> {
        let retired = self.icon.replace(Some(icon.clone()));
        drop(retired);
        if let Some(intensity) = self.dark_intensity.get() {
            icon.set_dark_intensity(intensity)?;
        }
        let views = self.views.borrow().clone();
        for view in views {
            ImageView::set_drawable(view.rooted()?.view(), Some(icon.drawable()))?;
        }
        let active = self.current.borrow().clone();
        if let Some(view) = active {
            native_view_client::set_drawable_view_callback(icon.drawable(), Some(view.rooted()?.view()))?;
        } else {
            native_view_client::set_drawable_view_callback(icon.drawable(), None)?;
        }
        Ok(())
    }
}

pub(super) struct NavigationBarView {
    inflater: RefCell<Option<ViewMember<inflater::Inflater>>>,
    buttons: Vec<ButtonDispatcher>,
    vertical: Cell<bool>,
    rotation: Cell<i32>,
    overview: Option<Weak<OverviewProxyService>>,
    report_regions: Cell<bool>,
    transitions: RefCell<std::rc::Weak<crate::navigation_bar_transitions::NavigationBarTransitions>>,
    icon_configuration: Cell<Option<IconConfiguration>>,
    icon_state: Cell<ButtonState>,
    dead_zone: RefCell<Option<Rc<DeadZone>>>,
    on_first_attach: RefCell<Option<Box<dyn FnOnce() -> Result<(), CallbackFailure>>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IconConfiguration {
    density: i32,
    orientation: i32,
    direction: i32,
    quickstep: bool,
    docked: bool,
}

/// The original per-display NavigationBar state passed into its view policy.
#[derive(Clone, Copy, Default)]
pub(crate) struct ButtonState {
    pub disabled: i32,
    pub hints: i32,
    pub handling_gestures: bool,
    pub ime_draws_nav_bar: bool,
    pub ime_can_render_buttons: bool,
    pub overview_enabled: bool,
    pub overview_selected: bool,
    pub defer_auxiliary_buttons: bool,
    pub screen_pinned: bool,
    pub secondary_display: bool,
    pub docked: bool,
    pub car_mode: bool,
    pub show_accessibility: bool,
}

pub(crate) fn construct(context: &ConstructorContext, xml: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let inputs = inflater::original_inputs()?;
    let fields = NavigationBarView {
        inflater: RefCell::new(None),
        buttons: DISPATCHED_BUTTONS.iter().copied().map(ButtonDispatcher::new).collect(),
        vertical: Cell::new(false), rotation: Cell::new(-1),
        overview: inputs.overview.as_ref().map(std::sync::Arc::downgrade),
        report_regions: Cell::new(false),
        icon_configuration: Cell::new(None),
        icon_state: Cell::new(ButtonState::default()),
        dead_zone: RefCell::new(None),
        transitions: RefCell::new(std::rc::Weak::new()),
        on_first_attach: RefCell::new(None),
    };
    let declaration = NAVIGATION_CLASS.declare::<NavigationCallbacks>(fields, NAME);
    FrameLayout::new_subclass(context, Some(xml), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)
}

pub(crate) fn construct_frame(context: &ConstructorContext, xml: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let fields = NavigationBarFrame { dead_zone: RefCell::new(None) };
    let declaration = FRAME_CLASS.declare::<FrameCallbacks>(fields, FRAME_NAME);
    FrameLayout::new_subclass(context, Some(xml), &FRAME_NAME.encode_utf16().collect::<Vec<_>>(), declaration)
}

pub(super) struct NavigationBarFrame {
    dead_zone: RefCell<Option<Rc<DeadZone>>>,
}

pub(crate) fn set_dead_zone(
    frame: &OwnedView<NavigationBarFrame>, bar: &OwnedView<NavigationBarView>, dead_zone: Rc<DeadZone>,
) -> Result<(), CallbackFailure> {
    let old = frame.fields().dead_zone.replace(Some(dead_zone.clone()));
    drop(old);
    let fields = bar.fields();
    dead_zone.on_configuration_changed(bar.view(), fields.rotation.get())?;
    let old = fields.dead_zone.replace(Some(dead_zone));
    drop(old);
    Ok(())
}

impl NavigationBarView {
    fn inflater(&self, bar: &View) -> Result<OwnedView<inflater::Inflater>, CallbackFailure> {
        let member = self.inflater.borrow().clone().ok_or_else(null_pointer_failure)?;
        member.acquire(&bar.owner())
    }

    fn finish_inflate(&self, view: &View) -> Result<(), CallbackFailure> {
        let child = inflater::INFLATER_CLASS.own(find(view, ids::NAVIGATION_INFLATER)?)?
            .ok_or_else(|| class_cast_message(None))?;
        let old = self.inflater.replace(Some(child.member()));
        drop(old);
        self.collect_buttons(child.fields())?;
        self.reorient(view, child.fields())?;
        self.update_icons(view, child.fields().mode())
    }

    fn collect_buttons(&self, inflater: &inflater::Inflater) -> Result<(), CallbackFailure> {
        for dispatcher in &self.buttons {
            dispatcher.clear();
        }
        for layout in inflater.layouts()? {
            let root = layout.rooted()?;
            for id in [ids::ENDS_GROUP, ids::CENTER_GROUP] {
                let group = find(root.view(), id)?;
                self.collect_children(group.view())?;
            }
        }
        Ok(())
    }

    fn collect_children(&self, group: &View) -> Result<(), CallbackFailure> {
        for index in 0..group.child_count()? {
            let child = group.child_at(index)?.ok_or_else(null_pointer_failure)?;
            let id = child.view().id()? as u32;
            if let Some(dispatcher) = self.buttons.iter().find(|dispatcher| dispatcher.id == id) {
                dispatcher.add(&child)?;
            }
            if child.is_view_group() {
                self.collect_children(child.view())?;
            }
        }
        Ok(())
    }

    fn reorient(&self, view: &View, inflater: &inflater::Inflater) -> Result<(), CallbackFailure> {
        let resources = view.context()?.resources()?.ok_or_else(null_pointer_failure)?;
        let rotation = resources.configuration()?.window_rotation()?;
        let changed = self.rotation.replace(rotation) != rotation;
        let dead_zone = self.dead_zone.borrow().clone();
        if changed {
            if let Some(dead_zone) = dead_zone {
                dead_zone.on_configuration_changed(view, rotation)?;
            }
        }
        let vertical = self.vertical.get();
        inflater.select_orientation(vertical, rotation)?;
        let layouts = inflater.layouts()?;
        let root = layouts[usize::from(vertical)].rooted()?;
        for dispatcher in &self.buttons {
            dispatcher.select(root.view())?;
        }
        Ok(())
    }

    fn button(&self, id: u32) -> Result<&ButtonDispatcher, CallbackFailure> {
        self.buttons.iter().find(|button| button.id == id).ok_or_else(null_pointer_failure)
    }

    fn update_icons(&self, view: &View, mode: i32) -> Result<(), CallbackFailure> {
        let context = view.context()?;
        let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
        let configuration = resources.configuration()?;
        let state = self.icon_state.get();
        let quickstep = self.overview.as_ref().map(|overview| overview.upgrade().ok_or_else(null_pointer_failure))
            .transpose()?.is_some_and(|overview| overview.should_show_swipe_up_ui());
        let signature = IconConfiguration {
            density: configuration.density_dpi()?,
            orientation: configuration.orientation(),
            direction: configuration.layout_direction()?,
            quickstep,
            docked: state.docked,
        };
        if self.icon_configuration.get() != Some(signature) {
            let base = context.theme()?.ok_or_else(null_pointer_failure)?;
            let light = navigation_handle::themed(&resources, &base, ids::LIGHT_ICON_THEME)?;
            let dark = navigation_handle::themed(&resources, &base, ids::DARK_ICON_THEME)?;
            let back = if quickstep { ids::ICON_QUICKSTEP_BACK } else { ids::ICON_BACK };
            let home = if quickstep { ids::ICON_QUICKSTEP_HOME } else { ids::ICON_HOME };
            let recent = if state.docked { ids::ICON_DOCKED } else { ids::ICON_RECENTS };
            for (button, resource, shadow) in [
                (ids::BACK_BUTTON, back, true),
                (ids::HOME_BUTTON, home, true),
                (ids::RECENTS_BUTTON, recent, true),
                (ids::IME_BUTTON, ids::ICON_IME, false),
                (ids::ACCESSIBILITY_BUTTON, ids::ICON_ACCESSIBILITY, false),
            ] {
                // NavigationBarView's fields are borrowed only by its original main owner.
                let icon = Rc::new(unsafe { KeyButtonDrawable::new(&resources, &light, &dark, resource, shadow) }?);
                self.button(button)?.set_icon(icon)?;
            }
            self.icon_configuration.set(Some(signature));
        }
        let alt_back = state.hints & HINT_BACK_ALT != 0;
        let gestural = mode == GESTURAL_MODE;
        let vertical = self.vertical.get();
        let back_degrees = match (alt_back, signature.direction == 1) {
            (true, true) => 90.0,
            (true, false) => -90.0,
            _ => 0.0,
        };
        let back_y = if alt_back && !gestural && !quickstep && !vertical {
            -resources.dimension_float(ids::BACK_IME_OFFSET).map_err(ResourceReadError::into_callback_failure)?
        } else {
            0.0
        };
        for (button, degrees, y) in [
            (ids::BACK_BUTTON, back_degrees, back_y),
            (ids::HOME_BUTTON, if vertical && !state.car_mode { 90.0 } else { 0.0 }, 0.0),
            (ids::RECENTS_BUTTON, if vertical && state.docked { 90.0 } else { 0.0 }, 0.0),
        ] {
            let icon = self.button(button)?.icon.borrow().clone().ok_or_else(null_pointer_failure)?;
            icon.orient(degrees, y)?;
        }
        self.update_visibility(view, state, mode)
    }

    fn update_visibility(&self, view: &View, state: ButtonState, mode: i32) -> Result<(), CallbackFailure> {
        let gestural = mode == GESTURAL_MODE;
        let ime_rendering = state.ime_draws_nav_bar && state.ime_can_render_buttons
            && state.hints & HINT_IME_SHOWN != 0;
        let mut home = gestural || state.disabled & DISABLE_HOME != 0;
        let mut recent = state.car_mode || state.secondary_display || state.disabled & DISABLE_RECENTS != 0;
        let handle = recent && state.disabled & DISABLE_HOME != 0;
        let mut back = (state.hints & HINT_BACK_ALT == 0
            && (state.handling_gestures || state.disabled & DISABLE_BACK != 0)) || ime_rendering;
        if state.overview_enabled {
            recent |= mode != crate::navigation_mode_controller::THREE_BUTTON;
            if state.screen_pinned && !gestural {
                back = false;
                home = false;
            }
        } else if state.screen_pinned {
            back = false;
            recent = false;
        }
        let a11y = state.show_accessibility;
        let ime = !a11y && !ime_rendering && state.hints & HINT_IME_SWITCHER != 0;
        for (id, hidden) in [
            (ids::BACK_BUTTON, back), (ids::HOME_BUTTON, home), (ids::RECENTS_BUTTON, recent || !state.overview_selected),
            (ids::HANDLE_BUTTON, handle), (ids::IME_BUTTON, !ime || state.defer_auxiliary_buttons),
            (ids::ACCESSIBILITY_BUTTON, !a11y || state.defer_auxiliary_buttons),
        ] {
            self.button(id)?.set_visibility(if hidden { INVISIBLE } else { VISIBLE })?;
        }
        self.notify_active_regions(view)
    }

    fn measure(&self, view: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let member = self.inflater.borrow().clone();
        if let Some(member) = member {
            let inflater = member.acquire(&view.owner())?;
            let w = width & MEASURE_SIZE;
            let h = height & MEASURE_SIZE;
            let vertical = w > 0 && h > w && inflater.fields().mode() != GESTURAL_MODE;
            if self.vertical.replace(vertical) != vertical {
                self.reorient(view, inflater.fields())?;
                self.update_icons(view, inflater.fields().mode())?;
            }
        }
        FrameLayout::on_measure(view, width, height)
    }

    fn notify_active_regions(&self, view: &View) -> Result<(), CallbackFailure> {
        if !self.report_regions.get() { return Ok(()); }
        let Some(overview) = &self.overview else { return Ok(()); };
        let overview = overview.upgrade().ok_or_else(null_pointer_failure)?;
        let region = Region::new()?;
        let inflater = self.inflater(view)?;
        let touch = inflater.fields().touch_frame(inflater.view(), self.vertical.get())?;
        drop(inflater);
        let cache = nearest_touch_frame::full_touchable_child_regions(&touch)?;
        for dispatcher in &self.buttons {
            if matches!(dispatcher.id, ids::HANDLE_BUTTON | ids::MENU_CONTAINER)
                || dispatcher.visibility.get() != VISIBLE {
                continue;
            }
            let view = dispatcher.current.borrow().clone();
            if let Some(view) = view {
                let bounds = if let Some((_, bounds)) = cache.iter()
                    .find(|(child, _)| child.member().is_same_object(&view)) {
                    *bounds
                } else {
                    screen_bounds(view.rooted()?.view())?
                };
                region.op(Some(&Region::from_bounds(bounds)?), Some(Op::Union))?;
            }
        }
        overview.on_active_nav_bar_region_changed(Some(region))
    }
}

fn screen_bounds(view: &View) -> Result<[i32; 4], CallbackFailure> {
    let mut location = [0; 2];
    view.location_on_screen(Some(&mut location))?;
    let [left, top, right, bottom] = view.bounds()?;
    let [x, y] = location;
    Ok([x, y, x.wrapping_add(right.wrapping_sub(left)), y.wrapping_add(bottom.wrapping_sub(top))])
}

/// The owning NavigationBar re-evaluates product mode and Quickstep home package.
pub(crate) fn needs_reorient(bar: &OwnedView<NavigationBarView>, rotation: i32) -> bool {
    bar.fields().rotation.get() != rotation
}

pub(crate) fn nav_mode(bar: &OwnedView<NavigationBarView>) -> Result<i32, CallbackFailure> {
    Ok(bar.fields().inflater(bar.view())?.fields().mode())
}

pub(crate) fn current_nav_buttons(bar: &OwnedView<NavigationBarView>)
    -> Result<OwnedView<nearest_touch_frame::NearestTouchFrame>, CallbackFailure> {
    let inflater = bar.fields().inflater(bar.view())?;
    inflater.fields().touch_frame(inflater.view(), bar.fields().vertical.get())
}

pub(crate) fn set_transitions(bar: &OwnedView<NavigationBarView>,
    transitions: std::rc::Weak<crate::navigation_bar_transitions::NavigationBarTransitions>) {
    bar.fields().transitions.replace(transitions);
}

pub(crate) fn update_layout(bar: &OwnedView<NavigationBarView>) -> Result<(), CallbackFailure> {
    let fields = bar.fields();
    {
        let inflater = fields.inflater(bar.view())?;
        inflater.fields().reinflate(inflater.view())?;
        fields.collect_buttons(inflater.fields())?;
        fields.reorient(bar.view(), inflater.fields())?;
        fields.update_icons(bar.view(), inflater.fields().mode())?;
    }
    bar.view().request_layout()
}

pub(crate) fn apply_button_state(bar: &OwnedView<NavigationBarView>, state: ButtonState) -> Result<(), CallbackFailure> {
    let fields = bar.fields();
    fields.icon_state.set(state);
    let mode = nav_mode(bar)?;
    fields.update_icons(bar.view(), mode)
}

/// Original one-shot NavigationBarController attach listener for status-bar
/// registration's IME state, including a view attached before listener setup.
pub(crate) fn on_first_attach(bar: &OwnedView<NavigationBarView>,
    callback: Box<dyn FnOnce() -> Result<(), CallbackFailure>>) -> Result<(), CallbackFailure> {
    if bar.view().is_attached_to_window()? {
        return callback();
    }
    let retired = bar.fields().on_first_attach.replace(Some(callback));
    drop(retired);
    Ok(())
}

pub(crate) fn set_report_regions(bar: &OwnedView<NavigationBarView>, enabled: bool) -> Result<(), CallbackFailure> {
    let fields = bar.fields();
    fields.report_regions.set(enabled);
    fields.notify_active_regions(bar.view())
}

pub(crate) fn set_dark_intensity(bar: &OwnedView<NavigationBarView>, value: f32) -> Result<(), CallbackFailure> {
    let fields = bar.fields();
    let owner = bar.view().owner();
    for dispatcher in fields.buttons.iter().rev() {
        dispatcher.set_dark_intensity(&owner, value)?;
    }
    let transitions = fields.transitions.borrow().upgrade();
    if let Some(transitions) = transitions {
        transitions.apply_dark_intensity(value)?;
    }
    Ok(())
}

pub(crate) fn set_button_alpha(bar: &OwnedView<NavigationBarView>, id: u32, alpha: f32) -> Result<(), CallbackFailure> {
    bar.fields().button(id)?.set_alpha(&bar.view().owner(), alpha)
}

pub(crate) fn set_button_visibility(bar: &OwnedView<NavigationBarView>, id: u32, visibility: i32)
    -> Result<(), CallbackFailure> {
    let fields = bar.fields();
    fields.button(id)?.set_visibility(visibility)?;
    fields.notify_active_regions(bar.view())
}

pub(crate) fn abort_home_button(bar: &OwnedView<NavigationBarView>) -> Result<(), CallbackFailure> {
    let views = bar.fields().button(ids::HOME_BUTTON)?.views.borrow().clone();
    let owner = bar.view().owner();
    for button in views {
        if let ButtonView::Key(key) = button {
            let key = key.acquire(&owner)?;
            key.fields().abort_current_gesture(key.view())?;
        } else {
            button.rooted()?;
        }
    }
    Ok(())
}

struct NavigationCallbacks;

impl ViewOverrides<NavigationBarView> for NavigationCallbacks {
    const CALLBACKS: ViewCallbacks<NavigationBarView> = ViewCallbacks {
        on_finish_inflate: Some(|entry| entry.fields().finish_inflate(entry.view())),
        on_attached_to_window: Some(on_attached_to_window),
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(on_layout),
        on_configuration_changed: Some(on_configuration_changed),
        intercept_touch_event: Some(intercept_touch),
        on_touch_event: Some(handle_touch),
        ..ViewCallbacks::INHERITED
    };
}

fn on_attached_to_window(entry: ViewCallback<'_, NavigationBarView>) -> Result<(), CallbackFailure> {
    entry.view().on_attached_to_window_super()?;
    let callback = entry.fields().on_first_attach.borrow_mut().take();
    if let Some(callback) = callback {
        callback()?;
    }
    Ok(())
}

fn on_layout(entry: ViewCallback<'_, NavigationBarView>, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    FrameLayout::on_layout(entry.view(), changed, [left, top, right, bottom])?;
    if let Some(transitions) = fields.transitions.borrow().upgrade() {
        transitions.apply_lights_out(false, true)?;
    }
    fields.notify_active_regions(entry.view())
}

fn on_configuration_changed(entry: ViewCallback<'_, NavigationBarView>, _configuration: Option<&Configuration>)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    let inflater = fields.inflater(view)?;
    fields.reorient(view, inflater.fields())?;
    fields.update_icons(view, inflater.fields().mode())
}

struct FrameCallbacks;

impl ViewOverrides<NavigationBarFrame> for FrameCallbacks {
    const CALLBACKS: ViewCallbacks<NavigationBarFrame> = ViewCallbacks {
        dispatch_touch_event: Some(dispatch_frame_touch),
        ..ViewCallbacks::INHERITED
    };
}

fn dispatch_frame_touch(entry: ViewCallback<'_, NavigationBarFrame>, event: BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    if event.action()? == 4 {
        let dead_zone = entry.fields().dead_zone.borrow().clone();
        if let Some(dead_zone) = dead_zone {
            return dead_zone.on_outside_touch(event);
        }
    }
    entry.view().super_dispatch_touch_event(event)
}

fn intercept_touch(entry: ViewCallback<'_, NavigationBarView>, event: BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    let dead_zone = entry.fields().dead_zone.borrow().clone();
    if let Some(dead_zone) = dead_zone {
        if dead_zone.should_consume(entry.view(), event)? {
            return Ok(true);
        }
    }
    entry.view().super_on_intercept_touch_event(event)
}

fn handle_touch(entry: ViewCallback<'_, NavigationBarView>, event: BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    let dead_zone = entry.fields().dead_zone.borrow().clone();
    if let Some(dead_zone) = dead_zone {
        dead_zone.should_consume(entry.view(), event)?;
    }
    entry.view().super_on_touch_event(event)
}
