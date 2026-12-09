// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ActionMenuView.java
//   Copyright (C) 2010 The Android Open Source Project

//! ActionMenuView and its original action and overflow presenter.
mod item;
mod layout;
mod presenter;
mod sdk;

pub(crate) use item::ActionMenuItemView;
pub(crate) use presenter::create_presenter_state;
pub(crate) use presenter::ActionMenuPresenter;

use crate::{
    native_linear_layout::{LayoutParams as LinearParams, LinearLayout},
    native_menu::{Callback, MenuBuilder, MenuItem, Presenter},
    native_view::{
        ConstructorResources, DrawableReference, LayoutParams, LayoutParamsObject,
        MarginLayoutParams, MeasureSpec, View, ViewContext, ViewGroup,
        ViewGroupLayout, ViewLayoutParamsReference, ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(super) type ItemClick = dyn Fn(&Arc<MenuItem>) -> Result<bool> + Send + Sync;

#[derive(Clone, Copy, Default)]
struct Cells {
    used: i32,
    extra: i32,
    expandable: bool,
    prevent_edge_offset: bool,
    expanded: bool,
}

/// The original LinearLayout parameters plus mutable ActionMenuView cell fields.
pub(crate) struct ActionMenuLayoutParams {
    linear: LinearParams,
    overflow: bool,
    cells: Mutex<Cells>,
}

impl ActionMenuLayoutParams {
    fn new(linear: LinearParams, overflow: bool) -> Arc<Self> {
        Arc::new(Self {
            linear,
            overflow,
            cells: Mutex::new(Cells::default()),
        })
    }

    fn default(overflow: bool) -> Result<Arc<Self>> {
        let linear = LinearParams::from_size(-2, -2);
        linear.set_linear_layout_gravity(0x10)?;
        Ok(Self::new(linear, overflow))
    }

    fn sized(width: i32, height: i32) -> Arc<Self> {
        Self::new(LinearParams::from_size(width, height), false)
    }

    unsafe fn from_attributes(
        context: &dyn ViewContext, parser: Option<&mut XmlResourceParser>,
    ) -> Result<Arc<Self>> {
        Ok(Self::new(unsafe { LinearParams::from_attributes(context, parser)? }, false))
    }

    fn copy(source: &ViewLayoutParamsReference, typed: bool) -> Result<Arc<Self>> {
        let ViewLayoutParamsReference::Group(params) = source else {
            if typed { return Err(native_throwable_sdk::class_cast_message(None)); }
            let (width, height) = source.size();
            return Ok(Self::sized(width, height));
        };
        let overflow = if typed {
            params.action_menu_layout().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.overflow
        } else { false };
        Ok(Self::new(LinearParams::copy_fields(params.as_ref(), typed), overflow))
    }

    fn cells(&self) -> MutexGuard<'_, Cells> {
        lock(&self.cells)
    }

    fn margins(&self) -> [i32; 4] {
        self.linear
            .margin_fields()
            .expect("LinearLayout margins")
            .margins()
    }

    fn reset_margins(&self) {
        let [_, top, _, bottom] = self.margins();
        self.linear
            .margin_fields()
            .expect("LinearLayout margins")
            .set_absolute_margin_fields([0, top, 0, bottom]);
    }
}

impl LayoutParamsObject for ActionMenuLayoutParams {
    fn class_name(&self) -> &'static str {
        "android.widget.ActionMenuView$LayoutParams"
    }
    fn base(&self) -> &LayoutParams {
        self.linear.base()
    }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> {
        self.linear.margin_fields()
    }
    fn is_linear_layout(&self) -> bool {
        true
    }
    fn is_frame_layout(&self) -> bool {
        false
    }
    fn frame_gravity(&self) -> Option<i32> {
        None
    }
    fn linear_values(&self) -> Option<(f32, i32)> {
        self.linear.linear_values()
    }
    fn set_linear_weight(&self, value: f32) -> Result<()> {
        self.linear.set_linear_weight(value)
    }
    fn set_linear_layout_gravity(&self, value: i32) -> Result<()> {
        self.linear.set_linear_layout_gravity(value)
    }
    fn resolve_layout_direction(&self, direction: i32) {
        self.linear.resolve_layout_direction(direction);
    }
    fn action_menu_layout(&self) -> Option<&Self> {
        Some(self)
    }
}

struct Fields {
    menu: Option<Arc<MenuBuilder>>,
    presenter: Option<Arc<ActionMenuPresenter>>,
    popup_theme: u32,
    popup_context: Arc<dyn ViewContext>,
    callback: Option<Arc<dyn Callback>>,
    presenter_callback: Option<Arc<dyn crate::native_menu::PresenterCallback>>,
    click: Option<Arc<ItemClick>>,
    format: bool,
    format_width: i32,
    reserve_overflow: bool,
}

pub(crate) struct ActionMenuView {
    linear: Arc<LinearLayout>,
    same: Weak<Self>,
    min_cell: i32,
    item_padding: i32,
    fields: Mutex<Fields>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ActionMenuView {
    /// The original Context/AttributeSet constructor on the hierarchy owner.
    pub(crate) unsafe fn new(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: Option<&mut XmlResourceParser>,
        source_layout: u32,
    ) -> Result<Arc<Self>> {
        let linear = unsafe {
            LinearLayout::new_styled_with_class(
                context.clone(),
                crate::native_view::declaration_name!("android.widget.ActionMenuView"),
                ids,
                parser,
                source_layout,
                [0, 0],
                None,
            )?
        };
        linear.set_baseline_aligned(false);
        linear.use_action_menu_dividers();
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = crate::native_system_resources::density_for_resources(&resources)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let allocation = Arc::new_cyclic(|same| Self {
            linear,
            same: same.clone(),
            min_cell: (56.0 * density) as i32,
            item_padding: (4.0 * density) as i32,
            fields: Mutex::new(Fields {
                menu: None,
                presenter: None,
                popup_theme: 0,
                popup_context: context,
                callback: None,
                presenter_callback: None,
                click: None,
                format: false,
                format_width: 0,
                reserve_overflow: false,
            }),
        });
        let receiver: Arc<dyn ViewObject> = allocation.clone();
        allocation.view().bind_allocation(&receiver);
        Ok(allocation)
    }

    pub(super) fn view(&self) -> Arc<View> {
        self.linear.inherited_view()
    }
    pub(super) fn group(&self) -> Arc<ViewGroup> {
        self.linear
            .inherited_group()
            .expect("LinearLayout ViewGroup")
    }

    unsafe fn layout_params_from_attributes(&self, parser: Option<&mut XmlResourceParser>)
        -> Result<Arc<ActionMenuLayoutParams>> {
        let view = self.view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { ActionMenuLayoutParams::from_attributes(context.as_ref(), parser) }
    }

    fn layout_params_from_existing(source: Option<&ViewLayoutParamsReference>)
        -> Result<Arc<ActionMenuLayoutParams>> {
        let Some(source) = source else { return ActionMenuLayoutParams::default(false); };
        let same_class = source.group_parameters().is_some_and(|params| params.action_menu_layout().is_some());
        let params = ActionMenuLayoutParams::copy(source, same_class)?;
        if params.linear.values().1 <= 0 {
            params.linear.set_linear_layout_gravity(0x10)?;
        }
        Ok(params)
    }

    pub(super) fn child(&self, index: usize) -> Result<ViewReference> {
        self.group().with_child_at_rooted(index, |_, source| {
            source.cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
        })
    }

    pub(super) fn presenter(&self) -> Option<Arc<ActionMenuPresenter>> {
        lock(&self.fields).presenter.clone()
    }

    pub(crate) unsafe fn set_popup_theme(&self, theme: u32) -> Result<()> {
        {
            let mut fields = lock(&self.fields);
            if fields.popup_theme == theme {
                return Ok(());
            }
            fields.popup_theme = theme;
        }
        let view = self.view();
        let context = view
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let themed = if theme == 0 {
            context.clone()
        } else {
            unsafe { context.clone().wrap_theme(theme)? }
        };
        let retired = std::mem::replace(&mut lock(&self.fields).popup_context, themed);
        drop(retired);
        Ok(())
    }

    pub(crate) fn popup_theme(&self) -> u32 {
        lock(&self.fields).popup_theme
    }

    pub(crate) fn popup_context(&self) -> Arc<dyn ViewContext> {
        lock(&self.fields).popup_context.clone()
    }

    pub(crate) fn set_item_click_listener(&self, click: Option<Arc<ItemClick>>) {
        let retired = std::mem::replace(&mut lock(&self.fields).click, click);
        drop(retired);
    }

    pub(crate) fn set_menu_callbacks(
        &self,
        presenter: Option<Arc<dyn crate::native_menu::PresenterCallback>>,
        menu: Option<Arc<dyn Callback>>,
    ) {
        let retired = {
            let mut fields = lock(&self.fields);
            (
                std::mem::replace(&mut fields.presenter_callback, presenter),
                std::mem::replace(&mut fields.callback, menu),
            )
        };
        drop(retired);
    }

    pub(crate) unsafe fn menu(&self) -> Result<Arc<MenuBuilder>> {
        if let Some(menu) = self.peek_menu() {
            return Ok(menu);
        }
        let view = self.view();
        let context = view
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let menu = unsafe { MenuBuilder::new(context.clone())? };
        self.initialize(Some(menu.clone()));
        menu.set_callback(Some(Arc::new(MenuCallback(self.same.clone()))));
        let (popup_context, callback) = {
            let fields = lock(&self.fields);
            (
                fields.popup_context.clone(),
                fields.presenter_callback.clone(),
            )
        };
        let presenter = ActionMenuPresenter::new(context.clone());
        let retired = lock(&self.fields).presenter.replace(presenter.clone());
        drop(retired);
        presenter.set_reserve_overflow(true);
        presenter.set_callback(callback);
        let registered: Arc<dyn Presenter> = presenter.clone();
        if let Err(error) = menu.add_presenter(&registered, &popup_context) {
            menu.remove_presenter(&registered);
            let retired = {
                let mut fields = lock(&self.fields);
                if fields.menu.as_ref().is_some_and(|current| Arc::ptr_eq(current, &menu))
                    && fields.presenter.as_ref().is_some_and(|current| Arc::ptr_eq(current, &presenter))
                {
                    (fields.menu.take(), fields.presenter.take())
                } else {
                    (None, None)
                }
            };
            drop(retired);
            return Err(error);
        }
        self.presenter().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_menu_view(self);
        self.peek_menu().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn peek_menu(&self) -> Option<Arc<MenuBuilder>> {
        lock(&self.fields).menu.clone()
    }

    pub(super) fn initialize(&self, menu: Option<Arc<MenuBuilder>>) {
        let retired = std::mem::replace(&mut lock(&self.fields).menu, menu);
        drop(retired);
    }

    pub(super) fn set_presenter(&self, presenter: Arc<ActionMenuPresenter>) {
        let retired = lock(&self.fields).presenter.replace(presenter.clone());
        presenter.set_menu_view(self);
        drop(retired);
    }

    pub(super) unsafe fn invoke_item(&self, item: Arc<MenuItem>) -> Result<bool> {
        let menu = self
            .peek_menu()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { menu.perform_item_action(Some(item), None, 0) }
    }

    pub(crate) unsafe fn show_overflow_menu(&self) -> Result<bool> {
        self.presenter().map_or(Ok(false), |presenter| unsafe {
            presenter.show_overflow_menu()
        })
    }

    pub(crate) unsafe fn hide_overflow_menu(&self) -> Result<bool> {
        self.presenter().map_or(Ok(false), |presenter| unsafe {
            presenter.hide_overflow_menu()
        })
    }

    pub(crate) fn is_overflow_menu_showing(&self) -> bool {
        self.presenter()
            .is_some_and(|presenter| presenter.is_overflow_menu_showing())
    }

    pub(crate) fn is_overflow_menu_show_pending(&self) -> bool {
        self.presenter()
            .is_some_and(|presenter| presenter.is_overflow_menu_show_pending())
    }

    pub(crate) unsafe fn dismiss_popup_menus(&self) -> Result<()> {
        self.presenter().map_or(Ok(()), |presenter| unsafe {
            presenter.dismiss_popup_menus().map(|_| ())
        })
    }

    pub(super) fn set_overflow_reserved(&self, reserved: bool) {
        lock(&self.fields).reserve_overflow = reserved;
    }

    pub(crate) fn is_overflow_reserved(&self) -> bool {
        lock(&self.fields).reserve_overflow
    }

    pub(crate) unsafe fn set_overflow_icon(&self, icon: Option<DrawableReference>) -> Result<()> {
        unsafe { self.menu()? };
        let presenter = self
            .presenter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { presenter.set_overflow_icon(icon) }
    }

    pub(crate) unsafe fn overflow_icon(&self) -> Result<Option<DrawableReference>> {
        unsafe { self.menu()? };
        let presenter = self
            .presenter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(presenter.overflow_icon())
    }

    pub(crate) fn set_expanded_action_views_exclusive(&self, exclusive: bool) -> Result<()> {
        self.presenter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_expanded_action_views_exclusive(exclusive);
        Ok(())
    }

    unsafe fn measure(
        &self,
        width: i32,
        height: i32,
        read: Option<&ViewReadLoan<'_>>,
    ) -> Result<()> {
        let format = MeasureSpec::mode(width) == MeasureSpec::EXACTLY;
        let size = MeasureSpec::size(width);
        let changed_menu = {
            let mut fields = lock(&self.fields);
            if format != fields.format {
                fields.format = format;
                fields.format_width = 0;
            }
            if format && size != fields.format_width && fields.menu.is_some() {
                fields.format_width = size;
                fields.menu.clone()
            } else {
                None
            }
        };
        if let Some(menu) = changed_menu {
            menu.items_changed(true)?;
        }
        let count = self.group().child_count();
        let format = lock(&self.fields).format;
        if format && count != 0 {
            return unsafe { self.measure_exact(width, height, count) };
        }
        for index in 0..count {
            let child = self.child(index)?;
            layout::action_params(&layout::params(child.view())?)?.reset_margins();
        }
        unsafe { self.linear.measure_super(width, height, read) }
    }
}

struct MenuCallback(Weak<ActionMenuView>);
impl Callback for MenuCallback {
    fn item_selected(&self, _menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        let click = self
            .0
            .upgrade()
            .and_then(|view| lock(&view.fields).click.clone());
        click.map_or(Ok(false), |click| click(item))
    }

    fn mode_changed(&self, menu: &MenuBuilder) -> Result<()> {
        let callback = self
            .0
            .upgrade()
            .and_then(|view| lock(&view.fields).callback.clone());
        callback.map_or(Ok(()), |callback| callback.mode_changed(menu))
    }
}

impl ViewObject for ActionMenuView {
    unsafe fn dispatch_populate_accessibility_event(
        &self, _: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<bool> {
        Ok(false)
    }
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.LinearLayout")
    }
    fn action_menu_view(&self) -> Option<&Self> {
        Some(self)
    }

    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(crate::native_view::declaration_name!(
            "android.widget.ActionMenuView"
        ))
    }

    fn inherited_view(&self) -> Arc<View> {
        self.view()
    }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        Some(self.group())
    }
    fn linear_layout_superclass(&self) -> Option<&LinearLayout> {
        Some(self.linear.as_ref())
    }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
        Some(self)
    }
    fn on_finish_inflate(&self) -> Result<()> {
        self.linear.on_finish_inflate()
    }
    fn resolve_layout_params(&self) -> Result<()> {
        self.linear.resolve_layout_params()
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool> {
        self.linear.on_set_alpha(alpha)
    }
    fn has_transient_state(&self) -> bool {
        self.linear.has_transient_state()
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        unsafe { self.measure(width, height, None) }
    }

    unsafe fn on_measure_in_read(
        &self,
        width: i32,
        height: i32,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe { self.measure(width, height, Some(read)) }
    }

    unsafe fn on_layout(
        &self,
        _changed: bool,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    ) -> Result<()> {
        let format = lock(&self.fields).format;
        let bounds = [left, top, right, bottom];
        if format {
            unsafe { self.layout_exact(bounds) }
        } else {
            unsafe { self.linear.layout_super(bounds) }
        }
    }

    unsafe fn on_draw(&self, canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<()> {
        unsafe { self.linear.on_draw(canvas) }
    }

    fn get_baseline(&self) -> Result<i32> {
        self.linear.get_baseline()
    }

    fn should_delay_child_pressed_state_super(&self) -> bool {
        false
    }

    unsafe fn on_rtl_properties_changed(&self, direction: i32) -> Result<()> {
        unsafe { self.linear.on_rtl_properties_changed(direction) }
    }

    unsafe fn on_configuration_changed(
        &self,
        config: Option<&crate::native_configuration::ConfigurationReference>,
    ) -> Result<()> {
        unsafe { self.linear.on_configuration_changed(config)? };
        if let Some(presenter) = self.presenter() {
            presenter.update_menu_view(false)?;
            let presenter = self.presenter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if presenter.is_overflow_menu_showing() {
                unsafe {
                    presenter.hide_overflow_menu()?;
                    self.presenter().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .show_overflow_menu()?;
                }
            }
        }
        Ok(())
    }

    unsafe fn on_detached_from_window(&self) -> Result<()> {
        unsafe { self.linear.on_detached_from_window().and(self.dismiss_popup_menus()) }
    }

    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<()> {
        unsafe { self.linear.invalidate_drawable(who) }
    }
}

impl ViewGroupLayout for ActionMenuView {
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>> {
        Ok(Some(ActionMenuLayoutParams::default(false)?))
    }

    unsafe fn generate_layout_params(
        &self,
        parser: &mut XmlResourceParser,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(unsafe { self.layout_params_from_attributes(Some(parser))? })
    }

    fn copy_layout_params(
        &self,
        params: &Arc<dyn LayoutParamsObject>,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        let source = ViewLayoutParamsReference::Group(params.clone());
        Ok(Self::layout_params_from_existing(Some(&source))?)
    }

    fn copy_window_layout_params(&self, (width, height): (i32, i32))
        -> Result<Arc<dyn LayoutParamsObject>> {
        let params = ActionMenuLayoutParams::sized(width, height);
        params.linear.set_linear_layout_gravity(0x10)?;
        Ok(params)
    }

    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool> {
        Ok(params.action_menu_layout().is_some())
    }

    fn on_view_removed(
        &self,
        _child: &Arc<dyn ViewObject>,
        _source: Option<&ViewReference>,
        _child_source: Option<&ViewReference>,
    ) -> Result<()> {
        Ok(())
    }
}
