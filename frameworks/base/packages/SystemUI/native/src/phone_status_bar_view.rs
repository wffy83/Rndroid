// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The collapsed status bar's real FrameLayout, resources and display geometry.
use crate::{
    battery_meter_view::BatteryMeterView,
    status_bar_clock::Clock,
    status_bar_content_insets_provider::{StatusBarContentInsetsProvider, ids},
};
use native_configuration_client::Configuration;
use native_context_sdk::{DisplayCutout, WindowInsets};
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources, XmlParserSdkView};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewResult,
};
use std::{cell::{Cell, OnceCell, RefCell}, sync::{Arc, Weak}};

pub(super) const NAME: &str = "com.android.systemui.statusbar.phone.PhoneStatusBarView";

static CLASS: ViewClass<PhoneStatusBarView> = ViewClass::new();

pub(super) struct Bindings {
    pub(super) insets: Arc<StatusBarContentInsetsProvider>,
    pub(super) component: Weak<crate::reference_component_providers::ReferenceSysUIProviders>,
}

pub(super) struct PhoneStatusBarView {
    bindings: OnceCell<Bindings>,
    cutout_space: RefCell<Option<ViewMember>>,
    clock: RefCell<Option<ViewMember<Clock>>>,
    battery: RefCell<Option<ViewMember<BatteryMeterView>>>,
    rotation: Cell<i32>,
    display_size: Cell<Option<[i32; 4]>>,
    display_cutout: RefCell<Option<DisplayCutout>>,
    cutout_side_nudge: Cell<i32>,
}

impl PhoneStatusBarView {
    pub(super) fn construct(context: &ConstructorContext, attributes: &XmlParserSdkView,
        bindings: impl FnOnce() -> Result<Bindings, CallbackFailure>)
        -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            bindings: OnceCell::new(),
            cutout_space: RefCell::new(None),
            clock: RefCell::new(None),
            battery: RefCell::new(None),
            rotation: Cell::new(-1),
            display_size: Cell::new(None),
            display_cutout: RefCell::new(None),
            cutout_side_nudge: Cell::new(0),
        };
        let declaration = CLASS.declare::<PhoneStatusCallbacks>(fields, NAME);
        let view = FrameLayout::new_subclass(context, Some(attributes), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?;
        let declared = CLASS.borrow(&view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        fields.bindings.set(bindings()?).map_err(|_| null_pointer_failure())?;
        Ok(view)
    }

    fn update_resources(&self, view: &View) -> Result<(), CallbackFailure> {
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        self.cutout_side_nudge.set(dimension(&resources, ids::DISPLAY_CUTOUT_MARGIN_CONSUMPTION)?);
        self.update_height(view)
    }

    fn update_height(&self, view: &View) -> Result<(), CallbackFailure> {
        let waterfall_top = self.display_cutout.borrow().as_ref()
            .map_or(0, |cutout| cutout.waterfall_insets()[1]);
        let params = view.layout_params()?.ok_or_else(null_pointer_failure)?;
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let display = view.context()?.display()?.ok_or_else(null_pointer_failure)?;
        let display_cutout = display.cutout()?;
        let height = native_system_bar_utils_sdk::status_bar_height(&resources, display_cutout.as_ref())?;
        let [width, _] = params.size()?;
        params.set_size_fields(width, height.wrapping_sub(waterfall_top))?;

        let top = dimension(&resources, ids::STATUS_BAR_PADDING_TOP)?;
        let start = dimension(&resources, ids::STATUS_BAR_PADDING_START)?;
        let end = dimension(&resources, ids::STATUS_BAR_PADDING_END)?;
        let contents = view.find_view_by_id(ids::STATUS_BAR_CONTENTS as i32)?.ok_or_else(null_pointer_failure)?;
        contents.view().set_padding_relative(start, top, end, 0)?;
        let lights_out = view.find_view_by_id(ids::NOTIFICATION_LIGHTS_OUT as i32)?.ok_or_else(null_pointer_failure)?;
        lights_out.view().set_padding_relative(0, start, 0, 0)?;
        view.set_layout_params(Some(&params))
    }

    fn update_display_parameters(&self, view: &View) -> Result<bool, CallbackFailure> {
        let rotation = view.context()?.display()?.ok_or_else(null_pointer_failure)?.rotation()?;
        let rotation = match rotation { 1 | 2 | 3 => rotation, _ => 0 };
        let rotation_changed = self.rotation.replace(rotation) != rotation;
        let insets = WindowInsets::from_root_view(view)?.ok_or_else(null_pointer_failure)?;
        let cutout = insets.display_cutout().map_err(native_context_sdk::Error::into_callback_failure)?;
        let previous = self.display_cutout.borrow().clone();
        let cutout_changed = match (&previous, &cutout) {
            (None, None) => false,
            (Some(previous), Some(cutout)) => !previous.value_equals(cutout),
            _ => true,
        };
        if cutout_changed {
            drop(self.display_cutout.replace(cutout));
        }
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let size = resources.configuration()?.window_max_bounds()?;
        let size_changed = self.display_size.replace(Some(size)) != Some(size);
        Ok(rotation_changed || cutout_changed || size_changed)
    }

    fn update_cutout_location(&self, provider: &StatusBarContentInsetsProvider)
        -> Result<(), CallbackFailure> {
        let space = self.cutout_space.borrow().clone();
        let Some(space) = space else { return Ok(()); };
        let corner = provider.current_rotation_has_corner_cutout()?;
        let cutout = self.display_cutout.borrow().clone();
        space.with_rooted(|space| {
            let child = space.view();
            let Some(cutout) = cutout.as_ref() else {
                return child.set_visibility(8);
            };
            if cutout.is_empty().map_err(native_context_sdk::Error::into_callback_failure)? || corner {
                return child.set_visibility(8);
            }
            child.set_visibility(0)?;
            let params = child.layout_params()?.ok_or_else(null_pointer_failure)?;
            let [left, top, right, bottom] = cutout.bounding_rect_top();
            let nudge = self.cutout_side_nudge.get();
            params.set_size_fields(right.wrapping_sub(nudge).wrapping_sub(left.wrapping_add(nudge)),
                bottom.wrapping_sub(top))
        })
    }

    fn update_layout_for_cutout(&self, view: &View) -> Result<(), CallbackFailure> {
        self.update_height(view)?;
        let provider = &self.bindings.get().ok_or_else(null_pointer_failure)?.insets;
        self.update_cutout_location(provider)?;
        let (left, right) = provider.content_insets_for_rotation(self.rotation.get())?;
        let [_, top, _, bottom] = view.padding()?;
        view.set_padding([left, top, right, bottom])
    }

    fn dark_dispatcher(&self) -> Result<Arc<crate::dark_icon_dispatcher::DarkIconDispatcher>, CallbackFailure> {
        self.bindings.get().and_then(|bindings| bindings.component.upgrade())
            .ok_or_else(null_pointer_failure)?.dark_icon_dispatcher()
    }
}

fn dimension(resources: &Resources, id: u32) -> Result<i32, CallbackFailure> {
    resources.dimension(id).map_err(ResourceReadError::into_callback_failure)
}

struct PhoneStatusCallbacks;

impl ViewOverrides<PhoneStatusBarView> for PhoneStatusCallbacks {
    const CALLBACKS: ViewCallbacks<PhoneStatusBarView> = ViewCallbacks {
        on_finish_inflate: Some(finish_inflate),
        on_attached_to_window: Some(attached),
        on_detached_from_window: Some(detached),
        on_configuration_changed: Some(configuration_changed),
        on_apply_window_insets: Some(apply_insets),
        ..ViewCallbacks::INHERITED
    };
}

fn finish_inflate(entry: ViewCallback<'_, PhoneStatusBarView>)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    let battery = view.find_view_by_id(ids::BATTERY as i32)?
        .map(BatteryMeterView::admit).transpose()?.map(|view| view.member());
    let clock = view.find_view_by_id(ids::CLOCK as i32)?
        .map(Clock::admit).transpose()?.map(|view| view.member());
    drop(fields.battery.replace(battery));
    drop(fields.clock.replace(clock));
    // Both sides use the height inside status_bar_contents, including on tall cutout displays.
    for id in [ids::STATUS_BAR_START_SIDE_CONTENT, ids::START_SIDE_EXCEPT_HEADS_UP] {
        let child = view.find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure)?;
        let child = child.view();
        let params = child.layout_params()?.ok_or_else(null_pointer_failure)?;
        let [width, _] = params.size()?;
        params.set_size_fields(width, -1 /* MATCH_PARENT */)?;
        child.set_layout_params(Some(&params))?;
    }
    let space = view.find_view_by_id(ids::CUTOUT_SPACE_VIEW as i32)?.map(|space| space.into_member());
    drop(fields.cutout_space.replace(space));
    fields.update_resources(view)
}

fn attached(entry: ViewCallback<'_, PhoneStatusBarView>)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    view.on_attached_to_window_super()?;
    let dispatcher = fields.dark_dispatcher()?;
    let battery = fields.battery.borrow().clone().ok_or_else(null_pointer_failure)?;
    let clock = fields.clock.borrow().clone().ok_or_else(null_pointer_failure)?;
    let bound = (|| {
        let owner = view.owner();
        dispatcher.add_battery(&battery.acquire(&owner)?)?;
        dispatcher.add_clock(&clock.acquire(&owner)?)?;
        if fields.update_display_parameters(view)? {
            fields.update_layout_for_cutout(view)?;
        }
        Ok(())
    })();
    if bound.is_err() {
        dispatcher.remove_receiver(&battery);
        dispatcher.remove_receiver(&clock);
    }
    bound
}

fn detached(entry: ViewCallback<'_, PhoneStatusBarView>)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    let detached = view.on_detached_from_window_super();
    let released = fields.dark_dispatcher().map(|dispatcher| {
        if let Some(battery) = fields.battery.borrow().as_ref() { dispatcher.remove_receiver(battery); }
        if let Some(clock) = fields.clock.borrow().as_ref() { dispatcher.remove_receiver(clock); }
    });
    drop(fields.display_cutout.replace(None));
    detached.and(released)
}

fn configuration_changed(entry: ViewCallback<'_, PhoneStatusBarView>, _configuration: Option<&Configuration>)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    fields.update_resources(view)?;
    if fields.update_display_parameters(view)? {
        fields.update_layout_for_cutout(view)?;
        view.request_layout()?;
    }
    Ok(())
}

fn apply_insets(entry: ViewCallback<'_, PhoneStatusBarView>, insets: Option<&WindowInsetsValue>)
    -> Result<Option<WindowInsetsValue>, CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    if fields.update_display_parameters(view)? {
        fields.update_layout_for_cutout(view)?;
        view.request_layout()?;
    }
    view.on_apply_window_insets_super(insets)
}
