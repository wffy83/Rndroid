// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/shade/NotificationShadeWindowView.java
// Copyright (C) 2020 The Android Open Source Project

//! NotificationShadeWindowView, its original parameters, and the MAIN touch dispatch.
use native_context_sdk::{Context, WindowInsets};
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{XmlParserSdkView, XmlResourceParser};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{
    ConstructorContext, OwnedView, LayoutParams, LayoutParamsClass, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

pub(crate) const NAME: &str = "com.android.systemui.shade.NotificationShadeWindowView";
static CLASS: ViewClass<NotificationShadeWindowView> = ViewClass::new();
static PARAMS: LayoutParamsClass<ShadeLayoutParams> =
    LayoutParamsClass::new("com.android.systemui.shade.NotificationShadeWindowView$LayoutParams");
const SYSTEM_BARS: i32 = 1 | 2 | 4 | (1 << 9);

/// The original controller's interaction handlers receive the same touch event for every phase.
pub(crate) trait InteractionEventHandler {
    fn handle_dispatch_touch_event(&self, view: &View, event: &BorrowedMotionEvent)
        -> Result<Option<bool>, CallbackFailure>;
    fn dispatch_touch_event_complete(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn should_intercept_touch_event(&self, _event: &BorrowedMotionEvent)
        -> Result<bool, CallbackFailure> { Ok(false) }
    fn did_intercept(&self, _event: &BorrowedMotionEvent) -> Result<(), CallbackFailure> { Ok(()) }
    fn handle_touch_event(&self, _view: &View, _event: &BorrowedMotionEvent)
        -> Result<bool, CallbackFailure> { Ok(false) }
    fn did_not_handle_touch_event(&self, _event: &BorrowedMotionEvent) -> Result<(), CallbackFailure> { Ok(()) }
    fn intercept_media_key(&self, _event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    fn dispatch_key_event(&self, event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure>;
    fn dispatch_key_event_pre_ime(&self, _event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    fn retire(&self) -> Result<(), CallbackFailure>;
}

pub(crate) struct NotificationShadeWindowView {
    left_inset: Cell<i32>,
    right_inset: Cell<i32>,
    // The controller retaining the real root supplies a bounded outward lease
    // for each dispatch. The root's resident declaration keeps only a weak edge.
    interaction: RefCell<Option<Weak<dyn InteractionEventHandler>>>,
}

struct ShadeLayoutParams {
    ignore_right_inset: Cell<bool>,
}

impl NotificationShadeWindowView {
    fn interaction(&self) -> Result<Rc<dyn InteractionEventHandler>, CallbackFailure> {
        self.interaction.borrow().as_ref().and_then(Weak::upgrade).ok_or_else(null_pointer_failure)
    }

    fn apply_window_insets(&self, view: &View, insets: &WindowInsets)
        -> Result<(), CallbackFailure> {
        let system = insets.insets_ignoring_visibility(SYSTEM_BARS)
            .map_err(native_context_sdk::Error::into_callback_failure)?.values();
        let padding = view.padding()?;
        let reset_padding = if view.fits_system_windows()? {
            padding[1] != system[1] || padding[3] != system[3]
        } else {
            padding != [0; 4]
        };
        if reset_padding {
            view.set_padding([0; 4])?;
        }

        self.left_inset.set(0);
        self.right_inset.set(0);
        let root = WindowInsets::from_root_view(view)?.ok_or_else(null_pointer_failure)?;
        let cutout = root.display_cutout().map_err(native_context_sdk::Error::into_callback_failure)?;
        let safe = match cutout {
            Some(cutout) => cutout.safe_insets().map_err(native_context_sdk::Error::into_callback_failure)?,
            None => [0; 4],
        };
        // NotificationInsetsImpl is the Reference product's bound implementation.
        self.left_inset.set(system[0].max(safe[0]));
        self.right_inset.set(system[2].max(safe[2]));
        self.apply_margins(view)
    }

    fn apply_margins(&self, view: &View) -> Result<(), CallbackFailure> {
        for index in 0..view.child_count()? {
            let child = view.child_at(index)?.ok_or_else(null_pointer_failure)?;
            let Some(params) = child.view().layout_params()? else { continue; };
            let update = PARAMS.with(&params, |fields| {
                Ok(fields.is_some_and(|fields| !fields.ignore_right_inset.get()))
            })?;
            if !update {
                continue;
            }
            let Some(mut margins) = FrameLayout::layout_params_margins_if_frame(&params)? else { continue; };
            let left = self.left_inset.get();
            let right = self.right_inset.get();
            if margins[0] != left || margins[2] != right {
                margins[0] = left;
                margins[2] = right;
                params.set_margin_fields(margins)?;
                child.view().request_layout()?;
            }
        }
        Ok(())
    }
}

/// ShadeModule's constructor is reached through the actual LayoutInflater for the root.
pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let fields = NotificationShadeWindowView {
        left_inset: Cell::new(0), right_inset: Cell::new(0), interaction: RefCell::new(None),
    };
    let declaration = CLASS.declare::<ShadeWindowCallbacks>(fields, NAME);
    let view = FrameLayout::new_subclass(context, Some(attrs), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?;
    view.view().set_motion_event_splitting_enabled(false)?;
    Ok(view)
}

/// Adds the live interaction handler before SystemUI admits this ViewRoot to WindowManager.
pub(crate) fn set_interaction_event_handler(view: &OwnedView<NotificationShadeWindowView>,
    handler: Option<&Rc<dyn InteractionEventHandler>>) {
    drop(view.fields().interaction.replace(handler.map(Rc::downgrade)));
}

/// Uses the original application Context's LayoutInflater and packaged shade resource.
pub(crate) fn inflate(context: &Context, basic_ui_validation: bool)
    -> Result<OwnedView<NotificationShadeWindowView>, CallbackFailure> {
    let inflater = context.layout_inflater().map_err(native_context_sdk::Error::into_callback_failure)?;
    let layout = if basic_ui_validation { crate::resources::BASIC_NOTIFICATION_SHADE }
        else { crate::status_bar_content_insets_provider::ids::SUPER_NOTIFICATION_SHADE };
    CLASS.own(inflater.outward()?.inflate(layout, None)?)?.ok_or_else(|| class_cast_message(None))
}

struct ShadeWindowCallbacks;

impl ViewOverrides<NotificationShadeWindowView> for ShadeWindowCallbacks {
    const CALLBACKS: ViewCallbacks<NotificationShadeWindowView> = ViewCallbacks {
        generate_layout_params: Some(generate_layout_params),
        generate_default_layout_params: Some(generate_default_layout_params),
        on_apply_window_insets: Some(apply_window_insets),
        on_attached_to_window: Some(on_attached),
        dispatch_touch_event: Some(dispatch_touch_event),
        intercept_touch_event: Some(on_intercept_touch_event),
        on_touch_event: Some(on_touch_event),
        dispatch_key_event: Some(dispatch_key_event),
        dispatch_key_event_pre_ime: Some(dispatch_key_event_pre_ime),
        ..ViewCallbacks::INHERITED
    };
}

fn generate_layout_params(entry: ViewCallback<'_, NotificationShadeWindowView>, context: Option<&ConstructorContext>,
    xml: Option<&XmlParserSdkView>) -> Result<LayoutParams, CallbackFailure> {
    let context = context.ok_or_else(null_pointer_failure)?;
    let xml = xml.ok_or_else(null_pointer_failure)?;
    let declaration = PARAMS.declare(ShadeLayoutParams { ignore_right_inset: Cell::new(false) });
    let params = FrameLayout::subclass_layout_params_from_xml(context, xml, declaration)?;
    let mut parser = XmlResourceParser::from_sdk_view(xml.clone()).map_err(|_| class_cast_message(None))?;
    let theme = entry.view().context()?.theme()?.ok_or_else(null_pointer_failure)?;
    let mut array = theme.obtain_styled_attributes_xml_classified(&mut parser,
        &[crate::status_bar_content_insets_provider::ids::SHADE_IGNORE_RIGHT_INSET], 0, 0)?;
    let ignore = array.get_boolean_classified(0, false)?;
    array.recycle_classified()?;
    PARAMS.with(&params, |fields| {
        fields.ok_or_else(|| class_cast_message(None))?.ignore_right_inset.set(ignore);
        Ok(())
    })?;
    Ok(params)
}

fn generate_default_layout_params(_entry: ViewCallback<'_, NotificationShadeWindowView>) -> Result<Option<LayoutParams>, CallbackFailure> {
    let declaration = PARAMS.declare(ShadeLayoutParams { ignore_right_inset: Cell::new(false) });
    FrameLayout::sized_subclass_layout_params(-1, -1, declaration).map(Some)
}

fn apply_window_insets(entry: ViewCallback<'_, NotificationShadeWindowView>, insets: Option<&WindowInsetsValue>)
    -> Result<Option<WindowInsetsValue>, CallbackFailure> {
    let insets = WindowInsets::borrowed(insets.ok_or_else(null_pointer_failure)?);
    entry.fields().apply_window_insets(entry.view(), insets)?;
    Ok(Some(insets.clone().into_value()))
}

fn on_attached(entry: ViewCallback<'_, NotificationShadeWindowView>) -> Result<(), CallbackFailure> {
    entry.view().on_attached_to_window_super()?;
    entry.view().set_will_not_draw(true)
}

fn dispatch_touch_event(entry: ViewCallback<'_, NotificationShadeWindowView>, motion: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
    let handler = entry.fields().interaction()?;
    let view = entry.view();
    let handled = match handler.handle_dispatch_touch_event(view, &motion)? {
        Some(result) => result,
        None => view.super_dispatch_touch_event(motion)?,
    };
    handler.dispatch_touch_event_complete()?;
    Ok(handled)
}

fn on_intercept_touch_event(entry: ViewCallback<'_, NotificationShadeWindowView>, motion: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
    let handler = entry.fields().interaction()?;
    let intercept = handler.should_intercept_touch_event(&motion)? || entry.view().super_on_intercept_touch_event(motion)?;
    if intercept {
        handler.did_intercept(&motion)?;
    }
    Ok(intercept)
}

fn on_touch_event(entry: ViewCallback<'_, NotificationShadeWindowView>, motion: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
    let handler = entry.fields().interaction()?;
    let view = entry.view();
    let handled = handler.handle_touch_event(view, &motion)? || view.super_on_touch_event(motion)?;
    if !handled {
        handler.did_not_handle_touch_event(&motion)?;
    }
    Ok(handled)
}

fn dispatch_key_event(entry: ViewCallback<'_, NotificationShadeWindowView>, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
    let handler = entry.fields().interaction()?;
    Ok(handler.intercept_media_key(&event)?
        || entry.view().super_dispatch_key_event(event)?
        || handler.dispatch_key_event(&event)?)
}

fn dispatch_key_event_pre_ime(entry: ViewCallback<'_, NotificationShadeWindowView>, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
    entry.fields().interaction()?.dispatch_key_event_pre_ime(&event)
}
