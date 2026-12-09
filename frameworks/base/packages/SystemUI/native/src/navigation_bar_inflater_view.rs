// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavigationBarInflaterView.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationBarInflaterView resolves the product navigation layout through the
//! original Resources and populates both original XML hierarchies.
use crate::{
    key_button_view::{ButtonEffects, KeyButtonView},
    navigation_bar::layout_ids as ids,
    navigation_mode_controller::{ModeChangedListener, NavigationModeController},
    overview_proxy_service::OverviewProxyService,
    reverse_linear_layout,
};
use native_context_sdk::{Context, Error as ContextError};
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_layout_inflater_client::LayoutInflaterResident;
use native_linear_layout_client::LinearLayout;
use native_space_client::Space;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_throwable_sdk::{class_cast_message, null_pointer_failure, number_format_message, string_index_out_of_bounds_message};
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewResult,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{atomic::{AtomicI32, Ordering}, Arc, Weak},
};

pub(crate) const NAME: &str = "com.android.systemui.navigationbar.NavigationBarInflaterView";
pub(crate) const GESTURAL_MODE: i32 = 2;
const LANDSCAPE: i32 = 2;
const GONE: i32 = 8;

/// Actual inputs of NavigationBarModule's create/inflate call on its display.
pub(crate) struct InflationInputs {
    pub(super) context: Context,
    pub(super) modes: Arc<NavigationModeController>,
    pub(super) overview: Option<Arc<OverviewProxyService>>,
    pub(super) button_effects: Rc<dyn ButtonEffects>,
}

#[derive(Clone)]
struct ButtonInputs {
    overview: Option<Weak<OverviewProxyService>>,
    effects: Rc<dyn ButtonEffects>,
}

// Only the nesting of one original LayoutInflater call is carried here.
// Reference providers retain the Context and shared controllers separately.
thread_local! {
    static BAR_CONSTRUCTOR: RefCell<Option<Rc<InflationInputs>>> = const { RefCell::new(None) };
    static BUTTON_CONSTRUCTOR: RefCell<Option<ButtonInputs>> = const { RefCell::new(None) };
}

pub(crate) fn with_inflation_inputs<T>(inputs: Rc<InflationInputs>, inflate: impl FnOnce() -> T) -> T {
    within(&BAR_CONSTRUCTOR, inputs, inflate)
}

pub(super) fn original_inputs() -> Result<Rc<InflationInputs>, CallbackFailure> {
    BAR_CONSTRUCTOR.with(|slot| slot.borrow().clone()).ok_or_else(null_pointer_failure)
}

fn within<T: 'static, R>(slot: &'static std::thread::LocalKey<RefCell<Option<T>>>,
    value: T, body: impl FnOnce() -> R) -> R {
    struct Restore<T: 'static> {
        slot: &'static std::thread::LocalKey<RefCell<Option<T>>>,
        previous: Option<T>,
    }
    impl<T> Drop for Restore<T> {
        fn drop(&mut self) {
            let current = self.slot.with(|slot| slot.replace(self.previous.take()));
            drop(current);
        }
    }
    let previous = slot.with(|slot| slot.replace(Some(value)));
    let _restore = Restore { slot, previous };
    body()
}

pub(crate) fn construct_button(context: &ConstructorContext, xml: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let buttons = BUTTON_CONSTRUCTOR.with(|slot| slot.borrow().clone()).ok_or_else(null_pointer_failure)?;
    let overview = buttons.overview.as_ref().map(|overview| overview.upgrade().ok_or_else(null_pointer_failure))
        .transpose()?;
    KeyButtonView::construct(context, xml, overview.as_ref().map(Arc::downgrade), buttons.effects)
}

struct ModeListener {
    current: AtomicI32,
}

impl ModeChangedListener for ModeListener {
    fn on_navigation_mode_changed(&self, mode: i32) -> Result<(), CallbackFailure> {
        self.current.store(mode, Ordering::Relaxed);
        Ok(())
    }
}

struct ModeRegistration {
    modes: Weak<NavigationModeController>,
    registration: Arc<ModeListener>,
    attached: Cell<bool>,
}

impl ModeRegistration {
    fn unregister(&self) {
        if self.attached.replace(false) {
            if let Some(modes) = self.modes.upgrade() {
                let listener: Arc<dyn ModeChangedListener> = self.registration.clone();
                modes.remove_listener(&listener);
            }
        }
    }
}

impl Drop for ModeRegistration {
    fn drop(&mut self) {
        self.unregister();
    }
}

#[derive(Clone)]
struct OrientationLayout {
    root: ViewMember,
    touch_frame: ViewMember<crate::nearest_touch_frame::NearestTouchFrame>,
}

impl OrientationLayout {
    fn from_root(root: ViewResult) -> Result<Self, CallbackFailure> {
        let frame = crate::nearest_touch_frame::admit(find(root.view(), ids::NAV_BUTTONS)?)?;
        Ok(Self { root: root.into_member(), touch_frame: frame.member() })
    }
}

pub(super) struct Inflater {
    normal: LayoutInflaterResident,
    landscape: LayoutInflaterResident,
    // The derived configuration Context is a distinct, inflater-owned ContextImpl.
    // Its complete source is retained through the landscape inflater's final release.
    _landscape_context: Context,
    buttons: ButtonInputs,
    mode: ModeRegistration,
    layouts: RefCell<Option<[OrientationLayout; 2]>>,
    current_layout: RefCell<Option<String>>,
    last: [RefCell<Option<ViewMember>>; 2],
    alternative_order: Cell<bool>,
}

pub(crate) fn construct(context: &ConstructorContext, xml: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let inputs = original_inputs()?;
    let normal = LayoutInflaterResident::from_context(context)?;
    let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
    let configuration = resources.configuration()?.copy_of()?;
    configuration.set_orientation(LANDSCAPE)?;
    let landscape_context = inputs.context.create_configuration_context(Some(&configuration))
        .map_err(ContextError::into_callback_failure)?;
    let landscape = landscape_context.layout_inflater().map_err(ContextError::into_callback_failure)?;
    let listener = Arc::new(ModeListener { current: AtomicI32::new(0) });
    let fields = Inflater {
        normal, landscape, _landscape_context: landscape_context,
        buttons: ButtonInputs { overview: inputs.overview.as_ref().map(Arc::downgrade), effects: inputs.button_effects.clone() },
        mode: ModeRegistration { modes: Arc::downgrade(&inputs.modes), registration: listener.clone(),
            attached: Cell::new(false) },
        layouts: RefCell::new(None), current_layout: RefCell::new(None),
        last: [RefCell::new(None), RefCell::new(None)],
        alternative_order: Cell::new(false),
    };
    let declaration = INFLATER_CLASS.declare::<InflaterCallbacks>(fields, NAME);
    let view = FrameLayout::new_subclass(context, Some(xml), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?;
    let declared = INFLATER_CLASS.borrow(&view)?.ok_or_else(|| class_cast_message(None))?;
    let fields = declared.fields();
    fields.mode.attached.set(true);
    let initial = inputs.modes.add_listener(listener.clone())?;
    listener.current.store(initial, Ordering::Relaxed);
    Ok(view)
}

impl Inflater {
    fn finish_inflate(&self, view: &View) -> Result<(), CallbackFailure> {
        view.remove_all_views()?;
        let horizontal = self.normal.inflate_with_attach(ids::HORIZONTAL_LAYOUT, Some(view), false)?;
        view.add_view_default(Some(horizontal.view()))?;
        let vertical = self.normal.inflate_with_attach(ids::VERTICAL_LAYOUT, Some(view), false)?;
        view.add_view_default(Some(vertical.view()))?;
        let layouts = [OrientationLayout::from_root(horizontal)?, OrientationLayout::from_root(vertical)?];
        let old = self.layouts.replace(Some(layouts));
        drop(old);
        self.update_order()?;
        self.reinflate(view)
    }

    pub(super) fn layouts(&self) -> Result<[ViewMember; 2], CallbackFailure> {
        let layouts = self.layouts.borrow();
        Ok(layouts.as_ref().ok_or_else(null_pointer_failure)?.each_ref().map(|layout| layout.root.clone()))
    }

    pub(super) fn touch_frame(&self, view: &View, vertical: bool)
        -> Result<native_view_client::OwnedView<crate::nearest_touch_frame::NearestTouchFrame>, CallbackFailure> {
        let member = self.layouts.borrow().as_ref().ok_or_else(null_pointer_failure)?
            [usize::from(vertical)].touch_frame.clone();
        member.acquire(&view.owner())
    }

    fn default_layout(&self, view: &View) -> Result<String, CallbackFailure> {
        let resources = view.context()?.resources()?.ok_or_else(null_pointer_failure)?;
        let id = if self.mode.registration.current.load(Ordering::Relaxed) == GESTURAL_MODE {
            ids::LAYOUT_HANDLE
        } else if self.buttons.overview.as_ref().map(|overview| overview.upgrade().ok_or_else(null_pointer_failure))
            .transpose()?.is_some_and(|overview| overview.should_show_swipe_up_ui()) {
            ids::LAYOUT_QUICKSTEP
        } else {
            ids::LAYOUT_DEFAULT
        };
        resources.string(id).map_err(ResourceReadError::into_callback_failure)
    }

    pub(super) fn reinflate(&self, view: &View) -> Result<(), CallbackFailure> {
        let value = self.default_layout(view)?;
        if self.current_layout.borrow().as_ref() == Some(&value) {
            return Ok(());
        }
        for layout in self.layouts()? {
            clear_buttons(layout.rooted()?.view())?;
        }
        let layout = self.current_layout.replace(Some(value.clone()));
        drop(layout);
        let mut parts = value.splitn(3, ';');
        let start = parts.next().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        let center = parts.next().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        let end = parts.next().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        let roots = self.layouts()?;
        let context = view.context()?;
        // AOSP traverses starts, centers and ends across both orientation trees
        // in this order so that each tree's accessibility chain is identical.
        for (index, root) in roots.iter().enumerate() {
            self.inflate_buttons(&context, root.rooted()?.view(), ids::ENDS_GROUP, start, index, true)?;
        }
        for (index, root) in roots.iter().enumerate() {
            self.inflate_buttons(&context, root.rooted()?.view(), ids::CENTER_GROUP, center, index, false)?;
        }
        for root in &roots {
            let root = root.rooted()?;
            let ends = find(root.view(), ids::ENDS_GROUP)?;
            let spacer = Space::new(&context)?;
            let params = LinearLayout::layout_params(0, 0)?;
            LinearLayout::set_layout_weight(&params, 1.0)?;
            reverse_linear_layout::add_inflated_child(&ends, &spacer, Some(&params))?;
        }
        for (index, root) in roots.iter().enumerate() {
            self.inflate_buttons(&context, root.rooted()?.view(), ids::ENDS_GROUP, end, index, false)?;
        }
        Ok(())
    }

    fn inflate_buttons(&self, context: &ConstructorContext, root: &View, group: u32,
        specs: &str, index: usize, start: bool) -> Result<(), CallbackFailure> {
        let parent = find(root, group)?;
        let inflater = if index == 0 { &self.normal } else { &self.landscape };
        let on_button = |spec: &str| {
            let (name, size) = button_specification(spec)?;
            let Some(id) = button_layout(name) else { return Ok(()); };
            let button = within(&BUTTON_CONSTRUCTOR, self.buttons.clone(), ||
                inflater.inflate_with_attach(id, Some(parent.view()), false))?;
            let wrapper = apply_size(context, &button, size, index != 0, start)?;
            reverse_linear_layout::add_inflated_child(&parent, wrapper.as_ref().unwrap_or(&button), None)?;
            let previous = self.last[index].borrow().clone();
            if let Some(previous) = previous {
                let id = previous.rooted()?.view().id()?;
                button.view().set_accessibility_traversal_after(id)?;
            }
            let retired = self.last[index].replace(Some(button.into_member()));
            drop(retired);
            Ok::<_, CallbackFailure>(())
        };
        // String.split discards trailing empty elements. An interior empty
        // element still reaches createView as an unrecognized button.
        for spec in specs.trim_end_matches(',').split(',') {
            on_button(spec)?;
        }
        Ok(())
    }

    fn update_order(&self) -> Result<(), CallbackFailure> {
        for layout in self.layouts()? {
            let root = layout.rooted()?;
            for id in [ids::ENDS_GROUP, ids::CENTER_GROUP] {
                reverse_linear_layout::set_alternative_order(&find(root.view(), id)?, self.alternative_order.get())?;
            }
        }
        Ok(())
    }

    pub(super) fn mode(&self) -> i32 {
        self.mode.registration.current.load(Ordering::Relaxed)
    }

    pub(super) fn select_orientation(&self, vertical: bool, rotation: i32)
        -> Result<(), CallbackFailure> {
        let [horizontal, landscape] = self.layouts()?;
        horizontal.rooted()?.view().set_visibility(GONE)?;
        landscape.rooted()?.view().set_visibility(GONE)?;
        let current = if vertical { &landscape } else { &horizontal };
        current.rooted()?.view().set_visibility(0)?;
        let alternative = rotation == 1;
        if self.alternative_order.replace(alternative) != alternative {
            self.update_order()?;
        }
        Ok(())
    }
}

fn button_specification(spec: &str) -> Result<(&str, Option<&str>), CallbackFailure> {
    let Some((name, suffix)) = spec.split_once('[') else { return Ok((spec, None)); };
    let (size, _) = suffix.split_once(']').ok_or_else(|| string_index_out_of_bounds_message(None))?;
    Ok((name, Some(size)))
}

fn button_layout(name: &str) -> Option<u32> {
    Some(match name {
        "home" => ids::HOME,
        "back" => ids::BACK,
        "recent" => ids::RECENT_APPS,
        "right" | "menu_ime" => ids::MENU_IME,
        "left" | "space" => ids::KEY_SPACE,
        "clipboard" => ids::CLIPBOARD,
        "contextual" => ids::CONTEXTUAL,
        "home_handle" => ids::HOME_HANDLE,
        "ime_switcher" => ids::IME_SWITCHER,
        _ => return None,
    })
}

fn java_float(value: &str) -> Result<f32, CallbackFailure> {
    value.trim().trim_end_matches(['f', 'F', 'd', 'D']).parse::<f32>().map_err(|_| {
        number_format_message(Some(&format!("For input string: \"{value}\"").encode_utf16().collect::<Vec<_>>()))
    })
}

fn apply_size(context: &ConstructorContext, button: &ViewResult, size: Option<&str>,
    landscape: bool, start: bool) -> Result<Option<ViewResult>, CallbackFailure> {
    let Some(size) = size else { return Ok(None); };
    let weight = size.split_once('W');
    let absolute = size.split_once('A');
    if weight.is_some() || absolute.is_some() {
        let gravity = if size.ends_with("WC") {
            0x11 // CENTER
        } else if size.ends_with('C') {
            0x10 // CENTER_VERTICAL
        } else {
            match (landscape, start) {
                (true, true) => 0x30,        // TOP
                (true, false) => 0x50,       // BOTTOM
                (false, true) => 0x0080_0003,  // START
                (false, false) => 0x0080_0005, // END
            }
        };
        let params = if let Some((value, _)) = weight {
            let params = LinearLayout::layout_params(0, -1)?;
            LinearLayout::set_layout_weight(&params, java_float(value)?)?;
            params
        } else {
            let value = absolute.expect("absolute or weighted size").0;
            let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
            let density = resources.density().map_err(ResourceReadError::into_callback_failure)?;
            LinearLayout::layout_params((java_float(value)? * density) as i32, -1)?
        };
        return reverse_linear_layout::wrap(context, button, gravity, &params).map(Some);
    }
    let params = button.view().layout_params()?.ok_or_else(null_pointer_failure)?;
    let [width, height] = params.size()?;
    params.set_size_fields((width as f32 * java_float(size)?) as i32, height)?;
    Ok(None)
}

pub(super) fn find(view: &View, id: u32) -> Result<ViewResult, CallbackFailure> {
    view.find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure)
}

fn clear_buttons(layout: &View) -> Result<(), CallbackFailure> {
    let buttons = find(layout, ids::NAV_BUTTONS)?;
    let view = buttons.view();
    for index in 0..view.child_count()? {
        let group = view.child_at(index)?.ok_or_else(null_pointer_failure)?;
        group.view().remove_all_views()?;
    }
    Ok(())
}

pub(super) static INFLATER_CLASS: ViewClass<Inflater> = ViewClass::new();

struct InflaterCallbacks;

impl ViewOverrides<Inflater> for InflaterCallbacks {
    const CALLBACKS: ViewCallbacks<Inflater> = ViewCallbacks {
        on_finish_inflate: Some(|entry| entry.fields().finish_inflate(entry.view())),
        on_detached_from_window: Some(on_detached),
        ..ViewCallbacks::INHERITED
    };
}

fn on_detached(entry: ViewCallback<'_, Inflater>) -> Result<(), CallbackFailure> {
    entry.fields().mode.unregister();
    entry.view().on_detached_from_window_super()
}
