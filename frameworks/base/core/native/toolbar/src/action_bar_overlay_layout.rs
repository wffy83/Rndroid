// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/widget/ActionBarOverlayLayout.java
//   Copyright (C) 2012 The Android Open Source Project

//! The window decor ViewGroup that positions an action bar around the app content.
use super::{r, widget_wrapper::ToolbarWidgetWrapper, window_decor_action_bar::WindowDecorActionBar};
use crate::{
    native_rect::Rect,
    native_view::{
        resolve_size_and_state, with_drawable, ConstructorResources, DrawableReference,
        DrawingCanvas, LayoutParams, LayoutParamsObject, MarginLayoutParams, View, ViewBinding,
        ViewContext, ViewGroup, ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference,
    },
    native_window_insets::WindowInsets,
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use native_utf16::EncodeUtf16 as _;
use std::cell::Cell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

const VISIBLE: i32 = 0;
const GONE: i32 = 8;
const LAYOUT_STABLE: i32 = 0x100;
const FULLSCREEN: i32 = 0x4;
const KITKAT: i32 = 19;
const MATCH_PARENT: i32 = -1;

#[derive(Clone, Default)]
struct Children {
    content: Option<ViewBinding>,
    top: Option<ViewBinding>,
    toolbar: Option<Arc<ToolbarWidgetWrapper>>,
    bottom: Option<ViewBinding>,
}

struct Fields {
    children: Children,
    height: i32,
    window_overlay: Option<DrawableReference>,
    ignore_window_overlay: bool,
    overlay_mode: bool,
    base_content: Rect,
    base_inner: Arc<WindowInsets>,
    last_inner: Arc<WindowInsets>,
    window_visibility: i32,
    system_ui_visibility: i32,
    visibility_callback: Option<Weak<WindowDecorActionBar>>,
}

pub(crate) struct ActionBarOverlayLayout {
    group: Arc<ViewGroup>,
    fields: Mutex<Fields>,
}

impl ActionBarOverlayLayout {
    fn name() -> &'static [u16] {
        crate::native_view::declaration_name!("com.android.internal.widget.ActionBarOverlayLayout")
    }

    pub(crate) unsafe fn new(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source_layout: u32,
    ) -> Result<Arc<Self>> {
        let group = unsafe { ViewGroup::new_styled_with_style(
            context, Self::name(), ids, Some(parser), source_layout, [0, 0],
        )? };
        let layout = Arc::new(Self {
            group,
            fields: Mutex::new(Fields {
                children: Children::default(),
                height: 0,
                window_overlay: None,
                ignore_window_overlay: false,
                overlay_mode: false,
                base_content: Rect::default(),
                base_inner: WindowInsets::consumed(),
                last_inner: WindowInsets::consumed(),
                window_visibility: VISIBLE,
                system_ui_visibility: 0,
                visibility_callback: None,
            }),
        });
        let allocation: Arc<dyn ViewObject> = layout.clone();
        layout.view().bind_allocation(&allocation);
        unsafe { layout.init_theme()?; }
        Ok(layout)
    }

    fn view(&self) -> &Arc<View> { self.group.view() }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn context(&self) -> Result<&dyn ViewContext> {
        self.view().context().map(Arc::as_ref).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    unsafe fn init_theme(&self) -> Result<()> {
        let context = self.context()?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = theme.obtain_styled_attributes_null_classified(
            &[r::ACTION_BAR_SIZE, r::WINDOW_CONTENT_OVERLAY], 0, 0,
        )?;
        self.fields().height = attrs.get_dimension_pixel_size(0, 0)?;
        let window_overlay = crate::native_system_resources::styled_drawable(&attrs, 1)?
            .map(|drawable| Arc::new(Mutex::new(drawable)));
        let will_not_draw = window_overlay.is_none();
        let retired = std::mem::replace(&mut self.fields().window_overlay, window_overlay);
        drop(retired);
        unsafe { self.view().set_will_not_draw(will_not_draw)?; }
        attrs.recycle_classified()?;
        self.fields().ignore_window_overlay = context.application_target_sdk()? < KITKAT;
        Ok(())
    }

    pub(crate) fn set_overlay_mode(&self, overlay: bool) -> Result<()> {
        self.fields().overlay_mode = overlay;
        self.fields().ignore_window_overlay = overlay && self.context()?.application_target_sdk()? < KITKAT;
        Ok(())
    }

    pub(crate) fn is_in_overlay_mode(&self) -> bool { self.fields().overlay_mode }
    pub(crate) fn request_apply_insets(&self) -> Result<()> { self.view().request_apply_insets() }

    pub(crate) fn set_action_bar_visibility_callback(&self, callback: Option<Weak<WindowDecorActionBar>>) -> Result<()> {
        let (window_visibility, system_ui_visibility) = {
            let mut fields = self.fields();
            fields.visibility_callback = callback.clone();
            (fields.window_visibility, fields.system_ui_visibility)
        };
        if self.view().window_token().is_some() {
            if let Some(callback) = callback.and_then(|callback| callback.upgrade()) {
                callback.on_window_visibility_changed(window_visibility);
                if system_ui_visibility != 0 {
                    unsafe { self.on_window_system_ui_visibility_changed(system_ui_visibility)?; }
                    self.request_apply_insets()?;
                }
            }
        }
        Ok(())
    }

    fn pull_children(&self) -> Result<()> {
        if self.fields().children.content.is_some() { return Ok(()); }

        let root = self.view().reference()?;
        let find = |id| root.find_view_by_id(id as i32);
        let content = find(r::CONTENT)?.map(|view| view.inward_binding());
        let retired = std::mem::replace(&mut self.fields().children.content, content);
        drop(retired);
        let top = bar_binding(find(r::ACTION_BAR_CONTAINER)?)?;
        let retired = std::mem::replace(&mut self.fields().children.top, top);
        drop(retired);
        let toolbar = find(r::ACTION_BAR)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let allocation = toolbar.allocation()?;
        let Some(toolbar) = allocation.native_toolbar() else {
            let name = String::from_utf16_lossy(allocation.declaration_name()?);
            let simple_name = name.rsplit(['.', '$']).next().unwrap_or(&name);
            let message = format!("Can't make a decor toolbar out of {simple_name}");
            return Err(native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec())));
        };
        let toolbar = unsafe { ToolbarWidgetWrapper::new(toolbar)? };
        let retired = self.fields().children.toolbar.replace(toolbar);
        drop(retired);
        let bottom = bar_binding(find(r::SPLIT_ACTION_BAR)?)?;
        let retired = std::mem::replace(&mut self.fields().children.bottom, bottom);
        drop(retired);
        Ok(())
    }

    pub(crate) fn decor_toolbar(&self) -> Result<Arc<ToolbarWidgetWrapper>> {
        self.pull_children()?;
        self.fields().children.toolbar.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn init_feature(&self, feature: i32) -> Result<()> {
        self.pull_children()?;
        match feature {
            2 | 5 => {
                crate::native_log_output::info_record(crate::native_log_output::MAIN,
                    "ToolbarWidgetWrapper", "Progress display unsupported");
            }
            9 => self.set_overlay_mode(true)?,
            _ => {},
        }
        Ok(())
    }

    pub(crate) unsafe fn set_ui_options(&self, options: i32) -> Result<()> {
        if options & 1 == 0 { return Ok(()); }
        let resources = self.context()?.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if resources.boolean(r::SPLIT_ACTION_BAR_IS_NARROW)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)? {
            self.pull_children()?;
            crate::native_log_output::warning_record(crate::native_log_output::MAIN,
                "ActionBarOverlayLayout", "Requested split action bar with incompatible window decor! Ignoring request.");
        }
        Ok(())
    }

    fn apply_insets(child: &View, insets: Rect, top: bool, bottom: bool) -> Result<bool> {
        with_margins(child, |params| {
            let old = params.margins();
            let updated = [insets.left, if top { insets.top } else { old[1] },
                insets.right, if bottom { insets.bottom } else { old[3] }];
            if updated == old { return false; }
            params.set_absolute_margin_fields(updated);
            true
        })
    }

    unsafe fn measure_child(&self, child: &ViewReference, width: i32, height: i32,
        measured: &mut [i32; 3]) -> Result<()> {
        unsafe { self.group.measure_child_with_margins(child, width, 0, height, 0)?; }
        let view = child.view();
        let [left, top, right, bottom] = with_margins(view, MarginLayoutParams::margins)?;
        measured[0] = measured[0].max(view.measured_width().wrapping_add(left).wrapping_add(right));
        measured[1] = measured[1].max(view.measured_height().wrapping_add(top).wrapping_add(bottom));
        measured[2] |= view.measured_state();
        Ok(())
    }
}

fn bar_binding(view: Option<ViewReference>) -> Result<Option<ViewBinding>> {
    let Some(view) = view else { return Ok(None); };
    if view.allocation()?.native_action_bar_container().is_none() {
        return Err(native_throwable_sdk::class_cast_message(Some(&"Expected ActionBarContainer".to_utf16_vec())));
    }
    Ok(Some(view.inward_binding()))
}

fn required_view(binding: Option<ViewBinding>) -> Result<ViewReference> {
    binding.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()
}

fn with_margins<T>(view: &View, call: impl FnOnce(&MarginLayoutParams) -> T) -> Result<T> {
    let params = view.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let margins = params.group_parameters().and_then(|params| params.action_bar_overlay_layout())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(Some(&"Expected ActionBarOverlayLayout.LayoutParams".to_utf16_vec())))?;
    Ok(call(margins))
}

impl ViewObject for ActionBarOverlayLayout {
    fn native_action_bar_overlay_layout(&self) -> Option<&Self> { Some(self) }
    fn declaration_name(&self) -> Result<&'static [u16]> { Ok(Self::name()) }
    fn inherited_view(&self) -> Arc<View> { self.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.group.clone()) }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self) }
    fn on_finish_inflate(&self) -> Result<()> { self.group.on_finish_inflate() }
    fn should_delay_child_pressed_state_super(&self) -> bool { false }
    fn has_transient_state(&self) -> bool { self.group.has_transient_state() }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool> { self.group.on_set_alpha(alpha) }
    fn resolve_layout_params(&self) -> Result<()> { self.group.resolve_layout_params_super() }
    fn resolve_layout_params_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        self.group.resolve_layout_params_super_in_read(Some(read))
    }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<()> {
        unsafe { self.view().invalidate_drawable_class(who) }
    }

    unsafe fn on_configuration_changed(&self,
        _: Option<&crate::native_configuration::ConfigurationReference>) -> Result<()> {
        unsafe { self.init_theme()?; }
        self.view().request_apply_insets()
    }

    unsafe fn on_window_system_ui_visibility_changed(&self, visibility: i32) -> Result<()> {
        self.pull_children()?;
        let (changed, callback) = {
            let mut fields = self.fields();
            let previous = std::mem::replace(&mut fields.system_ui_visibility, visibility);
            (previous ^ visibility, fields.visibility_callback.as_ref().and_then(Weak::upgrade))
        };
        if let Some(callback) = callback {
            unsafe { callback.on_system_visibility(visibility & LAYOUT_STABLE != 0, visibility & FULLSCREEN == 0)?; }
            if changed & LAYOUT_STABLE != 0 { self.request_apply_insets()?; }
        }
        Ok(())
    }

    unsafe fn on_window_visibility_changed(&self, visibility: i32) -> Result<()> {
        let callback = {
            let mut fields = self.fields();
            fields.window_visibility = visibility;
            fields.visibility_callback.as_ref().and_then(Weak::upgrade)
        };
        if let Some(callback) = callback { callback.on_window_visibility_changed(visibility); }
        Ok(())
    }

    unsafe fn on_apply_window_insets(&self, insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<WindowInsets>>> {
        self.pull_children()?;
        let (top, bottom) = {
            let fields = self.fields();
            (fields.children.top.clone(), fields.children.bottom.clone())
        };
        let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let system = insets.system_window_insets().to_rect();
        let mut changed = Self::apply_insets(required_view(top)?.view(), system, true, false)?;
        if let Some(bottom) = bottom {
            changed |= Self::apply_insets(bottom.rooted()?.view(), system, false, true)?;
        }
        let base_content = Cell::new(self.fields().base_content);
        unsafe { self.compute_system_window_insets(Some(insets.clone()), Some(&base_content))?; }
        let base_content = base_content.into_inner();
        let base_inner = insets.inset([base_content.left, base_content.top, base_content.right, base_content.bottom])?;
        {
            let mut fields = self.fields();
            changed |= fields.base_content != base_content || !fields.base_inner.equals(&base_inner);
            fields.base_content = base_content;
            fields.base_inner = Arc::new(base_inner);
        }
        if changed { self.view().request_layout()?; }
        Ok(Some(WindowInsets::consumed()))
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        self.pull_children()?;
        let children = self.fields().children.clone();
        let top = required_view(children.top)?;
        let mut measured = [0; 3];
        unsafe { self.measure_child(&top, width, height, &mut measured)?; }
        if let Some(bottom) = &children.bottom {
            unsafe { self.measure_child(&bottom.rooted()?, width, height, &mut measured)?; }
        }

        let stable = self.view().window_system_ui_visibility() & LAYOUT_STABLE != 0;
        let (mut content_insets, inner, height_px, overlay) = {
            let fields = self.fields();
            (fields.base_content, fields.base_inner.clone(), fields.height, fields.overlay_mode)
        };
        let top_inset = if stable { height_px }
            else if top.view().visibility() != GONE { top.view().measured_height() } else { 0 };
        children.toolbar.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Material's ToolbarWidgetWrapper never runs in split mode.
        let inner = if !overlay && !stable {
            content_insets.top = content_insets.top.wrapping_add(top_inset);
            Arc::new(inner.inset([0, top_inset, 0, 0])?)
        } else {
            let mut system = inner.system_window_insets().to_rect();
            system.top = system.top.wrapping_add(top_inset);
            inner.replace_system_window_insets(system)
        };
        let content = required_view(children.content)?;
        Self::apply_insets(content.view(), content_insets, true, true)?;
        let dispatch = {
            let mut fields = self.fields();
            if fields.last_inner.equals(&inner) { false }
            else { fields.last_inner = inner.clone(); true }
        };
        if dispatch {
            let allocation = content.allocation()?;
            content.with_read(|read| unsafe { allocation.dispatch_apply_window_insets(Some(inner), Some(read)).map(|_| ()) })?;
        }
        unsafe { self.measure_child(&content, width, height, &mut measured)?; }
        let [left, top, right, bottom] = self.view().padding();
        let measured_width = measured[0].wrapping_add(left).wrapping_add(right)
            .max(unsafe { self.view().suggested_minimum_width()? });
        let measured_height = measured[1].wrapping_add(top).wrapping_add(bottom)
            .max(unsafe { self.view().suggested_minimum_height()? });
        self.view().set_measured_dimension(self,
            resolve_size_and_state(measured_width, width, measured[2]),
            resolve_size_and_state(measured_height, height, measured[2] << 16))
    }

    unsafe fn on_layout(&self, _: bool, _: i32, top: i32, _: i32, bottom: i32) -> Result<()> {
        let [padding_left, padding_top, _, padding_bottom] = self.view().padding();
        let bottom_edge = bottom.wrapping_sub(top).wrapping_sub(padding_bottom);
        let bottom_bar = self.fields().children.bottom.clone();
        let bottom_bar = bottom_bar.map(|bar| bar.rooted()).transpose()?;
        for index in 0..self.group.child_count() {
            self.group.with_child_at_rooted(index, |_, child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let view = child.view();
                if view.visibility() == GONE { return Ok(()); }
                let [left, top, _, bottom] = with_margins(view, MarginLayoutParams::margins)?;
                let width = view.measured_width();
                let height = view.measured_height();
                let left = padding_left.wrapping_add(left);
                let top = if bottom_bar.as_ref().is_some_and(|bar| Arc::ptr_eq(bar.view(), view)) {
                    bottom_edge.wrapping_sub(height).wrapping_sub(bottom)
                } else { padding_top.wrapping_add(top) };
                unsafe { child.layout(left, top, left.wrapping_add(width), top.wrapping_add(height)) }
            })?;
        }
        Ok(())
    }

    unsafe fn draw_in_read(&self, canvas: &DrawingCanvas<'_>, read: &ViewReadLoan<'_>) -> Result<()> {
        unsafe { self.draw_super_in_read(canvas, read)?; }
        let drawable = {
            let fields = self.fields();
            if fields.ignore_window_overlay { None } else { fields.window_overlay.clone() }
        };
        let Some(drawable) = drawable else { return Ok(()); };
        let bar = required_view(self.fields().children.top.clone())?;
        let top = if bar.view().visibility() == VISIBLE {
            (bar.view().bounds()[3] as f32 + unsafe { bar.view().transition_translation()? }[1] + 0.5) as i32
        } else { 0 };
        let [left, _, right, _] = self.view().bounds();
        unsafe { with_drawable(&drawable, |drawable| {
            drawable.set_bounds(Rect { left: 0, top, right: right.wrapping_sub(left),
                bottom: top.wrapping_add(drawable.intrinsic_height()?) })?;
            drawable.draw(canvas)
        }) }
    }
}

struct OverlayLayoutParams(MarginLayoutParams);

impl LayoutParamsObject for OverlayLayoutParams {
    fn class_name(&self) -> &'static str { "com.android.internal.widget.ActionBarOverlayLayout$LayoutParams" }
    fn base(&self) -> &LayoutParams { self.0.base() }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> { Some(&self.0) }
    fn frame_gravity(&self) -> Option<i32> { None }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn action_bar_overlay_layout(&self) -> Option<&MarginLayoutParams> { Some(&self.0) }
    fn resolve_layout_direction(&self, direction: i32) { self.0.resolve_layout_direction(direction); }
}

impl ViewGroupLayout for ActionBarOverlayLayout {
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>> {
        self.copy_window_layout_params((MATCH_PARENT, MATCH_PARENT)).map(Some)
    }

    unsafe fn generate_layout_params(&self, parser: &mut XmlResourceParser) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(OverlayLayoutParams(unsafe { MarginLayoutParams::new_xml(self.context()?, parser)? })))
    }

    fn on_view_removed(&self, _: &Arc<dyn ViewObject>, _: Option<&ViewReference>, _: Option<&ViewReference>) -> Result<()> {
        Ok(())
    }

    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool> {
        Ok(params.action_bar_overlay_layout().is_some())
    }

    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(OverlayLayoutParams(MarginLayoutParams::from_base(params.base()))))
    }

    fn copy_window_layout_params(&self, (width, height): (i32, i32)) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(OverlayLayoutParams(MarginLayoutParams::new(width, height))))
    }
}
