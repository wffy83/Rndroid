// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Safe APP access to the Framework ListView.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::adapter::{self, Item, ItemArgument, ItemValue, ReclaimedView, RecyclerListener};
use crate::{ConstructorContext, View, ViewObjectResult, ViewResult};
pub use crate::action_mode::ActionMode;
pub use native_sparse_boolean_array_client::SparseBooleanArray;
use crate::action_mode::{abi as action_abi, callback_declaration};
use crate::menu::{Menu, MenuItem};
use native_application_abi::{Reference, SharedReference};
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

use crate::{ScopedViewResult, ViewObjectResult as CallbackView};
#[path = "scroll_listener_abi.rs"]
mod scroll_listener_abi;

/// The original AbsListView scroll states.
pub const SCROLL_STATE_IDLE: i32 = 0;
/// The user is actively scrolling the list with touch input.
pub const SCROLL_STATE_TOUCH_SCROLL: i32 = 1;
/// The list is scrolling under its fling animation.
pub const SCROLL_STATE_FLING: i32 = 2;

/// Do not follow new items automatically.
pub const TRANSCRIPT_MODE_DISABLED: i32 = 0;
/// Follow new items when already at the end of the list.
pub const TRANSCRIPT_MODE_NORMAL: i32 = 1;
/// Always follow new items at the end of the list.
pub const TRANSCRIPT_MODE_ALWAYS_SCROLL: i32 = 2;

/// Receives the original list scroll callbacks on its installing Looper.
pub trait OnScrollAction: 'static {
    /// Reports the first visible position, visible row count, and adapter count.
    fn on_scroll(
        &self,
        list: &ScopedViewResult<'_>,
        first: i32,
        visible: i32,
        total: i32,
    ) -> Result<(), CallbackFailure>;
    /// Reports the original Android scroll state transition.
    fn on_scroll_state_changed(
        &self,
        list: &ScopedViewResult<'_>,
        state: i32,
    ) -> Result<(), CallbackFailure>;
}

/// The original Android modal-choice callback, on the ListView's Looper.
pub trait MultiChoiceModeListener: 'static {
    /// Populates the contextual menu and accepts or rejects the new mode.
    fn on_create(&self, mode: &ActionMode, menu: &Menu) -> Result<bool, CallbackFailure>;
    /// Updates the menu before presentation and reports whether it changed.
    fn on_prepare(&self, mode: &ActionMode, menu: &Menu) -> Result<bool, CallbackFailure>;
    /// Handles the selected action item, if this listener owns it.
    fn on_action_item_clicked(&self, mode: &ActionMode, item: &MenuItem) -> Result<bool, CallbackFailure>;
    /// Releases mode-specific state before the list clears its selection.
    fn on_destroy(&self, mode: &ActionMode) -> Result<(), CallbackFailure>;
    /// Reports the checked state and original adapter row identity.
    /// Reentrant adapter code can finish the mode before the notification.
    fn on_item_checked_state_changed(&self, mode: Option<&ActionMode>, position: i32, id: i64, checked: bool)
        -> Result<(), CallbackFailure>;
}

/// An owned, Looper-local ListView with the original View and Context retained.
pub struct ListView(ViewResult);

impl TryFrom<ViewResult> for ListView {
    type Error = CallbackFailure;

    fn try_from(view: ViewResult) -> Result<Self, CallbackFailure> {
        let list = Self(view);
        list.header_views_count()?;
        Ok(list)
    }
}

#[repr(u32)]
enum DrawableRole {
    Divider = 0,
    OverscrollHeader = 1,
    OverscrollFooter = 2,
    Selector = 3,
}

#[repr(u8)]
enum DisplayFlag {
    SmoothScrollbar = 0,
    DrawSelectorOnTop = 1,
    StackFromBottom = 2,
}

#[repr(u8)]
enum Edge {
    Top = 0,
    Bottom = 1,
    Both = 2,
}

/// A retained ListView that exposes just the fast-scroll requests Android permits on worker threads.
#[derive(Clone)]
pub struct FastScrollControl(SharedReference);

impl FastScrollControl {
    /// Sets fast-scroll availability, posting to the View queue when called from another thread.
    pub fn set_fast_scroll_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        set_fast_scroll(self.0.as_reference(), false, enabled)
    }

    /// Keeps fast scrolling visible, applying the change on the View's owner thread.
    pub fn set_fast_scroll_always_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        set_fast_scroll(self.0.as_reference(), true, visible)
    }
}

impl ListView {
    /// Installs or clears the original modal-choice callback on this Looper.
    pub fn set_multi_choice_mode_listener<T: MultiChoiceModeListener>(&self, listener: Option<Rc<T>>)
        -> Result<(), CallbackFailure> {
        let listener = listener.map(|listener| callback_declaration(listener, invoke_multi_choice::<T>));
        check(unsafe { native_abs_list_view_sdk_set_multi_choice_mode_listener(self.view().as_reference(), listener.as_ref()) })
    }

    /// Installs a callback on this list's owning Looper when a row enters the scrap heap.
    pub fn set_recycler_listener<F>(&self, listener: F) -> Result<(), CallbackFailure>
    where F: Fn(&ScopedViewResult<'_>) -> Result<(), CallbackFailure> + 'static,
    {
        let listener = Rc::into_raw(Rc::new(listener));
        let declaration = RecyclerListener {
            instance: unsafe { Reference::from_raw_parts(listener.cast(), retain::<F>, release::<F>) },
            scrap: on_moved_to_scrap_heap::<F>,
        };
        check(unsafe { native_abs_list_view_sdk_set_recycler_listener(self.view().as_reference(), Some(&declaration)) })
    }

    /// Releases the installed scrap listener on the list's owning Looper.
    pub fn clear_recycler_listener(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_set_recycler_listener(self.view().as_reference(), None) })
    }

    /// Appends the reclaimable rows to the supplied list and removes visible children.
    pub fn reclaim_views(&self, views: &mut Vec<ViewResult>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_reclaim_views(self.view().as_reference(), ptr::from_mut(views).cast(), reclaim_row)
        })
    }

    /// Requests fresh binding and drawing while preserving the original sync anchor.
    pub fn invalidate_views(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_invalidate_views(self.view().as_reference()) })
    }

    /// Returns the mode for keeping the end of the list in view as data changes.
    pub fn transcript_mode(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe { native_abs_list_view_sdk_transcript_mode(self.view().as_reference(), None, output) })
    }

    /// Sets the mode for keeping the end of the list in view as data changes.
    pub fn set_transcript_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_transcript_mode(self.view().as_reference(), Some(&mode), ptr::null_mut()) })
    }

    /// Reports the selected row's enabled state used by the list selector.
    pub fn is_selected_child_view_enabled(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_selected_child_enabled(self.view().as_reference(), None, output)
        })
    }

    /// Sets the enabled state used when the selector next refreshes.
    pub fn set_selected_child_view_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_selected_child_enabled(
                self.view().as_reference(), Some(&enabled), ptr::null_mut(),
            )
        })
    }

    /// Reports whether software scrolling can cache row drawings.
    pub fn is_scrolling_cache_enabled(&self) -> Result<bool, CallbackFailure> {
        receive(|out| unsafe { native_abs_list_view_sdk_scrolling_cache(self.view().as_reference(), None, out) })
    }

    /// Enables or disables the software row cache for scrolling.
    pub fn set_scrolling_cache_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_scrolling_cache(self.view().as_reference(), Some(&enabled), ptr::null_mut()) })
    }

    /// Returns the ARGB background hint used when drawing cached rows.
    pub fn cache_color_hint(&self) -> Result<u32, CallbackFailure> {
        receive(|out| unsafe { native_abs_list_view_sdk_cache_color_hint(self.view().as_reference(), None, out) })
    }

    /// Updates the cache hint for visible and recycled rows. Zero clears the hint.
    pub fn set_cache_color_hint(&self, color: u32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_cache_color_hint(self.view().as_reference(), Some(&color), ptr::null_mut()) })
    }

    /// Retains the same list for worker-thread fast-scroll requests.
    pub fn fast_scroll_control(&self) -> FastScrollControl {
        // The list admits the original View posting operation from any thread.
        FastScrollControl(unsafe {
            SharedReference::from_owned(self.view().as_reference().clone())
        })
    }

    /// Shows the fast scrollbar when the list contains enough rows.
    pub fn set_fast_scroll_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        set_fast_scroll(self.view().as_reference(), false, enabled)
    }

    /// Reports whether the fast scrollbar is currently available.
    pub fn is_fast_scroll_enabled(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_fast_scroll_enabled(self.view().as_reference(), false, output)
        })
    }

    /// Keeps the fast scrollbar visible and enables it if necessary.
    pub fn set_fast_scroll_always_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        set_fast_scroll(self.view().as_reference(), true, visible)
    }

    /// Reports whether the fast scrollbar stays visible between gestures.
    pub fn is_fast_scroll_always_visible(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_fast_scroll_enabled(self.view().as_reference(), true, output)
        })
    }

    /// Applies a fast-scroll style resource in this View's theme.
    pub fn set_fast_scroll_style(&self, style: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_set_fast_scroll_style(self.view().as_reference(), style)
        })
    }

    /// Sets the original scaling factor for touch fling release velocity.
    pub fn set_velocity_scale(&self, scale: f32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_set_velocity_scale(self.view().as_reference(), scale)
        })
    }

    /// Returns the adapter position of the first visible row.
    pub fn first_visible_position(&self) -> Result<i32, CallbackFailure> {
        self.visible_position(false)
    }

    /// Returns the adapter position of the last visible row.
    pub fn last_visible_position(&self) -> Result<i32, CallbackFailure> {
        self.visible_position(true)
    }

    fn visible_position(&self, last: bool) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        check(unsafe {
            native_abs_list_view_sdk_visible_position(self.view().as_reference(), last, &mut output)
        })?;
        Ok(output)
    }
    /// Installs a scroll listener or clears the current listener on this View's Looper.
    pub fn set_on_scroll_action<T: OnScrollAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.map(|listener| scroll_listener_abi::ScrollListener {
            instance: unsafe {
                Reference::from_raw_parts(Rc::into_raw(listener).cast(), retain::<T>, release::<T>)
            },
            scroll: on_scroll::<T>,
            state: on_scroll_state_changed::<T>,
        });
        check(unsafe {
            native_abs_list_view_sdk_set_on_scroll_listener(
                self.view().as_reference(),
                listener.as_ref().map_or(ptr::null(), ptr::from_ref),
            )
        })
    }
    /// Constructs a ListView with the Context's default list style.
    pub fn new(context: &ConstructorContext) -> Result<Self, CallbackFailure> {
        Self::construct(context, None, None, 0)
    }

    /// Constructs a ListView from optional XML attributes and the default list style.
    pub fn from_attributes(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, attributes, None, 0)
    }

    /// Constructs a ListView with an explicit theme style attribute.
    pub fn with_style_attribute(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style_attribute: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::with_style(context, attributes, style_attribute, 0)
    }

    /// Constructs a ListView with explicit theme attribute and fallback style resource.
    pub fn with_style(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style_attribute: u32,
        style_resource: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, attributes, Some(style_attribute), style_resource)
    }

    fn construct(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style_attribute: Option<u32>,
        style_resource: u32,
    ) -> Result<Self, CallbackFailure> {
        let result = receive(|output| unsafe {
            native_list_view_sdk_new(
                context,
                attributes.map_or(ptr::null(), ptr::from_ref),
                style_attribute.is_none(),
                style_attribute.unwrap_or_default(),
                style_resource,
                output,
            )
        })?;
        // The provider transfers one owned result on success.
        Ok(Self(ViewResult::from_owned(result)))
    }

    /// Borrows the same View for inherited operations.
    pub fn view(&self) -> &View<'static> {
        self.0.view()
    }

    /// Transfers the original owned View result for admission to a container.
    pub fn into_view_result(self) -> ViewResult {
        self.0
    }

    /// Returns the adapter position at a local point, or INVALID_POSITION.
    pub fn point_to_position(&self, x: i32, y: i32) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_point_to_position(self.view().as_reference(), x, y, output)
        })
    }

    /// Returns the adapter row ID at a local point, or INVALID_ROW_ID.
    pub fn point_to_row_id(&self, x: i32, y: i32) -> Result<i64, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_point_to_row_id(self.view().as_reference(), x, y, output)
        })
    }

    /// Checks the scroll boundary in the given direction.
    pub fn can_scroll_list(&self, direction: i32) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_can_scroll_list(self.view().as_reference(), direction, output)
        })
    }

    /// Scrolls the existing rows by a pixel amount and binds newly visible rows.
    pub fn scroll_list_by(&self, y: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_scroll_list_by(self.view().as_reference(), y) })
    }

    /// Flings the list with a vertical content velocity in pixels per second.
    pub fn fling(&self, velocity_y: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_fling(self.view().as_reference(), velocity_y) })
    }

    /// Sets the friction on this list's original fling controller.
    pub fn set_friction(&self, friction: f32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_set_friction(self.view().as_reference(), friction) })
    }

    /// Animates a distance over the given milliseconds. Zero distance stops a fling.
    pub fn smooth_scroll_by(&self, distance: i32, duration: i32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_smooth_scroll_by(self.view().as_reference(), distance, duration)
        })
    }

    /// Animates until the given position is visible. A bound keeps that row on screen.
    pub fn smooth_scroll_to_position(&self, position: i32, bound: Option<i32>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_smooth_scroll_to(self.view().as_reference(), position, 0, bound.unwrap_or(-1), 0)
        })
    }

    /// Scrolls by rows from the partially visible edge in the requested direction.
    pub fn smooth_scroll_by_offset(&self, offset: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_smooth_scroll_to(self.view().as_reference(), offset, 3, 0, 0) })
    }

    /// Animates a position toward the specified offset below the top edge.
    pub fn smooth_scroll_to_position_from_top(&self, position: i32, offset: i32, duration: Option<i32>) -> Result<(), CallbackFailure> {
        let (operation, duration) = duration.map_or((1, 0), |duration| (2, duration));
        check(unsafe {
            native_abs_list_view_sdk_smooth_scroll_to(self.view().as_reference(), position, operation, offset, duration)
        })
    }

    /// Selects the requested position, or the next selectable row.
    pub fn set_selection(&self, position: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_view_sdk_set_selection(self.view().as_reference(), position) })
    }

    /// Selects after the header using Android's current header and adapter state.
    pub fn set_selection_after_header_view(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_view_sdk_set_selection_after_header_view(self.view().as_reference()) })
    }

    /// Returns the distance this list can scroll in response to one arrow event.
    pub fn max_scroll_amount(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe { native_list_view_sdk_max_scroll_amount(self.view().as_reference(), output) })
    }

    /// Enables original AbsListView type filtering for a Filterable adapter.
    pub fn set_text_filter_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_set_text_filter_enabled(self.view().as_reference(), enabled) })
    }

    /// Returns whether type filtering is enabled on this list.
    pub fn is_text_filter_enabled(&self) -> Result<bool, CallbackFailure> {
        self.text_filter_flag(true)
    }

    /// Returns whether the list currently has a text filter.
    pub fn has_text_filter(&self) -> Result<bool, CallbackFailure> {
        self.text_filter_flag(false)
    }

    fn text_filter_flag(&self, enabled: bool) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe { native_abs_list_view_sdk_text_filter_flag(self.view().as_reference(), enabled, &mut output) })?;
        Ok(output)
    }

    /// Sets the original typing editor and submits its current constraint.
    pub fn set_filter_text(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let (text, len) = text.map_or((ptr::null(), 0), |text| (text.as_ptr(), text.len()));
        check(unsafe { native_abs_list_view_sdk_set_filter_text(self.view().as_reference(), text, len) })
    }

    /// Returns the original editable CharSequence when type filtering is enabled.
    pub fn text_filter(&self) -> Result<Option<native_spannable_client::CharSequence>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_abs_list_view_sdk_text_filter(self.view().as_reference(), &mut present, output.as_mut_ptr()) })?;
        Ok(if present {
            Some(unsafe { native_spannable_client::CharSequence::from_reference(output.assume_init()) })
        } else {
            None
        })
    }

    /// Clears an active text filter and dismisses its typing window.
    pub fn clear_text_filter(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_clear_text_filter(self.view().as_reference()) })
    }

    /// Selects a row and requests its top relative to the padded viewport.
    pub fn set_selection_from_top(&self, position: i32, y: i32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_set_selection_from_top(self.view().as_reference(), position, y)
        })
    }

    /// Reads the selected adapter position, or INVALID_POSITION.
    pub fn selected_item_position(&self) -> Result<i32, CallbackFailure> {
        adapter::selected_position(self.view())
    }

    /// Returns the original adapter's selected item ID.
    pub fn selected_item_id(&self) -> Result<i64, CallbackFailure> {
        adapter::item_id(self.view(), true, 0)
    }

    /// Returns the same item selected by the ListView, when present.
    pub fn selected_item(&self) -> Result<Option<ItemValue>, CallbackFailure> {
        adapter::item(self.view(), true, 0)
    }

    /// Returns the selected row when it is currently attached to this list.
    pub fn selected_view(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        adapter::associated_view(self.view(), false)
    }

    /// Returns the original adapter's item at the requested position.
    pub fn item_at_position(&self, position: i32) -> Result<Option<ItemValue>, CallbackFailure> {
        adapter::item(self.view(), false, position)
    }

    /// Returns the original adapter's row ID for this position.
    pub fn item_id_at_position(&self, position: i32) -> Result<i64, CallbackFailure> {
        adapter::item_id(self.view(), false, position)
    }

    /// Returns the row count tracked by this AdapterView.
    pub fn count(&self) -> Result<i32, CallbackFailure> {
        adapter::count(self.view())
    }

    /// Finds the adapter position of a View in the original row hierarchy.
    pub fn position_for_view(&self, child: Option<&View<'_>>) -> Result<i32, CallbackFailure> {
        adapter::position_for_view(self.view(), child)
    }

    /// Associates the view shown when the original adapter provides no items.
    pub fn set_empty_view(&self, view: Option<&View<'_>>) -> Result<(), CallbackFailure> {
        adapter::set_empty_view(self.view(), view)
    }

    /// Returns the same associated empty view.
    pub fn empty_view(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        adapter::associated_view(self.view(), true)
    }

    /// Sets the original optional indicator Views, whose visibility updates after list layout.
    pub fn set_scroll_indicator_views(&self, up: Option<&View<'_>>, down: Option<&View<'_>>)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_list_view_sdk_set_scroll_indicators(
                list: *const Reference, up: Option<&Reference>, down: Option<&Reference>,
            ) -> *mut c_void;
        }
        check(unsafe {
            native_list_view_sdk_set_scroll_indicators(self.view().as_reference(),
                up.map(View::as_reference), down.map(View::as_reference))
        })
    }

    /// Adds a fixed row ahead of the adapter's content, with its original data and selection flag.
    pub fn add_header_view(
        &self,
        view: Option<&View<'_>>,
        data: Option<Item<'_>>,
        selectable: bool,
    ) -> Result<(), CallbackFailure> {
        self.add_fixed_view(view, data, selectable, false)
    }

    /// Adds a fixed row after the adapter's content, with its original data and selection flag.
    pub fn add_footer_view(
        &self,
        view: Option<&View<'_>>,
        data: Option<Item<'_>>,
        selectable: bool,
    ) -> Result<(), CallbackFailure> {
        self.add_fixed_view(view, data, selectable, true)
    }

    fn add_fixed_view(
        &self,
        view: Option<&View<'_>>,
        data: Option<Item<'_>>,
        selectable: bool,
        footer: bool,
    ) -> Result<(), CallbackFailure> {
        let data = Item::abi(data);
        check(unsafe {
            native_list_view_sdk_add_fixed_view(
                self.view().as_reference(),
                view.map(|view| view.as_reference()),
                &data,
                selectable,
                footer,
            )
        })
    }

    /// Removes the matching fixed header from the original list.
    pub fn remove_header_view(&self, view: Option<&View<'_>>) -> Result<bool, CallbackFailure> {
        self.remove_fixed_view(view, false)
    }

    /// Removes the matching fixed footer from the original list.
    pub fn remove_footer_view(&self, view: Option<&View<'_>>) -> Result<bool, CallbackFailure> {
        self.remove_fixed_view(view, true)
    }

    fn remove_fixed_view(
        &self,
        view: Option<&View<'_>>,
        footer: bool,
    ) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_list_view_sdk_remove_fixed_view(
                self.view().as_reference(),
                view.map(|view| view.as_reference()),
                footer,
                output,
            )
        })
    }

    /// Returns the original fixed header count.
    pub fn header_views_count(&self) -> Result<i32, CallbackFailure> {
        self.fixed_view_count(false)
    }

    /// Returns the original fixed footer count.
    pub fn footer_views_count(&self) -> Result<i32, CallbackFailure> {
        self.fixed_view_count(true)
    }

    fn fixed_view_count(&self, footer: bool) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_list_view_sdk_fixed_view_count(self.view().as_reference(), footer, output)
        })
    }

    /// Returns the selector's original Drawable, including its current identity.
    pub fn selector(&self) -> Result<Option<Drawable>, CallbackFailure> {
        self.drawable(DrawableRole::Selector)
    }

    /// Replaces the selector and installs its original ListView callback.
    /// A missing selector clears the old one before returning Android's null-pointer failure.
    pub fn set_selector(&self, selector: Option<&Drawable>) -> Result<(), CallbackFailure> {
        self.set_drawable(DrawableRole::Selector, selector)
    }

    /// Resolves the selection Drawable with this ListView's Context and theme.
    pub fn set_selector_resource(&self, resource: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_set_selector_resource(self.view().as_reference(), resource)
        })
    }

    /// Returns the left, top, right and bottom padding used during the last measure.
    pub fn list_padding(&self) -> Result<[i32; 4], CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_list_padding(self.view().as_reference(), output)
        })
    }

    /// Returns whether scrollbar geometry accounts for partially visible rows.
    pub fn is_smooth_scrollbar_enabled(&self) -> Result<bool, CallbackFailure> {
        self.display_flag(DisplayFlag::SmoothScrollbar)
    }

    /// Chooses item-based or smooth scrollbar geometry.
    pub fn set_smooth_scrollbar_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.set_display_flag(DisplayFlag::SmoothScrollbar, enabled)
    }

    /// Returns whether the selection Drawable is drawn after the rows.
    pub fn is_draw_selector_on_top(&self) -> Result<bool, CallbackFailure> {
        self.display_flag(DisplayFlag::DrawSelectorOnTop)
    }

    /// Sets whether the selection Drawable is drawn after the rows.
    pub fn set_draw_selector_on_top(&self, on_top: bool) -> Result<(), CallbackFailure> {
        self.set_display_flag(DisplayFlag::DrawSelectorOnTop, on_top)
    }

    /// Returns whether rows are anchored at the bottom of the list.
    pub fn is_stack_from_bottom(&self) -> Result<bool, CallbackFailure> {
        self.display_flag(DisplayFlag::StackFromBottom)
    }

    /// Changes the anchor edge and requests layout when visible rows must be reset.
    pub fn set_stack_from_bottom(&self, stack: bool) -> Result<(), CallbackFailure> {
        self.set_display_flag(DisplayFlag::StackFromBottom, stack)
    }

    fn display_flag(&self, flag: DisplayFlag) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_display_flag(self.view().as_reference(), flag as u8, None, output)
        })
    }

    fn set_display_flag(&self, flag: DisplayFlag, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_display_flag(self.view().as_reference(), flag as u8, Some(&enabled), ptr::null_mut())
        })
    }

    /// Sets the color of both overscroll effects, top before bottom.
    pub fn set_edge_effect_color(&self, color: u32) -> Result<(), CallbackFailure> {
        self.set_edge_color(Edge::Both, color)
    }

    /// Sets the original top overscroll effect color.
    pub fn set_top_edge_effect_color(&self, color: u32) -> Result<(), CallbackFailure> {
        self.set_edge_color(Edge::Top, color)
    }

    /// Sets the original bottom overscroll effect color.
    pub fn set_bottom_edge_effect_color(&self, color: u32) -> Result<(), CallbackFailure> {
        self.set_edge_color(Edge::Bottom, color)
    }

    /// Returns the original top overscroll effect color.
    pub fn top_edge_effect_color(&self) -> Result<u32, CallbackFailure> {
        self.edge_color(Edge::Top)
    }

    /// Returns the original bottom overscroll effect color.
    pub fn bottom_edge_effect_color(&self) -> Result<u32, CallbackFailure> {
        self.edge_color(Edge::Bottom)
    }

    fn edge_color(&self, edge: Edge) -> Result<u32, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_edge_color(self.view().as_reference(), edge as u8, None, output)
        })
    }

    fn set_edge_color(&self, edge: Edge, color: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_edge_color(self.view().as_reference(), edge as u8, Some(&color), ptr::null_mut())
        })
    }

    /// Returns the original Drawable used between list rows.
    pub fn divider(&self) -> Result<Option<Drawable>, CallbackFailure> {
        self.drawable(DrawableRole::Divider)
    }

    /// Replaces the divider and updates its height to the drawable's intrinsic height.
    pub fn set_divider(&self, divider: Option<&Drawable>) -> Result<(), CallbackFailure> {
        self.set_drawable(DrawableRole::Divider, divider)
    }

    /// Returns the height reserved between rows for the divider.
    pub fn divider_height(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_list_view_sdk_divider_height(self.view().as_reference(), output)
        })
    }

    /// Replaces the height reserved between rows for the divider.
    pub fn set_divider_height(&self, height: i32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_view_sdk_set_divider_height(self.view().as_reference(), height)
        })
    }

    /// Sets whether the original ListView draws dividers for its fixed headers.
    pub fn set_header_dividers_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_view_sdk_set_dividers_enabled(self.view().as_reference(), false, enabled)
        })
    }

    /// Sets whether the original ListView draws dividers for its fixed footers.
    pub fn set_footer_dividers_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_view_sdk_set_dividers_enabled(self.view().as_reference(), true, enabled)
        })
    }

    /// Returns whether fixed headers use dividers.
    pub fn are_header_dividers_enabled(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_list_view_sdk_dividers_enabled(self.view().as_reference(), false, output)
        })
    }

    /// Returns whether fixed footers use dividers.
    pub fn are_footer_dividers_enabled(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_list_view_sdk_dividers_enabled(self.view().as_reference(), true, output)
        })
    }

    /// Returns the original Drawable used above the list on overscroll.
    pub fn overscroll_header(&self) -> Result<Option<Drawable>, CallbackFailure> {
        self.drawable(DrawableRole::OverscrollHeader)
    }

    /// Sets or clears the original overscroll header drawable.
    pub fn set_overscroll_header(
        &self,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        self.set_drawable(DrawableRole::OverscrollHeader, drawable)
    }

    /// Returns the original Drawable used below the list.
    pub fn overscroll_footer(&self) -> Result<Option<Drawable>, CallbackFailure> {
        self.drawable(DrawableRole::OverscrollFooter)
    }

    /// Sets or clears the original overscroll footer drawable.
    pub fn set_overscroll_footer(
        &self,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        self.set_drawable(DrawableRole::OverscrollFooter, drawable)
    }

    fn drawable(&self, kind: DrawableRole) -> Result<Option<Drawable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_list_view_sdk_drawable(
                self.view().as_reference(),
                kind as u32,
                present,
                output.as_mut_ptr(),
            )
        })?;
        Ok(present.then(|| Drawable::from_value(unsafe { output.assume_init() })))
    }

    fn set_drawable(
        &self,
        kind: DrawableRole,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_view_sdk_set_drawable(
                self.view().as_reference(),
                kind as u32,
                drawable.map(Drawable::as_reference),
            )
        })
    }

    /// Controls whether the list gives focus to items in its original hierarchy.
    pub fn set_items_can_focus(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_view_sdk_set_items_can_focus(self.view().as_reference(), enabled)
        })
    }

    /// Returns the original focus policy for ListView rows.
    pub fn items_can_focus(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_list_view_sdk_items_can_focus(self.view().as_reference(), output)
        })
    }

    /// Sets the original list choice-mode value.
    pub fn set_choice_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_set_choice_mode(self.view().as_reference(), mode) })
    }

    /// Reads the original list choice-mode value.
    pub fn choice_mode(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_choice_mode(self.view().as_reference(), output)
        })
    }

    /// Checks or unchecks a row in the active choice mode.
    pub fn set_item_checked(&self, position: i32, checked: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_abs_list_view_sdk_set_item_checked(self.view().as_reference(), position, checked)
        })
    }

    /// Reads the checked state of an adapter position.
    pub fn is_item_checked(&self, position: i32) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_is_item_checked(self.view().as_reference(), position, output)
        })
    }

    /// Returns the checked position in single-choice mode, or INVALID_POSITION.
    pub fn checked_item_position(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_checked_item_position(self.view().as_reference(), output)
        })
    }

    /// Returns the number of currently checked rows.
    pub fn checked_item_count(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_abs_list_view_sdk_checked_item_count(self.view().as_reference(), output)
        })
    }

    /// Returns the same mutable positions array, or None in choice mode NONE.
    pub fn checked_item_positions(&self) -> Result<Option<SparseBooleanArray>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        check(unsafe {
            native_abs_list_view_sdk_checked_item_positions(
                self.view().as_reference(), &mut present, output.as_mut_ptr(),
            )
        })?;
        Ok(present.then(|| unsafe { SparseBooleanArray::from_issued_reference(output.assume_init()) }))
    }

    /// Returns a new array of checked stable IDs in ascending ID order.
    pub fn checked_item_ids(&self) -> Result<Vec<i64>, CallbackFailure> {
        let view = self.view().as_reference();
        let count = receive(|length| unsafe {
            native_abs_list_view_sdk_checked_item_ids(view, ptr::null_mut(), 0, length)
        })?;
        let mut ids = Vec::new();
        if count != 0 {
            ids.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            // Both calls run synchronously on the View's Looper, with no
            // adapter or APP callbacks between the count and the copy.
            let written = receive(|length| unsafe {
                native_abs_list_view_sdk_checked_item_ids(view, ids.as_mut_ptr(), count, length)
            })?;
            unsafe { ids.set_len(written) };
        }
        Ok(ids)
    }

    /// Returns independent checked IDs, using checked positions for unstable adapters.
    #[deprecated(note = "Use checked_item_ids for adapters with stable IDs")]
    pub fn legacy_checked_item_ids(&self) -> Result<Vec<i64>, CallbackFailure> {
        // API: M:android.widget.ListView#getCheckItemIds()
        unsafe extern "C" fn copy_ids(output: *mut c_void, ids: *const i64, length: usize) -> *mut c_void {
            let mut result = Vec::new();
            if result.try_reserve_exact(length).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if length != 0 {
                result.extend_from_slice(unsafe { std::slice::from_raw_parts(ids, length) });
            }
            unsafe { output.cast::<Vec<i64>>().write(result) };
            ptr::null_mut()
        }

        receive(|output: *mut Vec<i64>| unsafe {
            native_list_view_sdk_legacy_checked_item_ids(self.view().as_reference(), output.cast(), copy_ids)
        })
    }

    /// Clears the stored checked positions and stable IDs.
    pub fn clear_choices(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_abs_list_view_sdk_clear_choices(self.view().as_reference()) })
    }
}

// API: M:android.widget.AbsListView#setOnScrollListener(android.widget.AbsListView.OnScrollListener), M:android.widget.AbsListView#setRecyclerListener(android.widget.AbsListView.RecyclerListener)
unsafe extern "C" fn retain<T>(value: *const c_void) {
    unsafe { Rc::increment_strong_count(value.cast::<T>()) };
}

// API: M:android.widget.AbsListView#setOnScrollListener(android.widget.AbsListView.OnScrollListener), M:android.widget.AbsListView#setRecyclerListener(android.widget.AbsListView.RecyclerListener)
unsafe extern "C" fn release<T>(value: *const c_void) {
    drop(unsafe { Rc::from_raw(value.cast::<T>()) });
}

fn run_callback(call: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "ListView callback panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.widget.AbsListView#setMultiChoiceModeListener(android.widget.AbsListView.MultiChoiceModeListener)
unsafe extern "C" fn invoke_multi_choice<T: MultiChoiceModeListener>(value: *const c_void,
    event: action_abi::Event, mode: Option<&Reference>, menu_or_item: Option<&Reference>, position: i32,
    id: i64, checked: bool, result: &mut bool) -> *mut c_void {
    let callback = unsafe { &*value.cast::<T>() };
    run_callback(|| {
        let mode = mode.map(|reference| unsafe { ActionMode::from_callback_reference(reference) });
        let require_mode = || mode.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure);
        let require_value = || menu_or_item.ok_or_else(|| CallbackFailure::new(
            std::io::Error::other("ActionMode callback did not carry its original Menu or MenuItem")));
        match event {
            action_abi::Event::Create | action_abi::Event::Prepare => {
                let menu = Menu::from_owner(require_value()?.clone());
                *result = if matches!(event, action_abi::Event::Create) { callback.on_create(require_mode()?, &menu)? }
                    else { callback.on_prepare(require_mode()?, &menu)? };
                Ok(())
            }
            action_abi::Event::ItemClicked => {
                let item = unsafe { MenuItem::from_callback_reference(require_value()?) };
                *result = callback.on_action_item_clicked(require_mode()?, &item)?;
                Ok(())
            }
            action_abi::Event::Destroy => callback.on_destroy(require_mode()?),
            action_abi::Event::CheckedChanged => callback.on_item_checked_state_changed(mode.as_ref(), position, id, checked),
        }
    })
}

// API: M:android.widget.AbsListView.RecyclerListener#onMovedToScrapHeap(android.view.View)
unsafe extern "C" fn on_moved_to_scrap_heap<F>(source: *const c_void, view: &CallbackView) -> *mut c_void
where F: Fn(&ScopedViewResult<'_>) -> Result<(), CallbackFailure>,
{
    let callback = unsafe { &*source.cast::<F>() };
    run_callback(|| callback(&ScopedViewResult::borrowed(view)))
}

// API: M:android.widget.AbsListView#reclaimViews(java.util.List<android.view.View>)
unsafe extern "C" fn reclaim_row(data: *mut c_void, view: CallbackView) -> *mut c_void {
    let output = unsafe { &mut *data.cast::<Vec<ViewResult>>() };
    if output.try_reserve(1).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    output.push(ViewResult::from_owned(view));
    ptr::null_mut()
}

// API: M:android.widget.AbsListView.OnScrollListener#onScroll(android.widget.AbsListView,int,int,int)
unsafe extern "C" fn on_scroll<T: OnScrollAction>(
    value: *const c_void,
    list: &ViewObjectResult,
    first: i32,
    visible: i32,
    total: i32,
) -> *mut c_void {
    let listener = unsafe { &*value.cast::<T>() };
    run_callback(|| listener.on_scroll(&ScopedViewResult::borrowed(list), first, visible, total))
}

// API: M:android.widget.AbsListView.OnScrollListener#onScrollStateChanged(android.widget.AbsListView,int)
unsafe extern "C" fn on_scroll_state_changed<T: OnScrollAction>(
    value: *const c_void,
    list: &ViewObjectResult,
    state: i32,
) -> *mut c_void {
    let listener = unsafe { &*value.cast::<T>() };
    run_callback(|| listener.on_scroll_state_changed(&ScopedViewResult::borrowed(list), state))
}

extern "C" {
    fn native_abs_list_view_sdk_set_multi_choice_mode_listener(view: *const Reference,
        listener: Option<&action_abi::Listener>) -> *mut c_void;
    fn native_abs_list_view_sdk_set_recycler_listener(view: *const Reference, listener: Option<&RecyclerListener>) -> *mut c_void;
    fn native_abs_list_view_sdk_reclaim_views(view: *const Reference, output: *mut c_void, reclaim: ReclaimedView) -> *mut c_void;
    fn native_abs_list_view_sdk_invalidate_views(view: *const Reference) -> *mut c_void;
    fn native_abs_list_view_sdk_transcript_mode(view: *const Reference, new_mode: Option<&i32>, output: *mut i32) -> *mut c_void;
    fn native_abs_list_view_sdk_set_fast_scroll(
        view: *const Reference,
        always: bool,
        enabled: bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_fast_scroll_enabled(
        view: *const Reference,
        always: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_set_fast_scroll_style(
        view: *const Reference,
        style: u32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_set_velocity_scale(
        view: *const Reference,
        scale: f32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_visible_position(
        view: *const Reference,
        last: bool,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_set_on_scroll_listener(
        view: *const Reference,
        listener: *const scroll_listener_abi::ScrollListener,
    ) -> *mut c_void;
    fn native_list_view_sdk_new(
        context: *const ConstructorContext,
        attributes: *const XmlParserSdkView,
        default_style_attribute: bool,
        style_attribute: u32,
        style_resource: u32,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_point_to_position(
        view: *const Reference,
        x: i32,
        y: i32,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_point_to_row_id(
        view: *const Reference,
        x: i32,
        y: i32,
        output: *mut i64,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_can_scroll_list(
        view: *const Reference,
        direction: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_scroll_list_by(view: *const Reference, y: i32) -> *mut c_void;
    fn native_abs_list_view_sdk_fling(view: *const Reference, velocity_y: i32) -> *mut c_void;
    fn native_abs_list_view_sdk_set_friction(view: *const Reference, friction: f32) -> *mut c_void;
    fn native_abs_list_view_sdk_smooth_scroll_by(view: *const Reference, distance: i32, duration: i32) -> *mut c_void;
    fn native_abs_list_view_sdk_smooth_scroll_to(view: *const Reference, target: i32, operation: u8, bound_or_offset: i32, duration: i32) -> *mut c_void;
    fn native_list_view_sdk_set_selection(view: *const Reference, position: i32) -> *mut c_void;
    fn native_list_view_sdk_set_selection_after_header_view(view: *const Reference) -> *mut c_void;
    fn native_list_view_sdk_max_scroll_amount(view: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_abs_list_view_sdk_set_text_filter_enabled(view: *const Reference, enabled: bool) -> *mut c_void;
    fn native_abs_list_view_sdk_text_filter_flag(view: *const Reference, enabled: bool, output: *mut bool) -> *mut c_void;
    fn native_abs_list_view_sdk_set_filter_text(view: *const Reference, text: *const u16, len: usize) -> *mut c_void;
    fn native_abs_list_view_sdk_text_filter(view: *const Reference, present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_abs_list_view_sdk_clear_text_filter(view: *const Reference) -> *mut c_void;
    fn native_abs_list_view_sdk_set_selection_from_top(
        view: *const Reference,
        position: i32,
        y: i32,
    ) -> *mut c_void;
    fn native_list_view_sdk_add_fixed_view(
        view: *const Reference,
        child: Option<&Reference>,
        data: &ItemArgument,
        selectable: bool,
        footer: bool,
    ) -> *mut c_void;
    fn native_list_view_sdk_remove_fixed_view(
        view: *const Reference,
        child: Option<&Reference>,
        footer: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_view_sdk_fixed_view_count(
        view: *const Reference,
        footer: bool,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_list_view_sdk_set_drawable(
        view: *const Reference,
        kind: u32,
        drawable: Option<&Reference>,
    ) -> *mut c_void;
    fn native_list_view_sdk_drawable(
        view: *const Reference,
        kind: u32,
        present: *mut bool,
        output: *mut DrawableValue,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_set_selector_resource(view: *const Reference, resource: u32) -> *mut c_void;
    fn native_abs_list_view_sdk_list_padding(view: *const Reference, output: *mut [i32; 4]) -> *mut c_void;
    fn native_abs_list_view_sdk_display_flag(
        view: *const Reference, flag: u8, enabled: Option<&bool>, output: *mut bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_edge_color(
        view: *const Reference, edge: u8, color: Option<&u32>, output: *mut u32,
    ) -> *mut c_void;
    fn native_list_view_sdk_set_divider_height(view: *const Reference, height: i32) -> *mut c_void;
    fn native_list_view_sdk_divider_height(view: *const Reference, output: *mut i32)
        -> *mut c_void;
    fn native_list_view_sdk_set_dividers_enabled(
        view: *const Reference,
        footer: bool,
        enabled: bool,
    ) -> *mut c_void;
    fn native_list_view_sdk_dividers_enabled(
        view: *const Reference,
        footer: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_view_sdk_set_items_can_focus(
        view: *const Reference,
        enabled: bool,
    ) -> *mut c_void;
    fn native_list_view_sdk_items_can_focus(
        view: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_set_choice_mode(view: *const Reference, mode: i32) -> *mut c_void;
    fn native_abs_list_view_sdk_scrolling_cache(view: *const Reference, enabled: Option<&bool>, out: *mut bool) -> *mut c_void;
    fn native_abs_list_view_sdk_selected_child_enabled(
        view: *const Reference, enabled: Option<&bool>, output: *mut bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_cache_color_hint(view: *const Reference, color: Option<&u32>, out: *mut u32) -> *mut c_void;
    fn native_abs_list_view_sdk_choice_mode(
        view: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_set_item_checked(
        view: *const Reference,
        position: i32,
        checked: bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_is_item_checked(
        view: *const Reference,
        position: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_checked_item_position(
        view: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_checked_item_count(
        view: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_checked_item_positions(
        view: *const Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_checked_item_ids(
        view: *const Reference,
        output: *mut i64,
        capacity: usize,
        length: *mut usize,
    ) -> *mut c_void;
    fn native_list_view_sdk_legacy_checked_item_ids(
        view: *const Reference,
        output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> *mut c_void,
    ) -> *mut c_void;
    fn native_abs_list_view_sdk_clear_choices(view: *const Reference) -> *mut c_void;
}

fn receive<T>(call: impl FnOnce(*mut T) -> *mut c_void) -> Result<T, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    check(call(output.as_mut_ptr()))?;
    // The SDK calls initialize their result slot exactly on success.
    Ok(unsafe { output.assume_init() })
}

fn set_fast_scroll(view: &Reference, always: bool, enabled: bool) -> Result<(), CallbackFailure> {
    check(unsafe { native_abs_list_view_sdk_set_fast_scroll(view, always, enabled) })
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
