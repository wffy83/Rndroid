// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/ExpandedMenuView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Concrete ListView over AdapterView's original ViewGroup and AbsListView state.

use super::{
    list_binding::{ListBinding, ListViewOwner},
    list_layout_params::{ListLayoutParams, MATCH_PARENT, WRAP_CONTENT},
    recycle_bin::RecycleOwner,
    view::{AdapterView, AdapterViewOwner, DirectChildMutation, INVALID_POSITION},
    ListAdapter, Result,
};
use crate::{
    native_edge_effect::EdgeEffect,
    native_graphics_drawable::{BackgroundDrawableCallback, Insets},
    native_system_resources,
    native_view::{
        with_drawable, AccessibilityDelegate, ConstructorResources, DrawableReference,
        HierarchyState, LayoutParamsObject, View, ViewContext, ViewGroup, ViewGroupLayout,
        ViewLayoutParamsReference, ViewObject, ViewReadLoan, ViewReference,
    },
    native_view_tree_observer::OnTouchModeChangeListener,
};
use native_application_abi::fields::CallbackSource;
use native_system_resources_client::{styleables, ThemedTypedArray, XmlResourceParser};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

mod choice;
mod context_menu;
mod alert_list;
mod drawing;
mod scrolling_cache;
mod dropdown;
mod dropdown_auto_scroll;
mod dropdown_forwarded;
mod dropdown_hover;
mod expanded_menu;
mod text_filter;
mod menu;
pub(crate) use menu::MenuHoverListener;
use menu::MenuNavigation;
mod fast_scroll;
mod fling;
mod focus_selector;
mod position_scroller;
mod accessibility;
mod input;
mod filter_input_connection;
mod keyboard;
mod layout;
mod scroll_listener;
pub(crate) use scroll_listener::{ScrollListener, TOUCH_SCROLL};
pub(crate) mod saved_state;
mod scroll;
mod sdk;
mod r {
    include!(concat!(env!("OUT_DIR"), "/list_view_ids.rs"));
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum LayoutMode {
    #[default]
    Normal,
    ForceTop,
    SetSelection,
    ForceBottom,
    Specific,
    Sync,
    MoveSelection,
}

const TRANSCRIPT_NORMAL: i32 = 1;
const TRANSCRIPT_ALWAYS_SCROLL: i32 = 2;
const TOUCH_MODE_REST: i32 = -1;
const TOUCH_MODE_DOWN: i32 = 0;
const TOUCH_MODE_TAP: i32 = 1;
const TOUCH_MODE_DONE_WAITING: i32 = 2;
const TOUCH_MODE_SCROLL: i32 = 3;
const TOUCH_MODE_FLING: i32 = 4;
const TOUCH_MODE_OVERSCROLL: i32 = 5;
const TOUCH_MODE_OVERFLING: i32 = 6;

#[derive(Default)]
enum ListClass {
    #[default]
    Plain,
    Alert([i32; 2]),
    Dropdown(dropdown::Dropdown),
    ExpandedMenu(expanded_menu::ExpandedMenu),
}

impl ListClass {
    fn name(&self) -> &'static [u16] {
        match self {
            Self::Plain => crate::native_view::declaration_name!("android.widget.ListView"),
            Self::Alert(_) => alert_list::CLASS,
            Self::Dropdown(dropdown) => dropdown.class_name(),
            Self::ExpandedMenu(_) => expanded_menu::CLASS,
        }
    }

    fn dropdown(&self) -> Option<&dropdown::Dropdown> {
        match self { Self::Dropdown(value) => Some(value), _ => None }
    }

    fn dropdown_mut(&mut self) -> Option<&mut dropdown::Dropdown> {
        match self { Self::Dropdown(value) => Some(value), _ => None }
    }
}

struct State {
    choice_action_mode: choice::ChoiceActionMode,
    /// Row context / inward owner / ordinary context menu / replacement or ListView drop.
    context_menu_info: Option<Arc<super::context_menu_info::AdapterContextMenuInfo>>,
    class: ListClass,
    /// AutoScroller / strong member / edge scroll frames / cancelled and released on detach.
    dropdown_scroller: Option<Arc<dropdown_auto_scroll::AutoScroller>>,
    /// ResolveHover / strong member / defer selector updates / next touch, detach, or dispatch.
    resolve_hover: Option<Arc<dropdown_hover::ResolveHover>>,
    /// OnScrollListener / retained on this View's Looper / notifications / replacement or drop.
    scroll_listener: Option<Arc<dyn scroll_listener::ScrollListener>>,
    /// Optional legacy indicator Views, in up/down order. Ancestor links are weak.
    scroll_indicators: [Option<super::view::AssociatedView>; 2],
    last_scroll_state: i32,
    velocity_scale: f32,
    position_scroll: Option<Box<position_scroller::PositionScroller>>,
    position_scroll_after_layout: Option<position_scroller::PositionRequest>,
    layout_mode: LayoutMode,
    list_padding: [i32; 4],
    width_measure_spec: i32,
    selected_top: i32,
    selector_position: i32,
    selector_padding: [i32; 4],
    selector_bounds: [i32; 4],
    selector_child_enabled: bool,
    /// Actual list selector / retained / measurement and selected item / replacement or owner drop.
    selector: Option<DrawableReference>,
    draw_selector_on_top: bool,
    /// Original dividers and overscroll drawables / retained / replacement or owner drop.
    divider: Option<DrawableReference>,
    divider_height: i32,
    divider_is_opaque: bool,
    overscroll_header: Option<DrawableReference>,
    overscroll_footer: Option<DrawableReference>,
    header_dividers: bool,
    footer_dividers: bool,
    stack_from_bottom: bool,
    scrolling_cache_enabled: bool,
    caching_started: bool,
    caching_active: bool,
    clear_scrolling_cache: Option<Arc<input::InputAction>>,
    cache_color_hint: i32,
    cache_color_opaque: bool,
    divider_paint: Option<crate::native_graphics_paint::Paint>,
    text_filter_enabled: bool,
    text_filter: Option<Box<text_filter::TextFilter>>,
    filter_popup_hidden: bool,
    filter_input_connection: Weak<filter_input_connection::FilterInputConnection>,
    filter_connection_attributes: Option<Arc<crate::native_editor_info::EditorInfo>>,
    transcript_mode: i32,
    force_transcript_scroll: bool,
    last_handled_item_count: i32,
    smooth_scrollbar: bool,
    fast_scroll_enabled: bool,
    fast_scroll_style: u32,
    fast_scroll_always_visible: bool,
    fast_scroller: Option<Arc<fast_scroll::FastScroller>>,
    report_children_to_content_capture: bool,
    /// Original item delegate / retained lazily / shared by bound rows until recycle or drop.
    item_accessibility_delegate: Option<Arc<AccessibilityDelegate>>,
    resurrect_to_position: i32,
    motion_position: i32,
    motion_view_original_top: i32,
    motion_view_new_top: i32,
    first_position_distance_guess: i32,
    last_position_distance_guess: i32,
    touch_mode: i32,
    overscroll_max: i32,
    input: input::InputState,
    pending_sync: Option<Arc<saved_state::Snapshot>>,
    last_window_touch_mode: Option<bool>,
    items_can_focus: bool,
    is_detaching: bool,
    focus_selector: Option<Arc<focus_selector::FocusSelector>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            choice_action_mode: choice::ChoiceActionMode::default(),
            context_menu_info: None,
            class: ListClass::Plain,
            dropdown_scroller: None,
            resolve_hover: None,
            scroll_listener: None,
            scroll_indicators: [None, None],
            last_scroll_state: scroll_listener::IDLE,
            velocity_scale: 1.0,
            position_scroll: None,
            position_scroll_after_layout: None,
            layout_mode: LayoutMode::Normal,
            list_padding: [0; 4],
            width_measure_spec: 0,
            selected_top: 0,
            selector_position: INVALID_POSITION,
            selector_padding: [0; 4],
            selector_bounds: [0; 4],
            selector_child_enabled: false,
            selector: None,
            draw_selector_on_top: false,
            divider: None,
            divider_height: 0,
            divider_is_opaque: true,
            overscroll_header: None,
            overscroll_footer: None,
            header_dividers: false,
            footer_dividers: false,
            stack_from_bottom: false,
            scrolling_cache_enabled: true,
            caching_started: false,
            caching_active: false,
            clear_scrolling_cache: None,
            cache_color_hint: 0,
            cache_color_opaque: false,
            divider_paint: None,
            text_filter_enabled: false,
            text_filter: None,
            filter_popup_hidden: false,
            filter_input_connection: Weak::new(),
            filter_connection_attributes: None,
            transcript_mode: 0,
            force_transcript_scroll: false,
            last_handled_item_count: 0,
            smooth_scrollbar: true,
            fast_scroll_enabled: false,
            fast_scroll_style: 0,
            fast_scroll_always_visible: false,
            fast_scroller: None,
            report_children_to_content_capture: false,
            item_accessibility_delegate: None,
            resurrect_to_position: INVALID_POSITION,
            motion_position: INVALID_POSITION,
            motion_view_original_top: 0,
            motion_view_new_top: 0,
            first_position_distance_guess: 0,
            last_position_distance_guess: 0,
            touch_mode: TOUCH_MODE_REST,
            overscroll_max: 0,
            input: input::InputState::default(),
            pending_sync: None,
            last_window_touch_mode: None,
            items_can_focus: false,
            is_detaching: false,
            focus_selector: None,
        }
    }
}

/// The same complete allocation owns its superclass, row binding, and view
/// tree listener. The listener and data observer hold weak back-references.
pub struct ListView {
    base: AdapterView,
    binding: ListBinding<Self>,
    state: Mutex<State>,
    top: EdgeEffect,
    bottom: EdgeEffect,
    touch_slop: i32,
    minimum_velocity: i32,
    maximum_velocity: i32,
    distance: i32,
    fling_distance: i32,
    vertical_scroll_factor: f32,
    fading_edge_length: i32,
    filter_density: f32,
    /// Same original owner Thread used by AbsListView FastScroller.
    owner_thread: std::thread::ThreadId,
    /// Actual registered listener / retained / owner detach or final release.
    touch_mode_listener: Arc<dyn OnTouchModeChangeListener>,
    same: Weak<Self>,
}

impl ListView {
    pub(crate) fn find_in_fixed_rows<T>(
        &self, skip: Option<&ViewReference>, find: impl FnMut(&ViewReference) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        self.binding.find_in_fixed_rows(skip, find)
    }

    /// Original ListView Context/attrs constructor delegation. A concrete
    /// consumer can retain the same ViewReference returned by this allocation.
    ///
    /// # Safety
    /// The Context and parser are live on the allocating hierarchy caller.
    pub(crate) unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source_layout_id: u32,
    ) -> Result<Arc<Self>> {
        unsafe {
            Self::new_styled(
                context,
                ids,
                Some(parser),
                source_layout_id,
                [r::LIST_VIEW_STYLE, 0],
            )
        }
    }

    /// Original most-specific ListView constructor over AbsListView's attrs path.
    ///
    /// # Safety
    /// The original Context, parser and resource owner remain live through callbacks.
    pub(super) unsafe fn new_styled(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: Option<&mut XmlResourceParser>,
        source_layout_id: u32,
        style: [u32; 2],
    ) -> Result<Arc<Self>> {
        unsafe { Self::new_styled_list(context, ids, parser, source_layout_id, style, ListClass::Plain) }
    }

    unsafe fn new_styled_list(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        mut parser: Option<&mut XmlResourceParser>,
        source_layout_id: u32,
        style: [u32; 2],
        list_class: ListClass,
    ) -> Result<Arc<Self>> {
        let class = list_class.name();
        let base = unsafe {
            AdapterView::new(
                context.clone(),
                class,
                ids,
                parser.as_deref_mut(),
                source_layout_id,
                style,
            )?
        };
        let bottom = EdgeEffect::new_with_styled_attributes(|| unsafe {
            styled(
                context.as_ref(),
                parser.as_deref_mut(),
                &styleables::EDGEEFFECT,
                [0, 0],
            )
        })?;
        let top = EdgeEffect::new_with_styled_attributes(|| unsafe {
            styled(
                context.as_ref(),
                parser.as_deref_mut(),
                &styleables::EDGEEFFECT,
                [0, 0],
            )
        })?;
        let config = unsafe {
            crate::native_view_configuration::ViewConfiguration::get(
                context.as_ref(),
                &ids.configuration,
            )?
        };
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let filter_density = crate::native_system_resources::density_for_resources(&resources)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        drop(resources);

        let list = Arc::new_cyclic(|same: &Weak<Self>| Self {
            base,
            binding: ListBinding::new(),
            state: Mutex::new(State { class: list_class, ..State::default() }),
            top,
            bottom,
            touch_slop: config.scaled_touch_slop(),
            minimum_velocity: config.scaled_minimum_fling_velocity(),
            maximum_velocity: config.scaled_maximum_fling_velocity(),
            distance: config.scaled_overscroll_distance(),
            fling_distance: config.scaled_overfling_distance(),
            vertical_scroll_factor: config.scaled_vertical_scroll_factor(),
            fading_edge_length: config.scaled_fading_edge_length(),
            filter_density,
            owner_thread: std::thread::current().id(),
            touch_mode_listener: Arc::new(TouchModeListener(same.clone())),
            same: same.clone(),
        });
        let allocation: Arc<dyn ViewObject> = list.clone();
        list.base.view().bind_allocation(&allocation);
        unsafe {
            list.base.view().set_clickable(true)?;
            list.base.set_focusable_in_touch_mode(list.as_ref(), true)?;
            list.base.view().set_will_not_draw(false)?;
        }

        let mut attributes = unsafe {
            styled(
                context.as_ref(),
                parser.as_deref_mut(),
                &r::ABSLISTVIEW,
                style,
            )?
        };
        list.base.view().save_attribute_data_for_styleable()?;
        if let Some(selector) =
            native_system_resources::styled_drawable(&attributes, r::ABSLISTVIEW_LISTSELECTOR)?
        {
            unsafe {
                list.set_selector(Some(Arc::new(Mutex::new(selector))))?;
            }
        }
        list.state().draw_selector_on_top =
            attributes.get_boolean_classified(r::ABSLISTVIEW_DRAWSELECTORONTOP, false)?;
        list.set_stack_from_bottom(
            attributes.get_boolean_classified(r::ABSLISTVIEW_STACKFROMBOTTOM, false)?,
        )?;
        unsafe { list.set_scrolling_cache_enabled(attributes.get_boolean_classified(r::ABSLISTVIEW_SCROLLINGCACHE, true)?)?; }
        list.state().text_filter_enabled =
            attributes.get_boolean_classified(r::ABSLISTVIEW_TEXTFILTERENABLED, false)?;
        list.state().transcript_mode = attributes.get_int(r::ABSLISTVIEW_TRANSCRIPTMODE, 0)?;
        let cache_color = attributes.get_color(r::ABSLISTVIEW_CACHECOLORHINT, 0)? as i32;
        list.set_cache_color_hint(cache_color)?;
        list.state().smooth_scrollbar =
            attributes.get_boolean_classified(r::ABSLISTVIEW_SMOOTHSCROLLBAR, true)?;
        unsafe { list.set_choice_mode(attributes.get_int(r::ABSLISTVIEW_CHOICEMODE, 0)?)? };
        list.state().fast_scroll_enabled =
            attributes.get_boolean_classified(r::ABSLISTVIEW_FASTSCROLLENABLED, false)?;
        list.state().fast_scroll_style =
            attributes.get_resource_id_classified(r::ABSLISTVIEW_FASTSCROLLSTYLE, 0)? as u32;
        list.state().fast_scroll_always_visible =
            attributes.get_boolean_classified(r::ABSLISTVIEW_FASTSCROLLALWAYSVISIBLE, false)?;
        attributes.recycle_classified()?;

        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = native_system_resources::configuration_for_resources(&resources)?;
        if configuration.with_fields(|config| config.ui_mode) == 6 {
            list.base.view().set_reveal_on_focus_hint(false);
        }

        let mut attributes = unsafe { styled(context.as_ref(), parser, &r::LISTVIEW, style)? };
        list.base.view().save_attribute_data_for_styleable()?;
        unsafe {
            list.binding.set_xml_entries(
                &list,
                &context,
                &attributes,
                r::LISTVIEW_ENTRIES,
                r::SIMPLE_LIST_ITEM_1,
            )?;
        }
        if let Some(divider) =
            native_system_resources::styled_drawable(&attributes, r::LISTVIEW_DIVIDER)?
        {
            unsafe {
                list.set_divider(Some(Arc::new(Mutex::new(divider))))?;
            }
        }
        list.state().overscroll_header =
            native_system_resources::styled_drawable(&attributes, r::LISTVIEW_OVERSCROLLHEADER)?
                .map(|drawable| Arc::new(Mutex::new(drawable)));
        list.state().overscroll_footer =
            native_system_resources::styled_drawable(&attributes, r::LISTVIEW_OVERSCROLLFOOTER)?
                .map(|drawable| Arc::new(Mutex::new(drawable)));
        let (_, divider_height) = attributes.original_text_value(r::LISTVIEW_DIVIDERHEIGHT)?;
        if divider_height[0] != 0 || divider_height[1] == 1 {
            let height = attributes.get_dimension_pixel_size(r::LISTVIEW_DIVIDERHEIGHT, 0)?;
            if height != 0 {
                list.state().divider_height = height;
                list.base.view().request_layout()?;
                list.base.view().invalidate()?;
            }
        }
        list.state().header_dividers =
            attributes.get_boolean_classified(r::LISTVIEW_HEADERDIVIDERSENABLED, true)?;
        list.state().footer_dividers =
            attributes.get_boolean_classified(r::LISTVIEW_FOOTERDIVIDERSENABLED, true)?;
        attributes.recycle_classified()?;
        unsafe { list.initialize_fast_scroll()? };
        Ok(list)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn same(&self) -> Result<Arc<Self>> {
        self.same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn child(&self, index: i32) -> Result<Option<ViewReference>> {
        self.base.group().with_child_at_rooted(index as usize, |_, source| Ok(source.cloned()))
    }

    fn required_child(&self, index: i32) -> Result<ViewReference> {
        self.child(index)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn child_bounds(&self, index: i32) -> Result<[i32; 4]> {
        self.base.group().with_child_at(index as usize, |child| {
            let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(child.inherited_view().bounds())
        })
    }

    fn set_cache_color_hint(&self, color: i32) -> Result<()> {
        let mut state = self.state();
        state.cache_color_opaque = color as u32 >> 24 == 255;
        if state.cache_color_opaque {
            if state.divider_paint.is_none() { state.divider_paint = Some(crate::native_graphics_paint::Paint::new(1)?); }
            state.divider_paint.as_mut().expect("opaque divider Paint").set_color(color as u32);
        }
        if state.cache_color_hint == color {
            return Ok(());
        }
        state.cache_color_hint = color;
        drop(state);
        let group = self.base.group();
        for index in 0..group.child_count() {
            group.with_child_at(index, |child| {
                child
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .inherited_view()
                    .set_drawing_cache_background_color(color);
                Ok(())
            })?;
        }
        self.binding.recycler().set_cache_color_hint(color)
    }

    unsafe fn set_divider(&self, divider: Option<DrawableReference>) -> Result<()> {
        let height = match &divider {
            Some(divider) => unsafe { with_drawable(divider, |drawable| drawable.intrinsic_height())? },
            None => 0,
        };
        let previous = {
            let mut state = self.state();
            state.divider_height = height;
            std::mem::replace(&mut state.divider, divider.clone())
        };
        let opaque = match &divider {
            Some(divider) => unsafe { with_drawable(divider, |drawable| drawable.opacity())? == -1 },
            None => true,
        };
        self.state().divider_is_opaque = opaque;
        let _retired = previous;
        self.base.view().request_layout()?;
        self.base.view().invalidate()
    }

    fn set_divider_height(&self, height: i32) -> Result<()> {
        self.state().divider_height = height;
        self.base.view().request_layout()?;
        self.base.view().invalidate()
    }

    fn set_dividers_enabled(&self, footer: bool, enabled: bool) -> Result<()> {
        {
            let mut state = self.state();
            if footer { state.footer_dividers = enabled; } else { state.header_dividers = enabled; }
        }
        self.base.view().invalidate()
    }

    fn set_overscroll_drawable(&self, footer: bool, drawable: Option<DrawableReference>) -> Result<()> {
        let _retired = {
            let mut state = self.state();
            let current = if footer { &mut state.overscroll_footer } else { &mut state.overscroll_header };
            std::mem::replace(current, drawable)
        };
        if footer || self.base.view().scroll()[1] < 0 {
            self.base.view().invalidate()?;
        }
        Ok(())
    }

    fn set_items_can_focus(&self, items_can_focus: bool) -> Result<()> {
        self.state().items_can_focus = items_can_focus;
        if !items_can_focus {
            self.base.group().set_descendant_focusability(0x60000)?;
        }
        Ok(())
    }

    fn set_stack_from_bottom(&self, stack: bool) -> Result<()> {
        let changed = std::mem::replace(&mut self.state().stack_from_bottom, stack) != stack;
        if changed && self.base.group().child_count() != 0 {
            self.binding.reset_list(self)?;
            let view = self.base.view();
            view.request_layout()?;
            view.invalidate()?;
        }
        Ok(())
    }

    unsafe fn set_selector(&self, selector: Option<DrawableReference>) -> Result<()> {
        let old = self.state().selector.clone();
        if let Some(old) = old {
            unsafe {
                with_drawable(&old, |drawable| {
                    drawable.set_callback(None);
                    Ok(())
                })?;
                self.base.view().unschedule_drawable_all(&old)?;
            }
        }
        let previous = std::mem::replace(&mut self.state().selector, selector.clone());
        drop(previous);
        // AOSP assigns the new reference before reading its padding.
        let selector = selector.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut padding = Insets::default();
        unsafe {
            with_drawable(&selector, |drawable| drawable.get_padding(&mut padding))?;
        }
        self.state().selector_padding = [padding.left, padding.top, padding.right, padding.bottom];
        let callback: Arc<dyn BackgroundDrawableCallback> = self.base.view().clone();
        unsafe {
            with_drawable(&selector, |drawable| {
                drawable.set_callback(Some(callback));
                Ok(())
            })?;
        }
        unsafe { self.update_selector_state() }
    }

    fn touch_mode_draws_in_pressed_state(&self) -> bool {
        let in_pressed_mode = matches!(
            self.state().touch_mode,
            TOUCH_MODE_TAP | TOUCH_MODE_DONE_WAITING
        );
        in_pressed_mode || self.dropdown_draws_pressed()
    }

    fn should_show_selector(&self) -> Result<bool> {
        if self.state().class.dropdown().is_some() && self.base.view().is_hovered() {
            return Ok(true);
        }
        self.should_show_base_selector()
    }

    fn should_show_base_selector(&self) -> Result<bool> {
        Ok((self.is_focused()? && !self.is_in_touch_mode()?)
            || (self.touch_mode_draws_in_pressed_state() && self.base.view().is_pressed()))
    }

    fn selector_drawable_state(&self) -> Result<Option<crate::native_state_set::DrawableState>> {
        if self.state().selector_child_enabled {
            return self.base.view().drawable_state();
        }
        // Extra space requests a writable copy instead of changing View's shared state array.
        let state = self.on_create_drawable_state(1, None)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut cells = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(index) = cells.iter().rposition(|&value| value == r::STATE_ENABLED) {
                cells.copy_within(index + 1.., index);
            }
        }
        Ok(Some(state))
    }

    unsafe fn update_selector_state(&self) -> Result<()> {
        let Some(selector) = self.state().selector.clone() else {
            return Ok(());
        };
        let stateful = unsafe { with_drawable(&selector, |drawable| drawable.is_stateful())? };
        if stateful {
            let show = self.should_show_selector()?;
            let state = if show {
                self.selector_drawable_state()?
            } else {
                Some(crate::native_state_set::nothing())
            };
            let changed =
                unsafe { with_drawable(&selector, |drawable| drawable.set_state(state))? };
            if show && changed {
                unsafe { self.invalidate_drawable(crate::native_view::drawable_handle(&selector))? };
            }
        }
        Ok(())
    }

    unsafe fn on_touch_mode_changed(&self, in_touch_mode: bool) -> Result<()> {
        if !in_touch_mode {
            if matches!(self.state().touch_mode, TOUCH_MODE_OVERSCROLL | TOUCH_MODE_OVERFLING) {
                self.cancel_fling()?;
                unsafe { self.set_overscroll(0)? };
                self.release_edges();
            }
            return Ok(());
        }
        self.hide_selector()?;
        if self.base.view().height() > 0 && self.base.group().child_count() > 0 {
            unsafe {
                self.layout_children()?;
            }
        }
        unsafe { self.update_selector_state() }
    }

    fn hide_selector(&self) -> Result<()> {
        let (selected, next) = {
            let base = self.base.state();
            (base.selected_position, base.next_selected_position)
        };
        if selected != INVALID_POSITION {
            {
                let mut state = self.state();
                if state.layout_mode != LayoutMode::Specific {
                    state.resurrect_to_position = selected;
                }
                if next >= 0 && next != selected {
                    state.resurrect_to_position = next;
                }
            }
            self.base
                .set_selected_position_int(self, INVALID_POSITION)?;
            self.base
                .set_next_selected_position_int(self, INVALID_POSITION)?;
            self.state().selected_top = 0;
        }
        Ok(())
    }
}

struct TouchModeListener(Weak<ListView>);

impl OnTouchModeChangeListener for TouchModeListener {
    fn capture_callback(&self) -> Result<Option<CallbackSource>> {
        // The registration points inward. An active observer snapshot keeps
        // the same live ListView through reentrant callbacks and return.
        self.0.upgrade().map(|list| list.observer_callback_source()).transpose()
    }

    unsafe fn on_touch_mode_changed(&self, in_touch_mode: bool) -> Result<()> {
        if let Some(owner) = self.0.upgrade() {
            unsafe {
                owner.on_touch_mode_changed(in_touch_mode)?;
            }
        }
        Ok(())
    }
}

impl ListView {
    fn observer_callback_source(&self) -> Result<CallbackSource> {
        Ok(self.base.view().reference()?.callback_source())
    }
}

impl AdapterViewOwner for ListView {
    type Adapter = dyn ListAdapter;

    fn adapter_view(&self) -> &AdapterView {
        &self.base
    }

    fn adapter(&self) -> Result<Option<Arc<dyn ListAdapter>>> {
        Ok(self.binding.adapter())
    }

    fn set_adapter(&self, adapter: Option<Arc<dyn ListAdapter>>) -> Result<()> {
        self.binding.set_adapter(&self.same()?, adapter)
    }

    fn selected_view(&self) -> Result<Option<ViewReference>> {
        let (count, position, first) = {
            let state = self.base.state();
            (
                state.item_count,
                state.selected_position,
                state.first_position,
            )
        };
        if count > 0 && position >= 0 {
            self.child(position.wrapping_sub(first))
        } else {
            Ok(None)
        }
    }

    fn set_selection(&self, position: i32) -> Result<()> {
        self.set_selection_from_top(position, 0)
    }

    fn is_in_filter_mode(&self) -> bool {
        self.has_text_filter()
    }

    fn look_for_selectable_position(&self, position: i32, look_down: bool) -> Result<i32> {
        self.binding
            .look_for_selectable_position(self, position, look_down)
    }

    fn on_adapter_data_changed(&self) -> Result<()> {
        self.state().report_children_to_content_capture = true;
        self.invalidate_fast_scroll_sections();
        Ok(())
    }
}

impl RecycleOwner for ListView {
    fn adapter_has_stable_ids(&self) -> bool {
        self.binding.adapter_has_stable_ids()
    }
    fn cache_color_hint(&self) -> i32 {
        self.state().cache_color_hint
    }

    fn set_list_item_accessibility_delegate(&self, child: &ViewReference) -> Result<()> {
        let context = self
            .base
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The row and its list have already been admitted to the same owner.
        if !unsafe { context.accessibility_enabled()? } {
            return Ok(());
        }
        let delegate = self
            .state()
            .item_accessibility_delegate
            .get_or_insert_with(|| {
                AccessibilityDelegate::new_list_item(self.base.view())
            })
            .clone();
        if !child.has_accessibility_delegate() {
            child.set_platform_accessibility_delegate(delegate)?;
        }
        Ok(())
    }

    fn report_active_views_to_content_capture_if_needed(&self, child_count: usize) -> Result<()> {
        let pending = self.state().report_children_to_content_capture;
        if child_count != 0 && pending {
            let enabled = native_device_config_read::get_boolean(
                "content_capture",
                "report_list_view_children",
                false,
            )
            .map_err(native_device_config_read::AppError::into_callback_failure)?;
            if enabled {
                self.base.view().notify_content_capture_appearance(true)?;
            }
            self.state().report_children_to_content_capture = false;
        }
        Ok(())
    }
}

impl ListViewOwner for ListView {
    fn reset_abs_list_after_children_removed(&self) -> Result<()> {
        {
            let mut base = self.base.state();
            base.first_position = 0;
            base.data_changed = false;
            base.need_sync = false;
            base.clear_old_selection();
        }
        let retired = {
            let mut state = self.state();
            state.position_scroll_after_layout = None;
            state.pending_sync.take()
        };
        drop(retired);
        self.base.set_selected_position_int(self, INVALID_POSITION)?;
        self.base.set_next_selected_position_int(self, INVALID_POSITION)?;
        {
            let mut state = self.state();
            state.selected_top = 0;
            state.selector_position = INVALID_POSITION;
            state.selector_bounds = [0; 4];
        }
        self.base.view().invalidate()?;
        self.state().layout_mode = LayoutMode::Normal;
        Ok(())
    }

    fn stack_from_bottom(&self) -> bool {
        self.state().stack_from_bottom
    }

    fn on_list_adapter_replaced(&self) {
        self.retire_fast_scroll_sections();
    }
}

#[allow(private_interfaces, reason = "Accessibility events stay in Framework")]
impl ViewObject for ListView {
    unsafe fn initialize_accessibility_node(
        &self, node: &mut crate::native_accessibility_node_info::AccessibilityNode,
    ) -> Result<()> {
        use crate::native_accessibility_node_info::{AccessibilityNode, CollectionInfo};
        unsafe { self.base.initialize_accessibility_node(self, node)?; }
        if self.base.view().is_enabled() {
            node.add_vertical_scroll_actions(self.can_scroll_up()?, self.can_scroll_down()?);
        }
        node.set_property(AccessibilityNode::CLICKABLE, false);
        node.standard_actions &= !16;
        let selection_mode = match self.binding.choices().mode {
            1 => 1,
            2 | 3 => 2,
            _ => 0,
        };
        node.collection = Some(CollectionInfo { rows: -1, columns: -1, hierarchical: false, selection_mode });
        if self.base.count() > 0 { node.standard_actions |= AccessibilityNode::SCROLL_TO_POSITION; }
        Ok(())
    }
    unsafe fn perform_accessibility_action_internal(&self, action: i32,
        arguments: Option<&crate::native_bundle_object::BundleReference>,
    ) -> Result<bool> {
        unsafe { self.perform_list_accessibility_action(action, arguments) }
    }
    unsafe fn initialize_accessibility_event(
        &self, event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<()> {
        unsafe { self.base.initialize_accessibility_event(self, event) }
    }

    unsafe fn dispatch_populate_accessibility_event(
        &self, event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<bool> {
        unsafe { self.base.dispatch_populate_accessibility_event(self, event) }
    }

    unsafe fn augment_accessibility_event(
        &self, child: &ViewReference, event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<bool> {
        unsafe { self.base.augment_accessibility_event(self, child, event) }
    }
    unsafe fn show_context_menu_for_child(&self, child: Option<&ViewReference>, point: Option<[f32; 2]>) -> Result<bool> {
        unsafe { self.show_row_context_menu(child, point) }
    }

    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.ListView")
    }
    fn solid_color(&self) -> u32 {
        self.state().cache_color_hint as u32
    }

    unsafe fn vertical_fading_edge_strengths(&self) -> Result<[f32; 2]> {
        let [mut top, mut bottom] = unsafe { crate::native_view::default_vertical_fading_edge_strengths(self)? };
        let count = self.base.group().child_count() as i32;
        if count == 0 { return Ok([top, bottom]); }
        let (first, total) = {
            let state = self.base.state();
            (state.first_position, state.item_count)
        };
        let view = self.base.view();
        let length = view.vertical_fading_edge_length() as f32;
        let [_, padding_top, _, padding_bottom] = view.padding();
        if first > 0 {
            top = 1.0;
        } else {
            let child_top = self.child_bounds(0)?[1];
            if child_top < padding_top { top = padding_top.wrapping_sub(child_top) as f32 / length; }
        }
        if first.wrapping_add(count) < total {
            bottom = 1.0;
        } else {
            let edge = view.height().wrapping_sub(padding_bottom);
            let child_bottom = self.child_bounds(count - 1)?[3];
            if child_bottom > edge { bottom = child_bottom.wrapping_sub(edge) as f32 / length; }
        }
        Ok([top, bottom])
    }

    unsafe fn on_generic_motion_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool> {
        use crate::native_view::generic_motion::{ACTION_BUTTON_PRESS, ACTION_SCROLL};
        match event.action() {
            ACTION_SCROLL => unsafe { self.scroll_wheel(event) },
            ACTION_BUTTON_PRESS => {
                unsafe { self.on_list_button_press(event)?; }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
    unsafe fn on_start_nested_scroll(&self, _child: &ViewReference, _target: &ViewReference,
        axes: i32) -> Result<bool> {
        Ok(axes & crate::native_view::SCROLL_AXIS_VERTICAL != 0)
    }

    unsafe fn on_nested_scroll_accepted(&self, _child: &ViewReference, _target: &ViewReference,
        axes: i32) -> Result<()> {
        self.base.group().set_nested_scroll_axes(axes);
        unsafe { self.base.view().start_nested_scroll(crate::native_view::SCROLL_AXIS_VERTICAL)? };
        Ok(())
    }

    unsafe fn on_nested_scroll(&self, _target: &ViewReference, _consumed: [i32; 2],
        [_, dy]: [i32; 2]) -> Result<()> {
        let row = self.child((self.base.group().child_count() / 2) as i32)?;
        let old_top = row.as_ref().map_or(0, |row| row.view().bounds()[1]);
        let movement = dy.wrapping_neg();
        if row.is_none() || unsafe { self.track_motion_scroll(movement, movement)? } {
            let consumed = row.as_ref().map_or(0, |row| row.view().bounds()[1].wrapping_sub(old_top));
            unsafe { self.base.view().dispatch_nested_scroll([0, consumed], [0, dy.wrapping_sub(consumed)], None)? };
        }
        Ok(())
    }

    unsafe fn on_nested_fling(&self, _target: &ViewReference, velocity: [f32; 2], consumed: bool)
        -> Result<bool> {
        if !consumed && self.base.group().child_count() != 0
            && self.can_scroll_list(velocity[1] as i32)? && velocity[1].abs() > self.minimum_velocity as f32 {
            self.report_scroll_state(scroll_listener::FLING)?;
            self.ensure_fling()?;
            if !unsafe { self.base.view().dispatch_nested_pre_fling([0.0, velocity[1]])? } {
                unsafe { self.start_fling(velocity[1] as i32)? };
            }
            return Ok(true);
        }
        unsafe { self.base.view().dispatch_nested_fling(velocity, consumed) }
    }

    fn list_view_superclass(&self) -> Option<&ListView> {
        Some(self)
    }

    fn request_layout_override(&self, view: &View) -> Result<()> {
        let blocked = {
            let state = self.base.state();
            state.block_layout_requests || state.in_layout
        };
        if blocked { return Ok(()); }
        view.request_layout_super()
    }

    fn inherited_view(&self) -> Arc<View> {
        self.base.view().clone()
    }

    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        Some(self.base.group().clone())
    }

    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
        Some(self)
    }

    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(self.state().class.name())
    }

    fn has_window_focus(&self) -> Result<bool> {
        if self.hijacks_focus() { Ok(true) } else { self.base.view().has_window_focus() }
    }

    fn has_focus(&self) -> bool {
        self.hijacks_focus() || self.base.view().is_focused() || self.base.group().has_focused_child()
    }

    fn is_focused(&self) -> Result<bool> {
        Ok(self.hijacks_focus() || self.base.view().is_focused())
    }

    fn is_in_touch_mode(&self) -> Result<bool> {
        if self.state().class.dropdown().is_some_and(|dropdown| dropdown.hijack_focus && dropdown.selection_hidden) {
            Ok(true)
        } else { self.base.view().is_in_touch_mode() }
    }

    unsafe fn on_focus_changed(&self, focused: bool, direction: i32,
        previous: Option<&Arc<Mutex<crate::native_rect::Rect>>>) -> Result<()> {
        unsafe { self.list_focus_changed(focused, direction, previous) }
    }

    fn on_finish_inflate(&self) -> Result<()> {
        let count = self.base.group().child_count() as i32;
        if count > 0 {
            let owner = self.same()?;
            for index in 0..count {
                let row = self.child(index)?;
                self.binding
                    .add_header_view(&owner, row.as_ref(), None, true)?;
            }
            // The original virtual RemoveAllViews still resolves to AdapterView.
            return Err(DirectChildMutation::RemoveAll.failure());
        }
        Ok(())
    }

    fn on_set_alpha(&self, _alpha: i32) -> Result<bool> {
        Ok(false)
    }

    fn is_opaque(&self) -> Result<bool> {
        self.is_list_opaque()
    }

    unsafe fn dispatch_draw_in_read(
        &self,
        canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe { self.dispatch_list_draw(canvas, read) }
    }

    unsafe fn draw_super_in_read(
        &self,
        canvas: &crate::native_view::DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe {
            self.base.view().draw_super(self, canvas, read)?;
            self.draw_edge_effects(canvas)
        }
    }

    unsafe fn on_touch_event_super(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool> {
        self.cancel_resolve_hover(None)?;
        unsafe { self.on_list_touch(event) }
    }

    unsafe fn on_hover_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool> {
        if self.state().class.dropdown().is_none() {
            return unsafe { self.base.view().on_hover_event_super(self, event) };
        }
        unsafe { self.on_dropdown_hover(event) }
    }

    unsafe fn on_intercept_hover_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool> {
        unsafe {
            self.hover_fast_scroll(event)?;
            self.base.view().intercept_hover_super(self, event)
        }
    }

    unsafe fn resolve_pointer_icon_type(&self, source: &ViewReference,
        event: &crate::native_motion_event::MotionEvent) -> Result<Option<i32>> {
        if self.fast_scroll_has_pointer(event)? {
            return Ok(Some(1000)); // PointerIcon.TYPE_ARROW
        }
        unsafe { self.base.view().resolve_pointer_icon_type_super(self, source, event) }
    }

    unsafe fn drawable_state_changed(&self, source: Option<&ViewReadLoan<'_>>) -> Result<()> {
        if self.state().resolve_hover.is_none() {
            // Same default ViewGroup path with the original AbsListView selector.
            unsafe { self.base.group().drawable_state_changed_super(self, source)? };
            unsafe { self.update_selector_state()? };
        }
        Ok(())
    }

    unsafe fn on_intercept_touch_event_super(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool> {
        unsafe { self.intercept_list_touch(event) }
    }

    unsafe fn dispatch_key_event_super(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool> {
        if unsafe { self.base.group().dispatch_key_event_super(self, event)? } {
            return Ok(true);
        }
        if event.action() == 0 && self.base.group().has_focused_child() {
            unsafe { self.on_key_down(event.key_code(), event) }
        } else {
            Ok(false)
        }
    }

    unsafe fn on_key_down(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool> {
        let navigation = self.state().class.dropdown().and_then(|list| list.menu.clone());
        if let Some(navigation) = navigation {
            if unsafe { navigation.handle_key(self, code)? } {
                return Ok(true);
            }
        }
        unsafe { self.list_key(code, 1, event) }
    }

    unsafe fn on_key_up(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool> {
        unsafe { self.list_key(code, 1, event) }
    }

    unsafe fn on_key_multiple(&self, code: i32, count: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool> {
        unsafe { self.list_key(code, count, event) }
    }

    unsafe fn on_cancel_pending_input_events(&self) -> Result<()> {
        unsafe {
            self.base.view().cancel_pending_input_super()?;
            self.cancel_pending_press()?;
        }
        self.cancel_pending_key_long_press()
    }

    unsafe fn on_display_hint(&self, hint: i32) -> Result<()> {
        unsafe { self.filter_display_hint(hint) }
    }

    unsafe fn on_create_input_connection(&self, attributes: &Arc<crate::native_editor_info::EditorInfo>)
        -> Result<Option<Arc<dyn crate::native_input_binding::InputConnection>>> {
        self.create_filter_input_connection(attributes)
    }

    fn check_input_connection_proxy(&self, view: Option<&ViewReference>) -> Result<bool> {
        Ok(view.is_some_and(|view| self.is_filter_editor(view)))
    }

    unsafe fn dispatch_set_pressed(&self, _pressed: bool) -> Result<()> {
        Ok(())
    }

    unsafe fn focused_rectangle(&self, read: &ViewReadLoan<'_>) -> Result<[i32; 4]> {
        let Some(row) = self.selected_view()? else {
            return Ok(read.view().drawing_rect());
        };
        if !row.view().parent()?.and_then(|parent| parent.field_view())
            .is_some_and(|parent| Arc::ptr_eq(&parent, self.base.view())) {
            return Ok(read.view().drawing_rect());
        }
        let mut rect = row.with_read(|read| unsafe { row.allocation()?.focused_rectangle(read) })?;
        self.base.group().offset_descendant_rect_to_my_coords(row.view(), &mut rect)?;
        Ok(rect)
    }

    unsafe fn request_child_rectangle_on_screen(
        &self, child: &ViewReference, rect: &mut [i32; 4], _immediate: bool,
    ) -> Result<bool> {
        unsafe { self.reveal_row_rectangle(child, rect) }
    }

    unsafe fn dispatch_drawable_hotspot_changed(&self, _x: f32, _y: f32) -> Result<()> {
        Ok(())
    }

    unsafe fn on_window_focus_changed_in_read(&self, has_focus: bool, read: &ViewReadLoan<'_>) -> Result<()> {
        unsafe { self.base.view().on_window_focus_changed_super(self, has_focus, read)? };
        let touch = self.is_in_touch_mode()?;
        if !has_focus {
            unsafe { self.base.group().set_children_drawing_cache_enabled(false)? };
            if self.has_fling_runnable() {
                unsafe { self.finish_touch_scroll(true)? };
                self.stop_position_scroll()?;
                if self.base.view().scroll()[1] != 0 {
                    unsafe { self.set_overscroll(0)? };
                    self.top.finish();
                    self.bottom.finish();
                    self.base.view().invalidate()?;
                }
            }
            self.dismiss_filter_popup()?;
            if !touch {
                let position = self.base.state().selected_position;
                self.state().resurrect_to_position = position;
            }
        } else {
            if self.has_text_filter() && !self.is_filter_popup_hidden() {
                unsafe { self.show_filter_popup()? };
            }
            let last = self.state().last_window_touch_mode;
            if last.is_some_and(|previous| previous != touch) {
                if touch {
                    self.hide_selector()?;
                    self.state().layout_mode = LayoutMode::Normal;
                    unsafe { self.layout_children()? };
                } else {
                    unsafe { self.resurrect_selection()? };
                }
            }
        }
        self.state().last_window_touch_mode = Some(touch);
        Ok(())
    }

    unsafe fn compute_vertical_scroll_extent_super(&self) -> Result<i32> {
        self.vertical_scroll_extent()
    }

    unsafe fn compute_vertical_scroll_offset_super(&self) -> Result<i32> {
        self.vertical_scroll_offset()
    }

    unsafe fn compute_vertical_scroll_range_super(&self) -> Result<i32> {
        Ok(self.vertical_scroll_range())
    }

    unsafe fn set_scrollbar_geometry(&self, position: bool, value: i32) -> Result<()> {
        let view = self.base.view();
        let before = view.scrollbar_style_and_position();
        unsafe { view.set_scrollbar_geometry_super(position, value)? };
        if before != view.scrollbar_style_and_position() {
            unsafe { self.layout_fast_scroll()? };
        }
        Ok(())
    }

    unsafe fn on_rtl_properties_changed(&self, direction: i32) -> Result<()> {
        unsafe { self.fast_scroll_layout_direction_changed(direction) }
    }

    unsafe fn is_vertical_scrollbar_hidden(&self) -> Result<bool> {
        Ok(self.is_fast_scroll_enabled())
    }

    fn resolve_layout_params(&self) -> Result<()> {
        self.base.group().resolve_layout_params_super()
    }

    fn resolve_layout_params_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        self.base
            .group()
            .resolve_layout_params_super_in_read(Some(read))
    }

    fn has_transient_state(&self) -> bool {
        self.base.group().has_transient_state()
    }

    unsafe fn verify_drawable(&self, who: *const c_void) -> Result<bool> {
        let selector = self.state().selector.clone();
        let selected = selector.as_ref().is_some_and(|selector| {
            selector
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_native_handle()
                == who
        });
        Ok(selected || unsafe { self.base.view().verify_drawable(who) })
    }

    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<()> {
        if unsafe { self.verify_drawable(who)? } {
            unsafe {
                self.base.view().invalidate_verified_drawable(who)?;
            }
        }
        Ok(())
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        unsafe { self.measure_list(width, height) }
    }

    unsafe fn set_frame(&self, left: i32, top: i32, right: i32, bottom: i32) -> Result<bool> {
        let changed = unsafe { self.base.view().set_frame_super(self, left, top, right, bottom)? };
        if changed {
            unsafe { self.reposition_visible_filter_popup()? };
        }
        Ok(changed)
    }

    unsafe fn on_size_changed(&self, _width: i32, height: i32, _old_width: i32, _old_height: i32) -> Result<()> {
        unsafe { self.resized(height) }
    }

    unsafe fn on_internal_padding_set(&self, _padding: [i32; 4]) -> Result<()> {
        if self.base.view().is_layout_requested() {
            unsafe { self.handle_bounds_change()? };
        }
        Ok(())
    }

    unsafe fn on_layout(
        &self,
        changed: bool,
        _left: i32,
        top: i32,
        _right: i32,
        bottom: i32,
    ) -> Result<()> {
        unsafe {
            self.layout_list(changed, bottom.wrapping_sub(top))?;
            self.layout_fast_scroll()
        }
    }

    unsafe fn on_attached_to_window_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        unsafe {
            self.base.group().on_attached_to_window_super(self, read)?;
        }
        let source = self.base.view().reference()?;
        let observer = unsafe { self.base.view().get_view_tree_observer_super(&source)? };
        observer.add_on_touch_mode_change_listener(Some(self.touch_mode_listener.clone()))?;
        unsafe { self.attach_text_filter(&source)? };
        self.binding.attach_adapter_observer(&self.same()?)?;
        unsafe { self.attach_fast_scroll() }
    }

    unsafe fn on_detached_from_window_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        let focus = self.cancel_focus_selector(read);
        let adapter_view = self.base.on_detached_from_window();
        self.state().is_detaching = true;
        let hover = self.cancel_resolve_hover(Some(read));
        let scroll = self.cancel_dropdown_scroll_on_detach(read);
        let forwarded = if self.dropdown_draws_pressed() { unsafe { self.clear_forwarded_dropdown_press() } } else { Ok(()) };
        let input = unsafe { self.stop_list_input() };
        let cache = unsafe { self.detach_scrolling_cache() };
        let fast_scroll = unsafe { self.detach_fast_scroll() };
        let filter = unsafe { self.detach_text_filter(read) };
        let recycle = self.binding.recycler().clear(self.base.group());
        let touch_mode = (|| {
            let source = self.base.view().reference()?;
            let observer = unsafe { self.base.view().get_view_tree_observer_super(&source)? };
            observer.remove_on_touch_mode_change_listener(Some(&self.touch_mode_listener))
        })();
        let adapter = self.binding.detach_adapter_observer(self);
        self.state().is_detaching = false;
        focus.and(adapter_view).and(hover).and(scroll).and(forwarded).and(input).and(cache)
            .and(fast_scroll).and(filter).and(recycle).and(touch_mode).and(adapter)?;
        let expanded = matches!(self.state().class, ListClass::ExpandedMenu(_));
        if expanded { unsafe { self.base.group().set_children_drawing_cache_enabled(false)? }; }
        Ok(())
    }

    unsafe fn dispatch_save_instance_state(
        &self,
        container: Option<&HierarchyState>,
    ) -> Result<()> {
        unsafe { self.base.dispatch_save_instance_state(self, container) }
    }

    unsafe fn dispatch_restore_instance_state(
        &self,
        container: Option<&HierarchyState>,
    ) -> Result<()> {
        unsafe { self.base.dispatch_restore_instance_state(self, container) }
    }

    unsafe fn on_save_instance_state(
        &self,
    ) -> Result<Option<crate::native_abs_saved_state::SavedStateLease>> {
        unsafe { self.save_list_state() }
    }

    unsafe fn on_restore_instance_state(
        &self,
        state: Option<&crate::native_abs_saved_state::SavedStateLease>,
    ) -> Result<()> {
        unsafe { self.restore_list_state(state) }
    }
}

impl ViewGroupLayout for ListView {
    fn check_add_view(&self, _group: &ViewGroup) -> Result<()> {
        Err(DirectChildMutation::AddAtWithLayoutParams.failure())
    }

    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>> {
        Ok(Some(Arc::new(ListLayoutParams::new(
            MATCH_PARENT,
            WRAP_CONTENT,
        ))))
    }

    fn on_view_removed(
        &self,
        _child: &Arc<dyn ViewObject>,
        _parent: Option<&ViewReference>,
        _child_source: Option<&ViewReference>,
    ) -> Result<()> {
        Ok(())
    }

    unsafe fn generate_layout_params(
        &self,
        parser: &mut XmlResourceParser,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        let context = self
            .base
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(unsafe {
            ListLayoutParams::new_xml(context.as_ref(), parser)?
        }))
    }

    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool> {
        Ok(params.list_layout().is_some())
    }

    fn copy_layout_params(
        &self,
        params: &Arc<dyn LayoutParamsObject>,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(ListLayoutParams::copy_of(
            &ViewLayoutParamsReference::Group(params.clone()),
        )))
    }
}

unsafe fn styled(
    context: &dyn ViewContext,
    parser: Option<&mut XmlResourceParser>,
    attributes: &[u32],
    style: [u32; 2],
) -> Result<ThemedTypedArray> {
    let theme =
        unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match parser {
        Some(parser) => {
            theme.obtain_styled_attributes_xml_classified(parser, attributes, style[0], style[1])
        }
        None => theme.obtain_styled_attributes_null_classified(attributes, style[0], style[1]),
    }
}
