// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/ListMenuItemView.java
//   Copyright (C) 2006 The Android Open Source Project

//! com/android/internal/view/menu/ListMenuItemView.java on the original LinearLayout.
use super::{r, MenuItem, Result};
use crate::{
    native_layout_inflater::{LayoutInflater, LayoutInflaterReference},
    native_linear_layout::LinearLayout,
    native_spannable::TextRef,
    native_view::{
        ConstructorResources, DrawableReference, View, ViewBinding, ViewContext, ViewGroup,
        ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct Children {
    /// Title TextView / member / show the bound title / row drop.
    title: Option<ViewBinding>,
    /// Shortcut TextView / member / show the bound shortcut label / row drop.
    shortcut: Option<ViewBinding>,
    /// Submenu ImageView / member / mark the bound item as a parent / row drop.
    arrow: Option<ViewBinding>,
    /// Group divider ImageView / member / draw and exclude the divider from selection / row drop.
    divider: Option<ViewBinding>,
    /// Content LinearLayout / member / parent of lazily inflated controls / row drop.
    content: Option<ViewBinding>,
    /// Icon ImageView / member / draw the icon and preserve spacing / row drop.
    icon: Option<ViewBinding>,
    /// RadioButton / member / show the exclusive check state / row drop.
    radio: Option<ViewBinding>,
    /// CheckBox / member / show the nonexclusive check state / row drop.
    checkbox: Option<ViewBinding>,
}

struct Fields {
    children: Children,
    /// MenuItem / shared / bind the same item as the adapter and input path / next bind or row drop.
    item: Option<Arc<MenuItem>>,
    /// LayoutInflater / shared / create controls using the row context / row drop.
    inflater: Option<Arc<LayoutInflater>>,
    preserve_icon_spacing: bool,
    force_show_icon: bool,
}

pub struct ListMenuItemView {
    /// LinearLayout / owned / parent class and child hierarchy / row drop.
    linear: Arc<LinearLayout>,
    fields: Mutex<Fields>,
    /// Background Drawable / shared / configure the inflated row / row drop.
    background: Option<DrawableReference>,
    text_appearance: i32,
    /// Submenu arrow Drawable / shared / configure the arrow ImageView / row drop.
    submenu_arrow: Option<DrawableReference>,
    list_has_divider: bool,
    fixed_size_icon: bool,
}

impl ListMenuItemView {
    /// # Safety
    /// The original XML parser, Context and hierarchy remain on the inflater's Looper.
    pub(crate) unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source: u32,
    ) -> Result<Arc<Self>> {
        let linear = unsafe {
            LinearLayout::new_styled_with_class(
                context.clone(),
                Self::class_name(),
                ids,
                Some(parser),
                source,
                [r::ROW_STYLE, 0],
                None,
            )?
        };
        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut style =
            theme.obtain_styled_attributes_xml_classified(parser, &r::MENUVIEW, r::ROW_STYLE, 0)?;
        let background =
            crate::native_system_resources::styled_drawable(&style, r::MENUVIEW_ITEMBACKGROUND)?
                .map(|drawable| Arc::new(Mutex::new(drawable)));
        let text_appearance =
            style.get_resource_id_classified(r::MENUVIEW_ITEMTEXTAPPEARANCE, -1)?;
        let preserve_icon_spacing =
            style.get_boolean_classified(r::MENUVIEW_PRESERVEICONSPACING, false)?;
        let submenu_arrow =
            crate::native_system_resources::styled_drawable(&style, r::MENUVIEW_SUBMENUARROW)?
                .map(|drawable| Arc::new(Mutex::new(drawable)));
        let mut list_style =
            theme.obtain_styled_attributes_null_classified(&[r::DIVIDER], r::DROP_DOWN_STYLE, 0)?;
        let list_has_divider = list_style.has_value_classified(0)?;
        style.recycle_classified()?;
        list_style.recycle_classified()?;
        let fixed_size_icon = crate::native_activity_thread_package_manager::get_int_core_setting(
            "text__enable_new_context_menu",
            0,
        )? != 0;
        let row = Arc::new(Self {
            linear,
            background,
            text_appearance,
            submenu_arrow,
            list_has_divider,
            fixed_size_icon,
            fields: Mutex::new(Fields {
                children: Children::default(),
                item: None,
                inflater: None,
                preserve_icon_spacing,
                force_show_icon: false,
            }),
        });
        let allocation: Arc<dyn ViewObject> = row.clone();
        row.inherited_view().bind_allocation(&allocation);
        Ok(row)
    }

    fn class_name() -> &'static [u16] {
        crate::native_view::declaration_name!("com.android.internal.view.menu.ListMenuItemView")
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn item(&self) -> Option<Arc<MenuItem>> {
        self.fields().item.clone()
    }

    fn require_item(&self) -> Result<Arc<MenuItem>> {
        self.item().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn child(
        &self,
        select: impl FnOnce(&Children) -> &Option<ViewBinding>,
    ) -> Result<Option<ViewReference>> {
        let child = select(&self.fields().children).clone();
        child.map(|child| child.rooted()).transpose()
    }

    fn require_child(
        &self,
        select: impl FnOnce(&Children) -> &Option<ViewBinding>,
    ) -> Result<ViewReference> {
        self.child(select)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn record_inflated_child(
        &self,
        row: &ViewReference,
        id: u32,
        slot: fn(&mut Children) -> &mut Option<ViewBinding>,
        is_expected_type: impl FnOnce(&dyn ViewObject) -> bool,
    ) -> Result<Option<ViewReference>> {
        let child = row.find_view_by_id(id as i32)?;
        let binding = child.as_ref().map(|child| {
            let allocation = child.allocation()?;
            if !is_expected_type(allocation.as_ref()) {
                return Err(class_cast());
            }
            Ok(ViewBinding::from_allocation(&allocation))
        }).transpose()?;
        let retired = std::mem::replace(slot(&mut self.fields().children), binding);
        drop(retired);
        Ok(child)
    }

    pub(crate) fn set_force_show_icon(&self, force: bool) {
        let mut fields = self.fields();
        fields.preserve_icon_spacing = force;
        fields.force_show_icon = force;
    }

    pub(crate) fn shows_icon(&self) -> bool {
        self.fields().force_show_icon
    }

    pub(crate) unsafe fn initialize(&self, item: Arc<MenuItem>, _menu_type: i32) -> Result<()> {
        let retired = self.fields().item.replace(item.clone());
        drop(retired);
        let view = self.inherited_view();
        unsafe {
            view.set_visibility(if item.is_visible()? { 0 } else { 8 })?;
            self.set_title(item.title())?;
            self.set_checkable(item.is_checkable())?;
            let show_shortcut = item.should_show_shortcut()?;
            let (shortcut, _) = item.shortcut()?;
            self.set_shortcut(show_shortcut, shortcut)?;
            self.set_icon(item.icon()?)?;
            let reference = view.reference()?;
            let allocation = reference.allocation()?;
            reference.with_read(|read| allocation.set_enabled_in_read(item.is_enabled(), read))?;
            if let Some(arrow) = self.child(|children| &children.arrow)? {
                arrow
                    .view()
                    .set_visibility(if item.has_submenu() { 0 } else { 8 })?;
            }
            let description = item.content_description().map(|text| text.rooted());
            reference.with_read(|read| view.set_content_description_sequence(description, Some(read)))?;
        }
        Ok(())
    }

    unsafe fn set_title(&self, title: Option<TextRef>) -> Result<()> {
        let visible = title.is_some();
        if let Some(title) = title {
            let title_view = self.require_child(|children| &children.title)?;
            let allocated = title_view.allocation()?;
            let text = allocated.text_view_superclass().ok_or_else(class_cast)?;
            title_view.with_read(|read| unsafe {
                text.set_text_sequence_super(Some(title.rooted()), read)
            })?;
        }
        let current = self.require_child(|children| &children.title)?;
        unsafe { set_visible(&current, visible) }
    }

    unsafe fn set_shortcut(&self, show: bool, _shortcut: u16) -> Result<()> {
        let visible = show && self.require_item()?.should_show_shortcut()?;
        if visible {
            let shortcut_view = self.child(|children| &children.shortcut)?;
            let label = unsafe { self.require_item()?.shortcut_label()? };
            let shortcut_view = shortcut_view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let allocated = shortcut_view.allocation()?;
            let text = allocated.text_view_superclass().ok_or_else(class_cast)?;
            shortcut_view.with_read(|read| unsafe { text.set_text_plain(Some(&label), read) })?;
        }
        let current = self.require_child(|children| &children.shortcut)?;
        unsafe { set_visible(&current, visible) }
    }

    unsafe fn get_inflater(&self) -> Result<Arc<LayoutInflater>> {
        let existing = self.fields().inflater.clone();
        if let Some(inflater) = existing {
            return Ok(inflater);
        }
        let view = self.inherited_view();
        let context = view
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = unsafe { context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&reference) }
            .ok_or_else(class_cast)?
            .inflater()
            .clone();
        let retired = self.fields().inflater.replace(inflater.clone());
        drop(retired);
        Ok(inflater)
    }

    unsafe fn inflate_child(&self, resource: u32) -> Result<ViewReference> {
        let row = self.inherited_view().reference()?;
        unsafe {
            self.get_inflater()?.inflate(
                resource,
                Some(row),
                false,
                &ConstructorResources::framework(),
            )
        }
    }

    unsafe fn add_content(&self, child: &ViewReference, allocation: Arc<dyn ViewObject>, index: i32)
        -> Result<()> {
        let parent = match self.child(|children| &children.content)? {
            Some(content) => content,
            None => self.inherited_view().reference()?,
        };
        let parent_allocation = parent.allocation()?;
        let group = parent_allocation.inherited_group().ok_or_else(class_cast)?;
        unsafe { group.add_view_at_in_source(Some(allocation), index, Some(child), Some(&parent)) }
    }

    unsafe fn check_control(&self, exclusive: bool) -> Result<ViewReference> {
        let slot: fn(&Children) -> &Option<ViewBinding> = if exclusive {
            |children| &children.radio
        } else {
            |children| &children.checkbox
        };
        let control = self.child(slot)?;
        if let Some(control) = control {
            return Ok(control);
        }
        let control = unsafe {
            self.inflate_child(
                if exclusive {
                    r::ITEM_RADIO
                } else {
                    r::ITEM_CHECKBOX
                },
            )?
        };
        let allocation = control.allocation()?;
        let (text, _) = crate::native_button::compound_button::compound_button(allocation.as_ref())
            .ok_or_else(class_cast)?;
        let expected: &[u16] = if exclusive {
            crate::native_view::declaration_name!("android.widget.RadioButton")
        } else {
            crate::native_view::declaration_name!("android.widget.CheckBox")
        };
        if text.parent_methods().declaration_name()? != expected {
            return Err(class_cast());
        }
        let binding = ViewBinding::from_allocation(&allocation);
        let retired = {
            let mut fields = self.fields();
            let slot = if exclusive { &mut fields.children.radio } else { &mut fields.children.checkbox };
            slot.replace(binding)
        };
        drop(retired);
        unsafe { self.add_content(&control, allocation, -1)? };
        self.require_child(slot)
    }

    unsafe fn set_checkable(&self, checkable: bool) -> Result<()> {
        if !checkable {
            let fields = self.fields();
            if fields.children.checkbox.is_none() && fields.children.radio.is_none() {
                return Ok(());
            }
        }
        let exclusive = self.require_item()?.is_exclusive();
        let control = unsafe { self.check_control(exclusive)? };
        if checkable {
            let other = self.child(|children| {
                if exclusive {
                    &children.checkbox
                } else {
                    &children.radio
                }
            })?;
            unsafe {
                set_checked(&control, self.require_item()?.is_checked())?;
                set_visible(&control, true)?;
            }
            if let Some(other) = other {
                unsafe { set_visible(&other, false)? };
            }
        } else {
            if let Some(check) = self.child(|children| &children.checkbox)? {
                unsafe { set_visible(&check, false)? };
            }
            if let Some(radio) = self.child(|children| &children.radio)? {
                unsafe { set_visible(&radio, false)? };
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn set_checked(&self, checked: bool) -> Result<()> {
        let item = self.require_item()?;
        let control = unsafe { self.check_control(item.is_exclusive())? };
        unsafe { set_checked(&control, checked) }
    }

    unsafe fn set_icon(&self, icon: Option<DrawableReference>) -> Result<()> {
        let menu_shows_icon = self.require_item()?.should_show_icon()?;
        let (preserve, force, has_image) = {
            let fields = self.fields();
            (fields.preserve_icon_spacing, fields.force_show_icon, fields.children.icon.is_some())
        };
        let show = menu_shows_icon || force;
        if !show && !preserve {
            return Ok(());
        }
        if !has_image {
            if icon.is_none() && !preserve {
                return Ok(());
            }
            let layout = if self.fixed_size_icon { r::FIXED_ITEM_ICON } else { r::ITEM_ICON };
            let image = unsafe { self.inflate_child(layout)? };
            let allocation = image.allocation()?;
            allocation.image_view_superclass().ok_or_else(class_cast)?;
            let retired = self.fields().children.icon.replace(ViewBinding::from_allocation(&allocation));
            drop(retired);
            unsafe { self.add_content(&image, allocation, 0)? };
        }
        // Insertion and Drawable callbacks can reenter the row before its next field read.
        let visible = icon.is_some() || self.fields().preserve_icon_spacing;
        if visible {
            let image = self.require_child(|children| &children.icon)?;
            unsafe { set_image(&image, if show { icon } else { None })? };
        }
        let current = self.require_child(|children| &children.icon)?;
        unsafe { set_visible(&current, visible) }
    }

    pub(crate) unsafe fn set_group_divider(&self, enabled: bool) -> Result<()> {
        if let Some(divider) = self.child(|children| &children.divider)? {
            unsafe { set_visible(&divider, !self.list_has_divider && enabled)? };
        }
        Ok(())
    }

    pub(crate) fn adjust_selection_bounds(&self, bounds: &mut [i32; 4]) -> Result<()> {
        if let Some(divider) = self
            .child(|children| &children.divider)?
            .filter(|divider| divider.view().visibility() == 0)
        {
            let params = divider
                .view()
                .layout_params()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let margins = params
                .group_parameters()
                .filter(|params| params.is_linear_layout())
                .and_then(|params| params.margin_fields())
                .ok_or_else(class_cast)?;
            let [_, top, _, bottom] = margins.margins();
            bounds[1] = bounds[1]
                .wrapping_add(divider.view().height())
                .wrapping_add(top)
                .wrapping_add(bottom);
        }
        Ok(())
    }

    fn measure_icon_spacing(&self) -> Result<()> {
        if !self.fields().preserve_icon_spacing {
            return Ok(());
        }
        let Some(icon) = self.child(|children| &children.icon)? else {
            return Ok(());
        };
        let row = self.inherited_view().layout_params();
        let image = icon.view().layout_params();
        let image = image.as_ref().map(|params| {
            params.group_parameters().filter(|params| params.is_linear_layout())
                .ok_or_else(class_cast)
        }).transpose()?;
        let height = row.ok_or_else(native_throwable_sdk::null_pointer_failure)?.size().1;
        if height > 0 {
            let params = image.ok_or_else(native_throwable_sdk::null_pointer_failure)?.base();
            if params.size().0 <= 0 {
                params.set_width(height);
            }
        }
        Ok(())
    }
}

impl ViewObject for ListMenuItemView {
    #[allow(private_interfaces, reason = "Framework owns the node passed to this override")]
    unsafe fn initialize_accessibility_node(
        &self, node: &mut crate::native_accessibility_node_info::AccessibilityNode,
    ) -> Result<()> {
        unsafe { self.linear.inherited_view().initialize_accessibility_node_super(self, node)?; }
        if self.item().is_some_and(|item| item.has_submenu()) {
            node.set_property(crate::native_accessibility_node_info::AccessibilityNode::OPENS_POPUP, true);
        }
        Ok(())
    }

    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.LinearLayout")
    }
    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(Self::class_name())
    }
    fn inherited_view(&self) -> Arc<View> {
        self.linear.inherited_view()
    }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        self.linear.inherited_group()
    }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
        self.linear.group_layout()
    }
    fn list_menu_item_view(&self) -> Option<&Self> {
        Some(self)
    }
    fn linear_layout_superclass(&self) -> Option<&LinearLayout> {
        Some(self.linear.as_ref())
    }

    fn on_finish_inflate(&self) -> Result<()> {
        self.linear.on_finish_inflate()?;
        let row = self.inherited_view().reference()?;
        unsafe {
            row.view()
                .set_background_drawable(self.background.clone())?
        };
        let text = |view: &dyn ViewObject| view.text_view_superclass().is_some();
        let image = |view: &dyn ViewObject| view.image_view_superclass().is_some();
        let title = self.record_inflated_child(&row, r::TITLE, |children| &mut children.title, text)?;
        if self.text_appearance != -1 {
            let title = title
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let allocated = title.allocation()?;
            let text = allocated
                .text_view_superclass()
                .map(|text| text.text_view_owner())
                .ok_or_else(class_cast)?;
            title.with_read(|read| unsafe {
                text.set_text_appearance_from_context(
                    row.view().context().map(Arc::as_ref),
                    self.text_appearance,
                    read,
                )
            })?;
        }
        self.record_inflated_child(&row, r::SHORTCUT, |children| &mut children.shortcut, text)?;
        let arrow = self.record_inflated_child(&row, r::SUBMENU_ARROW, |children| &mut children.arrow, image)?;
        if let Some(arrow) = arrow {
            unsafe { set_image(&arrow, self.submenu_arrow.clone())? };
        }
        self.record_inflated_child(&row, r::GROUP_DIVIDER, |children| &mut children.divider, image)?;
        self.record_inflated_child(&row, r::CONTENT, |children| &mut children.content,
            |view| view.linear_layout_superclass().is_some())?;
        Ok(())
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        self.measure_icon_spacing()?;
        unsafe { self.linear.on_measure(width, height) }
    }

    unsafe fn on_measure_in_read(
        &self,
        width: i32,
        height: i32,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        self.measure_icon_spacing()?;
        unsafe { self.linear.on_measure_in_read(width, height, read) }
    }

    unsafe fn on_layout(
        &self,
        changed: bool,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    ) -> Result<()> {
        unsafe { self.linear.on_layout(changed, left, top, right, bottom) }
    }

    unsafe fn on_rtl_properties_changed(&self, direction: i32) -> Result<()> {
        unsafe { self.linear.on_rtl_properties_changed(direction) }
    }
    fn resolve_layout_params(&self) -> Result<()> {
        self.linear.resolve_layout_params()
    }
    fn resolve_layout_params_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        self.linear.resolve_layout_params_in_read(read)
    }
    fn get_baseline(&self) -> Result<i32> {
        self.linear.get_baseline()
    }

    fn on_set_alpha(&self, alpha: i32) -> Result<bool> {
        self.linear.on_set_alpha(alpha)
    }

    fn has_transient_state(&self) -> bool {
        self.linear.has_transient_state()
    }

    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<()> {
        unsafe { self.linear.invalidate_drawable(who) }
    }
    unsafe fn on_draw(&self, canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<()> {
        unsafe { self.linear.on_draw(canvas) }
    }
}

fn class_cast() -> CallbackFailure {
    native_throwable_sdk::class_cast_message(None)
}

unsafe fn set_image(view: &ViewReference, drawable: Option<DrawableReference>) -> Result<()> {
    let allocation = view.allocation()?;
    let image = allocation.image_view_superclass().ok_or_else(class_cast)?;
    unsafe { image.set_image_drawable_super(drawable) }
}

unsafe fn set_checked(view: &ViewReference, checked: bool) -> Result<()> {
    let allocation = view.allocation()?;
    let (text, state) = crate::native_button::compound_button::compound_button(allocation.as_ref())
        .ok_or_else(class_cast)?;
    unsafe { state.set_checked(text, checked) }
}

unsafe fn set_visible(view: &ViewReference, visible: bool) -> Result<()> {
    let value = if visible { 0 } else { 8 };
    if view.view().visibility() != value {
        unsafe { view.view().set_visibility(value)? };
    }
    Ok(())
}
