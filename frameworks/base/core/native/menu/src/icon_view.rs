// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/IconMenuView.java
//   Copyright (C) 2006 The Android Open Source Project

//! com.android.internal.view.menu.IconMenuView and its original MarginLayoutParams.
use super::{popup::lock, r, MenuBuilder, Result};
use crate::native_abs_saved_state::SavedStateLease;
use crate::native_graphics_drawable::{borrow_instance, Rect};
use crate::native_key_event::KeyEvent;
use crate::native_view::{
    resolve_size_and_state, ConstructorResources, DrawableReference, DrawingCanvas, LayoutParams,
    LayoutParamsObject, MarginLayoutParams, MeasureSpec, QueuedActionRoot, QueuedViewAction, View,
    ViewContext, ViewGroup, ViewGroupLayout, ViewLayoutParamsReference, ViewObject, ViewReadLoan,
    ViewReference,
};
use native_handler_runtime::CallbackToken;
use native_system_resources_client::{ThemedTypedArray, XmlResourceParser};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use std::sync::{Arc, Mutex, Weak};

const CLASS: &[u16] =
    crate::native_view::declaration_name!("com.android.internal.view.menu.IconMenuView");

#[derive(Default)]
struct ItemPlacement {
    desired_width: i32,
    max_items_on_row: i32,
    bounds: [i32; 4],
}

pub(crate) struct IconMenuLayoutParams {
    margin: MarginLayoutParams,
    placement: Mutex<ItemPlacement>,
}

impl IconMenuLayoutParams {
    fn with_margin(margin: MarginLayoutParams) -> Self {
        Self {
            margin,
            placement: Mutex::new(ItemPlacement::default()),
        }
    }

    pub(super) fn for_item() -> Arc<Self> {
        Arc::new(Self::with_margin(MarginLayoutParams::new(-1, -1)))
    }

    pub(super) fn set_desired_width(&self, width: i32) {
        lock(&self.placement).desired_width = width;
    }
}

impl LayoutParamsObject for IconMenuLayoutParams {
    fn class_name(&self) -> &'static str {
        "com.android.internal.view.menu.IconMenuView$LayoutParams"
    }
    fn base(&self) -> &LayoutParams {
        LayoutParamsObject::base(&self.margin)
    }
    fn is_frame_layout(&self) -> bool {
        false
    }
    fn is_linear_layout(&self) -> bool {
        false
    }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> {
        Some(&self.margin)
    }
    fn frame_gravity(&self) -> Option<i32> {
        None
    }
    fn icon_menu_layout(&self) -> Option<&Self> {
        Some(self)
    }
    fn linear_values(&self) -> Option<(f32, i32)> {
        None
    }
    fn resolve_layout_direction(&self, direction: i32) {
        self.margin.resolve_layout_direction(direction);
    }
}

#[derive(Default)]
struct Fields {
    menu: Option<Arc<MenuBuilder>>,
    // Same layout array length and active row count as in the original View.
    layout: Vec<i32>,
    rows: i32,
    horizontal_dividers: Vec<[i32; 4]>,
    vertical_dividers: Vec<[i32; 4]>,
    actual_items: i32,
    stale_children: bool,
    menu_long_pressed: bool,
    last_caption_shortcut: bool,
}

pub(crate) struct IconMenuView {
    same: Weak<Self>,
    caption_callback: CallbackToken,
    group: Arc<ViewGroup>,
    fields: Mutex<Fields>,
    row_height: i32,
    max_items: i32,
    max_items_per_row: i32,
    horizontal: Option<DrawableReference>,
    vertical: Option<DrawableReference>,
    horizontal_height: i32,
    vertical_width: i32,
    more_icon: Option<DrawableReference>,
    item_background: Option<DrawableReference>,
    animations: i32,
}

impl IconMenuView {
    /// Original Context/AttributeSet constructor on the inflater's Looper.
    pub(crate) unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source_layout: u32,
    ) -> Result<Arc<Self>> {
        let group = unsafe {
            ViewGroup::new_styled_xml(context.clone(), CLASS, ids, parser, source_layout)?
        };
        let theme = unsafe { context.view_theme()? }.ok_or_else(null_pointer_failure)?;
        let mut style =
            theme.obtain_styled_attributes_xml_classified(parser, &r::ICONMENUVIEW, 0, 0)?;
        let row_height = style.get_dimension_pixel_size(r::ICONMENUVIEW_ROWHEIGHT, 64)?;
        let max_rows = style.get_int(r::ICONMENUVIEW_MAXROWS, 2)?;
        let max_items = style.get_int(r::ICONMENUVIEW_MAXITEMS, 6)?;
        let max_items_per_row = style.get_int(r::ICONMENUVIEW_MAXITEMSPERROW, 3)?;
        let more_icon = Self::read_drawable(&style, r::ICONMENUVIEW_MOREICON)?;
        style.recycle_classified()?;

        let mut menu_style =
            theme.obtain_styled_attributes_xml_classified(parser, &r::MENUVIEW, 0, 0)?;
        let item_background = Self::read_drawable(&menu_style, r::MENUVIEW_ITEMBACKGROUND)?;
        let horizontal = Self::read_drawable(&menu_style, r::MENUVIEW_HORIZONTALDIVIDER)?;
        let vertical = Self::read_drawable(&menu_style, r::MENUVIEW_VERTICALDIVIDER)?;
        let animations =
            menu_style.get_resource_id_classified(r::MENUVIEW_WINDOWANIMATIONSTYLE, 0)?;
        menu_style.recycle_classified()?;
        let horizontal_height = Self::divider_size(horizontal.as_ref(), false)?;
        let vertical_width = Self::divider_size(vertical.as_ref(), true)?;
        let max_rows = usize::try_from(max_rows)
            .map_err(|_| native_throwable_sdk::negative_array_size_message(None))?;
        let mut layout = Vec::new();
        layout
            .try_reserve_exact(max_rows)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        layout.resize(max_rows, 0);
        unsafe {
            group.view().set_will_not_draw(false)?;
            group.view().set_focusable_in_touch_mode(true)?;
        }
        group.set_descendant_focusability(0x40000)?; // FOCUS_AFTER_DESCENDANTS
        let result = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            caption_callback: CallbackToken::new(),
            group,
            fields: Mutex::new(Fields {
                layout,
                ..Fields::default()
            }),
            row_height,
            max_items,
            max_items_per_row,
            horizontal,
            vertical,
            horizontal_height,
            vertical_width,
            more_icon,
            item_background,
            animations,
        });
        let allocation: Arc<dyn ViewObject> = result.clone();
        result.group.view().bind_allocation(&allocation);
        Ok(result)
    }

    fn read_drawable(style: &ThemedTypedArray, index: usize) -> Result<Option<DrawableReference>> {
        Ok(
            crate::native_system_resources::styled_drawable(style, index)?
                .map(|drawable| Arc::new(Mutex::new(drawable))),
        )
    }

    fn divider_size(divider: Option<&DrawableReference>, horizontal_axis: bool) -> Result<i32> {
        let Some(divider) = divider else {
            return Ok(0);
        };
        let handle = lock(divider).as_native_handle();
        let instance = unsafe { borrow_instance(handle) };
        let size = if horizontal_axis {
            instance.intrinsic_width()?
        } else {
            instance.intrinsic_height()?
        };
        Ok(if size == -1 { 1 } else { size })
    }

    pub(super) fn group(&self) -> &ViewGroup {
        &self.group
    }
    pub(super) fn weak_self(&self) -> Weak<Self> {
        self.same.clone()
    }
    pub(super) fn max_items(&self) -> i32 {
        self.max_items
    }
    pub(crate) fn window_animations(&self) -> i32 {
        self.animations
    }
    pub(super) fn num_actual_items(&self) -> i32 {
        lock(&self.fields).actual_items
    }
    pub(super) fn set_num_actual_items(&self, count: i32) {
        lock(&self.fields).actual_items = count;
    }
    pub(super) fn more_icon(&self) -> Option<DrawableReference> {
        self.more_icon.clone()
    }

    pub(super) unsafe fn item_background(&self) -> Result<DrawableReference> {
        let instance = self
            .item_background
            .as_ref()
            .ok_or_else(null_pointer_failure)?;
        let state = crate::native_graphics_drawable::constant_state_borrowed(&lock(instance))
            .map_err(crate::native_graphics_drawable::property_failure)?
            .ok_or_else(null_pointer_failure)?;
        let context = self
            .group
            .view()
            .context()
            .ok_or_else(null_pointer_failure)?;
        let resources = unsafe { context.view_resources()? }.ok_or_else(null_pointer_failure)?;
        Ok(Arc::new(Mutex::new(
            crate::native_system_resources::copy_constant_drawable(&resources, &state)?,
        )))
    }

    pub(super) fn initialize(&self, menu: Arc<MenuBuilder>) {
        let retired = lock(&self.fields).menu.replace(menu);
        drop(retired);
    }

    pub(super) fn menu(&self) -> Result<Arc<MenuBuilder>> {
        lock(&self.fields)
            .menu
            .clone()
            .ok_or_else(null_pointer_failure)
    }

    fn caption_mode(&self, shortcut: bool) -> Result<()> {
        lock(&self.fields).last_caption_shortcut = shortcut;
        for index in (0..self.group.child_count()).rev() {
            self.with_child(index, |child, _| {
                let text = child
                    .text_view_superclass()
                    .ok_or_else(|| class_cast_message(None))?
                    .text_view_owner();
                let item = text
                    .parent_methods()
                    .icon_menu_item()
                    .ok_or_else(|| class_cast_message(None))?;
                unsafe { item.set_caption_mode(text, shortcut) }
            })?;
        }
        Ok(())
    }

    fn stop_cycling(&self) -> Result<()> {
        self.group.view().reference()?.remove_queued_action(self)?;
        self.caption_mode(false)?;
        lock(&self.fields).menu_long_pressed = false;
        Ok(())
    }

    unsafe fn post_caption(&self, delay: i64) -> Result<()> {
        let same = self.same.upgrade().ok_or_else(null_pointer_failure)?;
        unsafe {
            self.group
                .view()
                .reference()?
                .post_queued_action(same, delay)?
        };
        Ok(())
    }

    pub(super) fn mark_stale_children(&self) -> Result<()> {
        if !std::mem::replace(&mut lock(&self.fields).stale_children, true) {
            self.group.view().request_layout()?;
        }
        Ok(())
    }

    fn with_layout<R>(view: &View, read: impl FnOnce(&IconMenuLayoutParams) -> R) -> Result<R> {
        let params = view.layout_params().ok_or_else(null_pointer_failure)?;
        let ViewLayoutParamsReference::Group(params) = params else {
            return Err(class_cast_message(None));
        };
        Ok(read(
            params
                .icon_menu_layout()
                .ok_or_else(|| class_cast_message(None))?,
        ))
    }

    fn with_child<R>(
        &self,
        index: usize,
        use_child: impl FnOnce(&dyn ViewObject, &View) -> Result<R>,
    ) -> Result<R> {
        self.group.with_child_at(index, |child| {
            let child = child.ok_or_else(null_pointer_failure)?.as_ref();
            use_child(child, &child.inherited_view())
        })
    }

    fn calculate_item_fitting_metadata(&self, width: i32) -> Result<()> {
        for index in 0..self.group.child_count() {
            self.with_child(index, |_, child| {
                Self::with_layout(child, |params| {
                    let mut item = lock(&params.placement);
                    item.max_items_on_row = (1..=self.max_items_per_row)
                        .rev()
                        .find(|count| item.desired_width < width / count)
                        .unwrap_or(1);
                })
            })?;
        }
        Ok(())
    }

    fn layout_items(&self) -> Result<i32> {
        let items = self.group.child_count() as i32;
        if items == 0 {
            lock(&self.fields).rows = 0;
            return Ok(0);
        }
        let max_rows = lock(&self.fields).layout.len() as i32;
        let initial_rows =
            ((items as f32 / self.max_items_per_row as f32).ceil() as i32).min(max_rows);
        for rows in initial_rows..=max_rows {
            if rows == 0 {
                return Err(native_throwable_sdk::arithmetic_message(Some(
                    crate::native_view::declaration_name!("/ by zero"),
                )));
            }
            let (base, leftover) = (items / rows, items % rows);
            {
                let mut fields = lock(&self.fields);
                for row in 0..rows {
                    fields.layout[row as usize] = base + i32::from(row >= rows - leftover);
                }
                fields.rows = rows;
            }
            if rows >= items || self.do_items_fit(rows.max(0) as usize)? {
                break;
            }
        }
        Ok(lock(&self.fields).rows)
    }

    fn do_items_fit(&self, rows: usize) -> Result<bool> {
        let mut item = 0;
        for row in 0..rows {
            let count = lock(&self.fields).layout[row];
            if count == 1 {
                item += 1;
                continue;
            }
            for _ in 0..count {
                let max_items = self.with_child(item, |_, child| {
                    Self::with_layout(child, |params| lock(&params.placement).max_items_on_row)
                })?;
                if max_items < count {
                    return Ok(false);
                }
                item += 1;
            }
        }
        Ok(true)
    }

    unsafe fn position_children(&self, width: i32, height: i32, rows: usize) -> Result<()> {
        {
            let mut fields = lock(&self.fields);
            fields.horizontal_dividers.clear();
            fields.vertical_dividers.clear();
        }
        let row_height = height.wrapping_sub(self.horizontal_height.wrapping_mul(rows as i32 - 1))
            as f32
            / rows as f32;
        let mut top = 0.0;
        let mut index = 0;
        for row in 0..rows {
            let count = lock(&self.fields).layout[row];
            let item_width = width.wrapping_sub(self.vertical_width.wrapping_mul(count - 1)) as f32
                / count as f32;
            let mut left = 0.0;
            for item in 0..count {
                self.with_child(index, |child, view| {
                    unsafe {
                        view.measure(
                            child,
                            MeasureSpec::make(item_width as i32, MeasureSpec::EXACTLY),
                            MeasureSpec::make(row_height as i32, MeasureSpec::EXACTLY),
                        )?
                    };
                    Self::with_layout(view, |params| {
                        let right = if item == count - 1 {
                            width
                        } else {
                            (left + item_width) as i32
                        };
                        lock(&params.placement).bounds =
                            [left as i32, top as i32, right, (top + row_height) as i32];
                    })
                })?;
                index += 1;
                left += item_width;
                if self.vertical.is_some() {
                    lock(&self.fields).vertical_dividers.push([
                        left as i32,
                        top as i32,
                        (left + self.vertical_width as f32) as i32,
                        (top + row_height) as i32,
                    ]);
                }
                left += self.vertical_width as f32;
            }
            top += row_height;
            if self.horizontal.is_some() && row + 1 < rows {
                lock(&self.fields).horizontal_dividers.push([
                    0,
                    top as i32,
                    width,
                    (top + self.horizontal_height as f32) as i32,
                ]);
                top += self.horizontal_height as f32;
            }
        }
        Ok(())
    }

    unsafe fn draw_dividers(
        &self,
        drawable: Option<&DrawableReference>,
        canvas: &DrawingCanvas<'_>,
        select: impl Fn(&Fields) -> &[[i32; 4]],
    ) -> Result<()> {
        let Some(drawable) = drawable else {
            return Ok(());
        };
        let handle = lock(drawable).as_native_handle();
        let instance = unsafe { borrow_instance(handle) };
        let len = select(&lock(&self.fields)).len();
        for index in (0..len).rev() {
            let bounds = select(&lock(&self.fields)).get(index).copied();
            let [left, top, right, bottom] = bounds.ok_or_else(null_pointer_failure)?;
            instance.set_bounds(Rect {
                left,
                top,
                right,
                bottom,
            })?;
            unsafe { instance.draw(canvas)? };
        }
        Ok(())
    }
}

impl ViewObject for IconMenuView {
    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(CLASS)
    }
    fn icon_menu_view(&self) -> Option<&Self> {
        Some(self)
    }
    fn inherited_view(&self) -> Arc<View> {
        self.group.view().clone()
    }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        Some(self.group.clone())
    }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
        Some(self)
    }
    fn resolve_layout_params(&self) -> Result<()> {
        self.group.resolve_layout_params_super()
    }
    fn on_finish_inflate(&self) -> Result<()> {
        Ok(())
    }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool> {
        Ok(false)
    }
    fn has_transient_state(&self) -> bool {
        self.group.has_transient_state()
    }

    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<()> {
        unsafe { self.group.view().invalidate_drawable_class(who) }
    }

    unsafe fn dispatch_key_event(&self, event: &KeyEvent) -> Result<bool> {
        if event.key_code() == 82 {
            // KEYCODE_MENU
            match event.action() {
                0 if event.repeat_count() == 0 => {
                    self.group.view().reference()?.remove_queued_action(self)?;
                    let timeout =
                        crate::native_view_configuration::ViewConfiguration::long_press_timeout()?;
                    unsafe { self.post_caption(i64::from(timeout))? };
                }
                1 => {
                    if lock(&self.fields).menu_long_pressed {
                        self.stop_cycling()?;
                        return Ok(true);
                    }
                    self.group.view().reference()?.remove_queued_action(self)?;
                }
                _ => {}
            }
        }
        unsafe { self.group.dispatch_key_event_super(self, event) }
    }

    unsafe fn on_attached_to_window_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        unsafe {
            self.group.on_attached_to_window_super(self, read)?;
            self.request_focus(130, None)?;
        }
        Ok(())
    }

    unsafe fn on_detached_from_window(&self) -> Result<()> {
        self.stop_cycling()?;
        self.group.on_detached_from_window_super();
        Ok(())
    }

    unsafe fn on_window_focus_changed_in_read(
        &self,
        focused: bool,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        if !focused {
            self.stop_cycling()?;
        }
        unsafe {
            self.group
                .view()
                .on_window_focus_changed_super(self, focused, read)
        }
    }

    unsafe fn on_save_instance_state(&self) -> Result<Option<SavedStateLease>> {
        let parent = self.group.view().on_save_instance_state_super()?;
        let mut position = -1;
        if let Some(focused) = self.group.focused_child()? {
            for index in (0..self.group.child_count()).rev() {
                if self.with_child(index, |_, child| {
                    Ok(std::ptr::eq(child, focused.view().as_ref()))
                })? {
                    position = index as i32;
                    break;
                }
            }
        }
        super::icon_saved_state::save(parent.as_ref(), position).map(Some)
    }

    unsafe fn on_restore_instance_state(&self, state: Option<&SavedStateLease>) -> Result<()> {
        let (parent, position) = super::icon_saved_state::restore(state)?;
        unsafe {
            self.group
                .view()
                .on_restore_instance_state_super(self, parent.as_ref())?
        };
        if let Ok(index) = usize::try_from(position) {
            self.group.with_child_at(index, |child| {
                if let Some(child) = child {
                    unsafe { child.request_focus(130, None)? };
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<()> {
        let width = resolve_size_and_state(i32::MAX, width_spec, 0) & 0x00ff_ffff;
        self.calculate_item_fitting_metadata(width)?;
        let rows = self.layout_items()?;
        let desired_height = self
            .row_height
            .wrapping_add(self.horizontal_height)
            .wrapping_mul(rows)
            .wrapping_sub(self.horizontal_height);
        let height = resolve_size_and_state(desired_height, height_spec, 0) & 0x00ff_ffff;
        self.group
            .view()
            .set_measured_dimension(self, width, height)?;
        if rows > 0 {
            unsafe { self.position_children(width, height, rows as usize)? }
        }
        Ok(())
    }

    unsafe fn on_layout(
        &self,
        _changed: bool,
        _left: i32,
        _top: i32,
        _right: i32,
        _bottom: i32,
    ) -> Result<()> {
        for index in (0..self.group.child_count()).rev() {
            self.group.with_child_at_rooted(index, |_, source| {
                let child = source.ok_or_else(null_pointer_failure)?;
                let [left, top, right, bottom] =
                    Self::with_layout(child.view().as_ref(), |params| {
                        lock(&params.placement).bounds
                    })?;
                unsafe { child.layout(left, top, right, bottom) }
            })?;
        }
        Ok(())
    }

    unsafe fn on_draw(&self, canvas: &DrawingCanvas<'_>) -> Result<()> {
        unsafe {
            self.draw_dividers(self.horizontal.as_ref(), canvas, |fields| {
                &fields.horizontal_dividers
            })?
        };
        unsafe {
            self.draw_dividers(self.vertical.as_ref(), canvas, |fields| {
                &fields.vertical_dividers
            })
        }
    }
}

impl QueuedViewAction for IconMenuView {
    fn callback_token(&self) -> CallbackToken {
        self.caption_callback
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        Ok(self
            .same
            .upgrade()
            .map(|same| QueuedActionRoot::new(same, None)))
    }

    unsafe fn run(&self) -> Result<()> {
        let shortcut = {
            let mut fields = lock(&self.fields);
            !std::mem::replace(&mut fields.menu_long_pressed, true) || !fields.last_caption_shortcut
        };
        self.caption_mode(shortcut)?;
        unsafe { self.post_caption(1000) }
    }
}

impl ViewGroupLayout for IconMenuView {
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>> {
        self.group.default_layout_params()
    }

    fn on_view_removed(
        &self,
        _child: &Arc<dyn ViewObject>,
        _receiver: Option<&ViewReference>,
        _child_source: Option<&ViewReference>,
    ) -> Result<()> {
        Ok(())
    }

    unsafe fn generate_layout_params(
        &self,
        parser: &mut XmlResourceParser,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        let context = self
            .group
            .view()
            .context()
            .ok_or_else(null_pointer_failure)?;
        Ok(Arc::new(IconMenuLayoutParams::with_margin(unsafe {
            MarginLayoutParams::new_xml(context.as_ref(), parser)?
        })))
    }

    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool> {
        Ok(params.icon_menu_layout().is_some())
    }

    fn copy_layout_params(
        &self,
        params: &Arc<dyn LayoutParamsObject>,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        self.group.copy_layout_params(params)
    }
}
