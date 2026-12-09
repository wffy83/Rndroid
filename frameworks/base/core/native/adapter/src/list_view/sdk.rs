// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Public ListView and inherited AbsListView operations on the original owner.

use super::super::{
    abi::{Item as ItemArgument, ItemListener, ItemListenerResult, ItemResult},
    sdk::{
        acquire_adapter, adapter_reference, foreign_click_listener, foreign_long_click_listener,
        foreign_selected_listener, item, write_item_result,
    },
    spinner::Spinner,
    view::{AdapterView, AdapterViewOwner, ItemClickListener, ItemLongClickListener, ItemSelectedListener},
};
use super::{r, ListView, Result};
use super::super::{abi::{ReclaimedView, RecyclerListener}, recycle_bin};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_toolbar::action_mode::{
    abi as action_abi, sdk::AppActionModeCallback, StandaloneActionMode,
};
use crate::native_view::{
    acquire_view_reference, constructor_attributes, constructor_context,
    object_abi::{ConstructorContext, Object},
    object_owner::{check_ui_owner, result as view_result},
    ConstructorResources, ViewObject,
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, ptr, sync::Arc};

use crate::native_view::object_abi::Object as CallbackView;
#[path = "scroll_listener_abi.rs"]
mod scroll_listener_abi;

struct AppScrollListener(OwnerLocalValue<scroll_listener_abi::ScrollListener>);

struct AppRecyclerListener(OwnerLocalValue<RecyclerListener>);

/// # Safety
/// The list and its optional indicator Views are live on the same owner Looper.
// API: M:android.widget.AbsListView#setScrollIndicators(android.view.View,android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_scroll_indicators(
    list: *const Reference, up: Option<&Reference>, down: Option<&Reference>,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(list, |list| {
            let up = up.map(|view| acquire_view_reference(view)).transpose()?;
            let down = down.map(|view| acquire_view_reference(view)).transpose()?;
            for view in up.iter().chain(down.iter()) {
                check_ui_owner(view.view())?;
            }
            list.set_scroll_indicator_views(up.as_ref(), down.as_ref())
        })
    })
}

impl super::choice::MultiChoiceModeListener for AppActionModeCallback {
    unsafe fn item_checked(&self, mode: Option<&Arc<StandaloneActionMode>>, position: i32,
        id: i64, checked: bool) -> Result<()> {
        self.checked_changed(mode, position, id, checked)
    }
}

/// # Safety
/// The original list, any setter value, and any getter output remain live.
// API: M:android.widget.AbsListView#isSelectedChildViewEnabled(), M:android.widget.AbsListView#setSelectedChildViewEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_selected_child_enabled(
    view: *const Reference, enabled: Option<&bool>, output: *mut bool,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let mut state = list.state();
        if let Some(enabled) = enabled {
            state.selector_child_enabled = *enabled;
        } else {
            output.write(state.selector_child_enabled);
        }
        Ok(())
    }) })
}

/// # Safety
/// The list and original nullable listener are live on their installing Looper.
// API: M:android.widget.AbsListView#setMultiChoiceModeListener(android.widget.AbsListView.MultiChoiceModeListener)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_multi_choice_mode_listener(
    view: *const Reference, listener: Option<&action_abi::Listener>,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let listener = listener.map(AppActionModeCallback::bind).transpose()?
            .map(|listener| listener as Arc<dyn super::choice::MultiChoiceModeListener>);
        list.set_multi_choice_listener(listener);
        Ok(())
    }) })
}

impl recycle_bin::RecyclerListener for AppRecyclerListener {
    fn on_moved_to_scrap_heap(&self, view: &super::ViewReference) -> Result<()> {
        let view = view_result(view.clone());
        self.0.with(|listener| {
            let result = unsafe { (listener.scrap)(listener.instance.as_ptr(), &view) };
            if result.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(result) }) }
        }).map_err(CallbackFailure::new)?
    }
}

/// # Safety
/// The View and nullable listener are live on the installing Looper.
// API: M:android.widget.AbsListView#setRecyclerListener(android.widget.AbsListView.RecyclerListener)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_recycler_listener(
    view: *const Reference, listener: Option<&RecyclerListener>,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let listener = listener.map(|listener| {
            if listener.instance.as_ptr().is_null() {
                return Err(native_throwable_sdk::null_pointer_failure());
            }
            let listener = RecyclerListener { instance: listener.instance.clone(), scrap: listener.scrap };
            let local = OwnerLocalValue::bind(listener, None).map_err(|_| {
                CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)
            })?;
            Ok(Arc::new(AppRecyclerListener(local)) as Arc<dyn recycle_bin::RecyclerListener>)
        }).transpose()?;
        list.binding.recycler().set_listener(listener);
        Ok(())
    }) })
}

/// # Safety
/// The View and consumer stay live through all row handoffs.
// API: M:android.widget.AbsListView#reclaimViews(java.util.List<android.view.View>)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_reclaim_views(
    view: *const Reference, output: *mut c_void, reclaim: ReclaimedView,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.reclaim_views(|view| {
        let result = reclaim(output, view_result(view));
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })) })
}

/// # Safety
/// The View loan is live on the original Looper.
// API: M:android.widget.AbsListView#invalidateViews()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_invalidate_views(view: *const Reference) -> *mut c_void {
    finish(unsafe { with_list_view(view, ListView::invalidate_views) })
}

/// # Safety
/// The View is live. The result is writable for the getter operation.
// API: M:android.widget.AbsListView#getTranscriptMode(), M:android.widget.AbsListView#setTranscriptMode(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_transcript_mode(
    view: *const Reference, new_mode: Option<&i32>, current: *mut i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let mut state = list.state();
        if let Some(mode) = new_mode { state.transcript_mode = *mode; } else { current.write(state.transcript_mode); }
        Ok(())
    }) })
}

/// # Safety
/// The original list, any setter value and any getter output remain live.
// API: M:android.widget.AbsListView#isScrollingCacheEnabled(), M:android.widget.AbsListView#setScrollingCacheEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_scrolling_cache(
    view: *const Reference, enabled: Option<&bool>, output: *mut bool,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        if let Some(enabled) = enabled { return list.set_scrolling_cache_enabled(*enabled); }
        output.write(list.state().scrolling_cache_enabled);
        Ok(())
    }) })
}

/// # Safety
/// The original list, any setter value and any getter output remain live.
// API: M:android.widget.AbsListView#getCacheColorHint(), M:android.widget.AbsListView#setCacheColorHint(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_cache_color_hint(
    view: *const Reference, color: Option<&u32>, output: *mut u32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        if let Some(color) = color { return list.set_cache_color_hint(*color as i32); }
        output.write(list.state().cache_color_hint as u32);
        Ok(())
    }) })
}

impl AppScrollListener {
    fn invoke(
        &self,
        list: &super::ViewReference,
        call: impl FnOnce(&scroll_listener_abi::ScrollListener, &Object) -> *mut c_void,
    ) -> Result<()> {
        let view = view_result(list.clone());
        self.0
            .with(|listener| {
                let result = call(listener, &view);
                if result.is_null() {
                    Ok(())
                } else {
                    Err(unsafe { CallbackFailure::from_owned_handle(result) })
                }
            })
            .map_err(CallbackFailure::new)?
    }
}

impl super::scroll_listener::ScrollListener for AppScrollListener {
    fn scroll(
        &self,
        list: &super::ViewReference,
        first: i32,
        visible: i32,
        total: i32,
    ) -> Result<()> {
        self.invoke(list, |listener, view| unsafe {
            (listener.scroll)(listener.instance.as_ptr(), view, first, visible, total)
        })
    }

    fn state_changed(&self, list: &super::ViewReference, state: i32) -> Result<()> {
        self.invoke(list, |listener, view| unsafe {
            (listener.state)(listener.instance.as_ptr(), view, state)
        })
    }
}

/// # Safety
/// Same live ListView and optional listener on the installing Looper through return.
// API: M:android.widget.AbsListView#setOnScrollListener(android.widget.AbsListView.OnScrollListener)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_on_scroll_listener(
    view: *const Reference,
    listener: *const scroll_listener_abi::ScrollListener,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let listener = if let Some(listener) = listener.as_ref() {
                if listener.instance.as_ptr().is_null() {
                    return Err(native_throwable_sdk::null_pointer_failure());
                }
                let local = OwnerLocalValue::bind(
                    scroll_listener_abi::ScrollListener {
                        instance: listener.instance.clone(),
                        scroll: listener.scroll,
                        state: listener.state,
                    },
                    None,
                )
                .map_err(|_| {
                    CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)
                })?;
                Some(Arc::new(AppScrollListener(local))
                    as Arc<dyn super::scroll_listener::ScrollListener>)
            } else {
                None
            };
            list.replace_scroll_listener(listener)
        })
    })
}

/// # Safety
/// The original ListView remains on its Looper through this update.
// API: M:android.widget.AbsListView#setTextFilterEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_text_filter_enabled(view: *const Reference, enabled: bool) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        list.set_text_filter_enabled(enabled);
        Ok(())
    }) })
}

/// # Safety
/// The list and the writable result stay live on its owner Looper.
// API: M:android.widget.AbsListView#isTextFilterEnabled(), M:android.widget.AbsListView#hasTextFilter()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_text_filter_flag(view: *const Reference, enabled: bool, output: *mut bool) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        output.write(if enabled { list.is_text_filter_enabled() } else { list.has_text_filter() });
        Ok(())
    }) })
}

/// # Safety
/// The list and optional UTF-16 string remain live on the original caller.
// API: M:android.widget.AbsListView#setFilterText(String)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_filter_text(view: *const Reference, text: *const u16, len: usize) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let text = if text.is_null() { None } else { Some(std::slice::from_raw_parts(text, len)) };
        list.set_filter_text(text)
    }) })
}

/// # Safety
/// The same live list and writable text output remain on the list's owner.
// API: M:android.widget.AbsListView#getTextFilter()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_text_filter(view: *const Reference, present: *mut bool, output: *mut Reference) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let value = list.text_filter()?;
        present.write(value.is_some());
        if let Some(value) = value {
            output.write(crate::native_spannable::sdk::reference(value));
        }
        Ok(())
    }) })
}

/// # Safety
/// The original ListView stays on its Looper through its text callbacks.
// API: M:android.widget.AbsListView#clearTextFilter()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_clear_text_filter(view: *const Reference) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.clear_text_filter()) })
}

/// # Safety
/// The original ListView remains on its Looper through this update.
// API: M:android.widget.AbsListView#setVelocityScale(float)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_velocity_scale(
    view: *const Reference,
    scale: f32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            list.state().velocity_scale = scale;
            Ok(())
        })
    })
}

/// # Safety
/// The original ListView and writable result remain live on its Looper.
// API: M:android.widget.AdapterView#getFirstVisiblePosition(), M:android.widget.AdapterView#getLastVisiblePosition()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_visible_position(
    view: *const Reference,
    last: bool,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let first = list.base.first_visible_position();
            output.write(if last {
                first
                    .wrapping_add(list.base.group().child_count() as i32)
                    .wrapping_sub(1)
            } else {
                first
            });
            Ok(())
        })
    })
}

/// # Safety
/// The ListView lease must remain live. A request from another thread uses View.post.
// API: M:android.widget.AbsListView#setFastScrollEnabled(boolean), M:android.widget.AbsListView#setFastScrollAlwaysVisible(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_fast_scroll(
    view: *const Reference,
    always: bool,
    enabled: bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view_reference(view, false, |list| {
            if always {
                list.set_fast_scroll_always_visible(enabled)
            } else {
                list.set_fast_scroll_enabled(enabled)
            }
        })
    })
}

/// # Safety
/// The ListView pointer is live on its owner Looper and output is writable.
// API: M:android.widget.AbsListView#isFastScrollEnabled(), M:android.widget.AbsListView#isFastScrollAlwaysVisible()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_fast_scroll_enabled(
    view: *const Reference,
    always: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(if always {
                list.is_fast_scroll_always_visible()
            } else {
                list.is_fast_scroll_enabled()
            });
            Ok(())
        })
    })
}

/// # Safety
/// The ListView pointer is live on its owner Looper.
// API: M:android.widget.AbsListView#setFastScrollStyle(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_fast_scroll_style(
    view: *const Reference,
    style: u32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_fast_scroll_style(style)) })
}

/// # Safety
/// Context and attributes are live constructor loans. Output is writable and
/// initialized with an owned View result only on success.
// API: C:android.widget.ListView#<init>(android.content.Context), C:android.widget.ListView#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.ListView#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.ListView#<init>(android.content.Context,android.util.AttributeSet,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_new(
    context: *const ConstructorContext,
    attributes: *const XmlParserSdkView,
    default_style_attribute: bool,
    style_attribute: u32,
    style_resource: u32,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let arguments = unsafe { constructor_context::arguments(&*context)? };
        let mut parser = unsafe { constructor_attributes(attributes)? };
        let layout = parser
            .as_ref()
            .map_or(0, |parser| parser.source_resource_id());
        let ids = ConstructorResources::framework();
        let attribute = if default_style_attribute {
            r::LIST_VIEW_STYLE
        } else {
            style_attribute
        };
        let list = unsafe {
            ListView::new_styled(
                arguments.context,
                &ids,
                parser.as_mut(),
                layout,
                [attribute, style_resource],
            )?
        };
        unsafe { output.write(view_result(list.inherited_view().reference()?)) };
        Ok(())
    })())
}

/// # Safety
/// View is a live SDK loan and output is writable through return.
// API: M:android.widget.AbsListView#pointToPosition(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_point_to_position(
    view: *const Reference,
    x: i32,
    y: i32,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.point_to_position(x, y)?);
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan and output is writable through return.
// API: M:android.widget.AbsListView#pointToRowId(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_point_to_row_id(
    view: *const Reference,
    x: i32,
    y: i32,
    output: *mut i64,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.point_to_row_id(x, y)?);
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan and output is writable through return.
// API: M:android.widget.AbsListView#canScrollList(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_can_scroll_list(
    view: *const Reference,
    direction: i32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.can_scroll_list(direction)?);
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan through callbacks and return.
// API: M:android.widget.AbsListView#scrollListBy(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_scroll_list_by(
    view: *const Reference,
    y: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.scroll_list_by(y)) })
}

/// # Safety
/// View is a live SDK loan through original Looper acceptance.
// API: M:android.widget.AbsListView#fling(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_fling(
    view: *const Reference,
    velocity_y: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.begin_fling(velocity_y)) })
}

/// # Safety
/// View is a live SDK loan through the original Looper check.
// API: M:android.widget.AbsListView#setFriction(float)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_friction(
    view: *const Reference, friction: f32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_friction(friction)) })
}

/// # Safety
/// View is a live SDK loan through the scroll listener's original callback.
// API: M:android.widget.AbsListView#smoothScrollBy(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_smooth_scroll_by(
    view: *const Reference, distance: i32, duration: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.smooth_scroll_by(distance, duration, false, false)) })
}

/// # Safety
/// View is a live SDK loan through the scroll listener's original callback.
// API: M:android.widget.AbsListView#smoothScrollToPosition(int), M:android.widget.AbsListView#smoothScrollToPosition(int,int), M:android.widget.AbsListView#smoothScrollToPositionFromTop(int,int), M:android.widget.AbsListView#smoothScrollToPositionFromTop(int,int,int), M:android.widget.ListView#smoothScrollByOffset(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_smooth_scroll_to(
    view: *const Reference, target: i32, operation: u8, bound_or_offset: i32, duration: i32,
) -> *mut c_void {
    use super::position_scroller::{PositionRequest, DURATION};
    let request = match operation {
        0 => PositionRequest::Visible { target, bound: bound_or_offset },
        1 | 2 => PositionRequest::Offset {
            target, offset: bound_or_offset, duration: if operation == 1 { DURATION } else { duration },
        },
        3 => return finish(unsafe { with_list_view(view, |list| list.smooth_scroll_by_offset(target)) }),
        _ => return finish(Err(native_throwable_sdk::illegal_argument_message(None))),
    };
    finish(unsafe { with_list_view(view, |list| list.smooth_scroll_to(request)) })
}

/// # Safety
/// View is a live SDK loan through the selection change and callback return.
// API: M:android.widget.ListView#setSelection(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_selection(
    view: *const Reference,
    position: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_selection_from_top(position, 0)) })
}

/// # Safety
/// The ListView is live on its Looper through selection and adapter callbacks.
// API: M:android.widget.ListView#setSelectionAfterHeaderView()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_selection_after_header_view(
    view: *const Reference,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, ListView::set_selection_after_header_view) })
}

/// # Safety
/// The ListView is live on its Looper and output is writable.
// API: M:android.widget.ListView#getMaxScrollAmount()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_max_scroll_amount(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        output.write(list.max_scroll_amount());
        Ok(())
    }) })
}

/// # Safety
/// View is a live SDK loan through the selection change and callback return.
// API: M:android.widget.AbsListView#setSelectionFromTop(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_selection_from_top(
    view: *const Reference,
    position: i32,
    y: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_selection_from_top(position, y)) })
}

/// # Safety
/// View is a live SDK loan and output is writable for the whole operation.
// API: M:android.widget.AdapterView#getSelectedItemPosition()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_selected_item_position(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            output.write(owner.base().selected_item_position());
            Ok(())
        })
    })
}

/// # Safety
/// The ListView, optional child and data remain live on their owner through callbacks.
// API: M:android.widget.ListView#addHeaderView(android.view.View), M:android.widget.ListView#addHeaderView(android.view.View,Object,boolean), M:android.widget.ListView#addFooterView(android.view.View), M:android.widget.ListView#addFooterView(android.view.View,Object,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_add_fixed_view(
    view: *const Reference,
    child: Option<&Reference>,
    data: &ItemArgument,
    selectable: bool,
    footer: bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let child = child
                .map(|child| acquire_view_reference(child))
                .transpose()?;
            if let Some(child) = &child {
                check_ui_owner(child.view())?;
            }
            let data = item(data)?;
            let owner = list.same()?;
            if footer {
                list.binding
                    .add_footer_view(&owner, child.as_ref(), data, selectable)
            } else {
                list.binding
                    .add_header_view(&owner, child.as_ref(), data, selectable)
            }
        })
    })
}

/// # Safety
/// The ListView, optional child and writable result remain live on their owner.
// API: M:android.widget.ListView#removeHeaderView(android.view.View), M:android.widget.ListView#removeFooterView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_remove_fixed_view(
    view: *const Reference,
    child: Option<&Reference>,
    footer: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let child = child
                .map(|child| acquire_view_reference(child))
                .transpose()?;
            if let Some(child) = &child {
                check_ui_owner(child.view())?;
            }
            let removed = if footer {
                list.binding.remove_footer_view(list, child.as_ref())?
            } else {
                list.binding.remove_header_view(list, child.as_ref())?
            };
            output.write(removed);
            Ok(())
        })
    })
}

/// # Safety
/// The original ListView and writable result remain live through return.
// API: M:android.widget.ListView#getHeaderViewsCount(), M:android.widget.ListView#getFooterViewsCount()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_fixed_view_count(
    view: *const Reference,
    footer: bool,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let count = if footer {
                list.binding.footer_views_count()
            } else {
                list.binding.header_views_count()
            };
            output.write(count);
            Ok(())
        })
    })
}

/// # Safety
/// The list and optional empty View stay live on their owner while visibility is updated.
// API: M:android.widget.AdapterView#setEmptyView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_set_empty_view(
    view: *const Reference,
    empty: Option<&Reference>,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let empty = empty.map(|view| acquire_view_reference(view)).transpose()?;
            if let Some(empty) = &empty {
                check_ui_owner(empty.view())?;
            }
            owner.set_empty_view(empty.as_ref())
        })
    })
}

/// # Safety
/// The original ListView and nullable output slots remain live on their owner.
// API: M:android.widget.AdapterView#getEmptyView(), M:android.widget.AdapterView#getSelectedView()
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_child(
    view: *const Reference,
    empty: bool,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let child = if empty {
                owner.base().empty_view()?
            } else {
                owner.selected_view()?
            };
            present.write(child.is_some());
            if let Some(child) = child {
                output.write(view_result(child));
            }
            Ok(())
        })
    })
}

/// # Safety
/// The ListView and writable item outputs remain live through the adapter callback.
// API: M:android.widget.AdapterView#getSelectedItem(), M:android.widget.AdapterView#getItemAtPosition(int)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_item(
    view: *const Reference,
    selected: bool,
    position: i32,
    kind: *mut i32,
    output: *mut ItemResult,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let value = owner.item(selected, position)?;
            write_item_result(value, kind, output);
            Ok(())
        })
    })
}

/// # Safety
/// The ListView and writable result remain live through the adapter callback.
// API: M:android.widget.AdapterView#getSelectedItemId(), M:android.widget.AdapterView#getItemIdAtPosition(int)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_item_id(
    view: *const Reference,
    selected: bool,
    position: i32,
    output: *mut i64,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let id = if selected {
                owner.base().selected_item_id()
            } else {
                owner.item_id(position)?
            };
            output.write(id);
            Ok(())
        })
    })
}

/// # Safety
/// The original view and writable count remain live through return.
// API: M:android.widget.AdapterView#getCount()
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_count(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            output.write(owner.base().count());
            Ok(())
        })
    })
}

/// # Safety
/// The original ListView, optional descendant and result stay live on their owner.
// API: M:android.widget.AdapterView#getPositionForView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_position_for_view(
    view: *const Reference,
    child: Option<&Reference>,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let child = child
                .map(|child| acquire_view_reference(child))
                .transpose()?;
            if let Some(child) = &child {
                check_ui_owner(child.view())?;
            }
            output.write(owner.base().position_for_view(child.as_ref())?);
            Ok(())
        })
    })
}

/// # Safety
/// The list, optional Drawable and original hierarchy remain live on their owner.
// API: M:android.widget.ListView#setDivider(android.graphics.drawable.Drawable), M:android.widget.ListView#setOverscrollHeader(android.graphics.drawable.Drawable), M:android.widget.ListView#setOverscrollFooter(android.graphics.drawable.Drawable), M:android.widget.AbsListView#setSelector(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_drawable(
    view: *const Reference,
    kind: u32,
    drawable: Option<&Reference>,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let drawable = drawable
                .map(|drawable| crate::native_graphics_drawable::sdk::acquire(drawable))
                .transpose()?;
            match kind {
                0 => list.set_divider(drawable),
                1 => list.set_overscroll_drawable(false, drawable),
                2 => list.set_overscroll_drawable(true, drawable),
                3 => list.set_selector(drawable),
                _ => Err(native_throwable_sdk::illegal_argument_message(None)),
            }
        })
    })
}

/// # Safety
/// The list and nullable result slots remain live on their owner through return.
// API: M:android.widget.ListView#getDivider(), M:android.widget.ListView#getOverscrollHeader(), M:android.widget.ListView#getOverscrollFooter(), M:android.widget.AbsListView#getSelector()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_drawable(
    view: *const Reference,
    kind: u32,
    present: *mut bool,
    output: *mut DrawableValue,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let drawable = {
                let state = list.state();
                match kind {
                    0 => state.divider.clone(),
                    1 => state.overscroll_header.clone(),
                    2 => state.overscroll_footer.clone(),
                    3 => state.selector.clone(),
                    _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
                }
            };
            present.write(drawable.is_some());
            if let Some(drawable) = drawable {
                output.write(DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&drawable),
                ));
            }
            Ok(())
        })
    })
}

/// # Safety
/// The ListView and its Context are live on their owner through the resource lookup.
// API: M:android.widget.AbsListView#setSelector(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_selector_resource(
    view: *const Reference,
    resource: u32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let selector = list.base.view().context_resource_drawable(resource)?;
        list.set_selector(selector)
    }) })
}

/// # Safety
/// The original list is live on its owner and the four padding slots are writable.
// API: M:android.widget.AbsListView#getListPaddingLeft(), M:android.widget.AbsListView#getListPaddingTop(), M:android.widget.AbsListView#getListPaddingRight(), M:android.widget.AbsListView#getListPaddingBottom()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_list_padding(
    view: *const Reference,
    output: *mut [i32; 4],
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        output.write(list.state().list_padding);
        Ok(())
    }) })
}

/// # Safety
/// The original list is live on its owner. On reads the result slot is writable.
// API: M:android.widget.AbsListView#isSmoothScrollbarEnabled(), M:android.widget.AbsListView#setSmoothScrollbarEnabled(boolean), M:android.widget.AbsListView#isDrawSelectorOnTop(), M:android.widget.AbsListView#setDrawSelectorOnTop(boolean), M:android.widget.AbsListView#isStackFromBottom(), M:android.widget.AbsListView#setStackFromBottom(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_display_flag(
    view: *const Reference,
    flag: u8,
    enabled: Option<&bool>,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        if let (2, Some(stack)) = (flag, enabled) {
            return list.set_stack_from_bottom(*stack);
        }
        let mut state = list.state();
        let value = match flag {
            0 => &mut state.smooth_scrollbar,
            1 => &mut state.draw_selector_on_top,
            2 => &mut state.stack_from_bottom,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        if let Some(enabled) = enabled {
            *value = *enabled;
        } else {
            output.write(*value);
        }
        Ok(())
    }) })
}

/// # Safety
/// The original list is live on its owner. On reads the result slot is writable.
// API: M:android.widget.AbsListView#getTopEdgeEffectColor(), M:android.widget.AbsListView#getBottomEdgeEffectColor(), M:android.widget.AbsListView#setTopEdgeEffectColor(int), M:android.widget.AbsListView#setBottomEdgeEffectColor(int), M:android.widget.AbsListView#setEdgeEffectColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_edge_color(
    view: *const Reference,
    edge: u8,
    color: Option<&u32>,
    output: *mut u32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| match (edge, color) {
        (0 | 1, Some(color)) => list.set_edge_color(edge == 0, *color),
        (2, Some(color)) => {
            list.set_edge_color(true, *color)?;
            list.set_edge_color(false, *color)
        }
        (0 | 1, None) => {
            output.write(list.edge_color(edge == 0));
            Ok(())
        }
        _ => Err(native_throwable_sdk::illegal_argument_message(None)),
    }) })
}

/// # Safety
/// The original list remains live on its owner through the layout request.
// API: M:android.widget.ListView#setDividerHeight(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_divider_height(
    view: *const Reference,
    height: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_divider_height(height)) })
}

/// # Safety
/// The original list and writable height remain live through return.
// API: M:android.widget.ListView#getDividerHeight()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_divider_height(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.state().divider_height);
            Ok(())
        })
    })
}

/// # Safety
/// The original list stays live on its owner through invalidation.
// API: M:android.widget.ListView#setHeaderDividersEnabled(boolean), M:android.widget.ListView#setFooterDividersEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_dividers_enabled(
    view: *const Reference,
    footer: bool,
    enabled: bool,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_dividers_enabled(footer, enabled)) })
}

/// # Safety
/// The original list and writable result stay live through return.
// API: M:android.widget.ListView#areHeaderDividersEnabled(), M:android.widget.ListView#areFooterDividersEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_dividers_enabled(
    view: *const Reference,
    footer: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let state = list.state();
            output.write(if footer {
                state.footer_dividers
            } else {
                state.header_dividers
            });
            Ok(())
        })
    })
}

/// # Safety
/// The original list and its descendant focus owner remain live.
// API: M:android.widget.ListView#setItemsCanFocus(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_items_can_focus(
    view: *const Reference,
    enabled: bool,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_items_can_focus(enabled)) })
}

/// # Safety
/// The original list and writable result remain live.
// API: M:android.widget.ListView#getItemsCanFocus()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_items_can_focus(
    view: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.state().items_can_focus);
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan through any layout and adapter callback.
// API: M:android.widget.AbsListView#setChoiceMode(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_choice_mode(
    view: *const Reference,
    mode: i32,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_choice_mode(mode)) })
}

/// # Safety
/// View is a live SDK loan and output is writable for the whole operation.
// API: M:android.widget.AbsListView#getChoiceMode()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_choice_mode(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.binding.choices().mode);
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan through any layout and adapter callback.
// API: M:android.widget.AbsListView#setItemChecked(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_set_item_checked(
    view: *const Reference,
    position: i32,
    checked: bool,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| list.set_item_checked(position, checked)) })
}

/// # Safety
/// View is a live SDK loan and output is writable for the whole operation.
// API: M:android.widget.AbsListView#isItemChecked(int)
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_is_item_checked(
    view: *const Reference,
    position: i32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.item_checked(position));
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan and output is writable for the whole operation.
// API: M:android.widget.AbsListView#getCheckedItemPosition()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_checked_item_position(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.checked_item_position()?);
            Ok(())
        })
    })
}

/// # Safety
/// View is a live SDK loan and output is writable for the whole operation.
// API: M:android.widget.AbsListView#getCheckedItemCount()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_checked_item_count(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            output.write(list.binding.choices().checked_count);
            Ok(())
        })
    })
}

/// # Safety
/// The View is a live SDK loan. Presence and, on success when present, the
/// uninitialized Reference output must be writable.
// API: M:android.widget.AbsListView#getCheckedItemPositions()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_checked_item_positions(
    view: *const Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let positions = list.checked_item_positions();
            present.write(positions.is_some());
            if let Some(positions) = positions { output.write(positions.sdk_reference()); }
            Ok(())
        })
    })
}

/// # Safety
/// The View is a live SDK loan on its Looper. A non-null output has room for
/// capacity IDs, and length must be writable. Null output only queries length.
// API: M:android.widget.AbsListView#getCheckedItemIds()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_checked_item_ids(
    view: *const Reference,
    output: *mut i64,
    capacity: usize,
    length: *mut usize,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let checked_ids = list.stable_checked_ids();
            let checked_ids = checked_ids.as_ref().map(|ids| super::super::list_binding::lock(ids));
            let ids = checked_ids.as_deref().map_or(&[][..], Vec::as_slice);
            if !output.is_null() {
                if ids.len() > capacity {
                    return Err(native_throwable_sdk::array_index_out_of_bounds(capacity as i32));
                }
                for (index, &(id, _)) in ids.iter().enumerate() {
                    output.add(index).write(id);
                }
            }
            length.write(ids.len());
            Ok(())
        })
    })
}

/// # Safety
/// The View remains live on its Looper. The receiver may synchronously read the IDs.
// API: M:android.widget.ListView#getCheckItemIds()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_legacy_checked_item_ids(
    view: *const Reference,
    output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> *mut c_void,
) -> *mut c_void {
    finish(unsafe { with_list_view(view, |list| {
        let ids = list.legacy_checked_item_ids()?;
        let failure = receive(output, ids.as_ptr(), ids.len());
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }) })
}

/// # Safety
/// View is a live SDK loan through the choice reset.
// API: M:android.widget.AbsListView#clearChoices()
#[no_mangle]
pub unsafe extern "C" fn native_abs_list_view_sdk_clear_choices(
    view: *const Reference,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            list.binding.clear_choices();
            Ok(())
        })
    })
}

/// # Safety
/// View and optional adapter are live loans through any observer/layout callbacks.
// API: M:android.widget.AbsListView#setAdapter(android.widget.ListAdapter), M:android.widget.AdapterView#setAdapter(T)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_adapter(
    view: &Reference,
    adapter: *const Reference,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let adapter = adapter.as_ref().map(acquire_adapter).transpose()?;
            list.set_adapter(adapter)
        })
    })
}

/// # Safety
/// View is a live loan and the nullable result slots remain writable.
// API: M:android.widget.ListView#getAdapter()
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_adapter(
    view: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish(unsafe {
        with_list_view(view, |list| {
            let adapter = list.adapter()?;
            present.write(adapter.is_some());
            if let Some(adapter) = adapter {
                output.write(adapter_reference(adapter));
            }
            Ok(())
        })
    })
}

/// # Safety
/// View and nullable listener reference borrow the original Looper.
// API: M:android.widget.AdapterView#setOnItemClickListener(android.widget.AdapterView.OnItemClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_on_item_click_listener(
    view: &Reference,
    listener: *const ItemListener,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            if let AdapterReceiver::Spinner(_) = owner {
                return Err(Spinner::item_click_listener_failure());
            }
            let listener = listener.as_ref().map(foreign_click_listener).transpose()?;
            owner.base().set_on_item_click_listener(listener);
            Ok(())
        })
    })
}

/// # Safety
/// View and nullable listener reference borrow the original Looper.
// API: M:android.widget.AdapterView#setOnItemLongClickListener(android.widget.AdapterView.OnItemLongClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_on_item_long_click_listener(
    view: &Reference,
    listener: *const ItemListener,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let listener = listener.as_ref().map(foreign_long_click_listener).transpose()?;
            owner.base().set_on_item_long_click_listener(listener)
        })
    })
}

enum InstalledItemListener {
    Click(Arc<dyn ItemClickListener>),
    LongClick(Arc<dyn ItemLongClickListener>),
    Selection(Arc<dyn ItemSelectedListener>),
}

static ITEM_LISTENER: DeclaredReferenceClass = DeclaredReferenceClass::new();

impl InstalledItemListener {
    fn reference(self) -> Result<ItemListenerResult> {
        let identity = match &self {
            Self::Click(listener) => listener.identity(),
            Self::LongClick(listener) => listener.identity(),
            Self::Selection(listener) => listener.identity(),
        }?;
        let data = Arc::into_raw(Arc::new(self)).cast();
        let reference = unsafe {
            Reference::from_class_parts(data, retain_item_listener, release_item_listener, ITEM_LISTENER.identity())
        };
        Ok(ItemListenerResult { reference, identity })
    }

    fn issued(reference: &Reference) -> Result<&Self> {
        if reference.as_ptr().is_null() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        if !reference.has_class(ITEM_LISTENER.identity()) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        Ok(unsafe { &*reference.as_ptr().cast::<Self>() })
    }
}

// API: M:android.widget.AdapterView#getOnItemClickListener(), M:android.widget.AdapterView#getOnItemLongClickListener(), M:android.widget.AdapterView#getOnItemSelectedListener()
unsafe extern "C" fn retain_item_listener(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<InstalledItemListener>()) };
}

// API: M:android.widget.AdapterView#getOnItemClickListener(), M:android.widget.AdapterView#getOnItemLongClickListener(), M:android.widget.AdapterView#getOnItemSelectedListener()
unsafe extern "C" fn release_item_listener(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<InstalledItemListener>()) });
}

/// # Safety
/// The receiver and any issued listener are live on their Looper. Read slots are writable.
// API: M:android.widget.AdapterView#getOnItemClickListener(), M:android.widget.AdapterView#getOnItemLongClickListener(), M:android.widget.AdapterView#getOnItemSelectedListener(), M:android.widget.AdapterView#setOnItemClickListener(android.widget.AdapterView.OnItemClickListener), M:android.widget.AdapterView#setOnItemLongClickListener(android.widget.AdapterView.OnItemLongClickListener), M:android.widget.AdapterView#setOnItemSelectedListener(android.widget.AdapterView.OnItemSelectedListener)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_item_listener(
    view: &Reference, kind: u8, replace: bool, listener: Option<&Reference>,
    present: *mut bool, output: *mut ItemListenerResult,
) -> *mut c_void {
    finish(unsafe { with_adapter_view(view, |owner| {
        let base = owner.base();
        if replace {
            if kind == 0 && matches!(owner, AdapterReceiver::Spinner(_)) {
                return Err(Spinner::item_click_listener_failure());
            }
            let listener = listener.map(InstalledItemListener::issued).transpose()?;
            match (kind, listener) {
                (0, Some(InstalledItemListener::Click(listener))) => base.set_on_item_click_listener(Some(listener.clone())),
                (0, None) => base.set_on_item_click_listener(None),
                (1, Some(InstalledItemListener::LongClick(listener))) => base.set_on_item_long_click_listener(Some(listener.clone()))?,
                (1, None) => base.set_on_item_long_click_listener(None)?,
                (2, Some(InstalledItemListener::Selection(listener))) => base.set_on_item_selected_listener(Some(listener.clone())),
                (2, None) => base.set_on_item_selected_listener(None),
                _ => return Err(native_throwable_sdk::class_cast_message(None)),
            }
        } else {
            let listener = match kind {
                0 => base.on_item_click_listener().map(InstalledItemListener::Click),
                1 => base.on_item_long_click_listener().map(InstalledItemListener::LongClick),
                2 => base.on_item_selected_listener().map(InstalledItemListener::Selection),
                _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
            };
            present.write(listener.is_some());
            if let Some(listener) = listener { output.write(listener.reference()?); }
        }
        Ok(())
    }) })
}

/// # Safety
/// The issued listener and both Views are live on their owner. The result slot is writable.
// API: M:android.widget.AdapterView.OnItemClickListener#onItemClick(android.widget.AdapterView<?>,android.view.View,int,long), M:android.widget.AdapterView.OnItemLongClickListener#onItemLongClick(android.widget.AdapterView<?>,android.view.View,int,long), M:android.widget.AdapterView.OnItemSelectedListener#onItemSelected(android.widget.AdapterView<?>,android.view.View,int,long), M:android.widget.AdapterView.OnItemSelectedListener#onNothingSelected(android.widget.AdapterView<?>)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_view_sdk_invoke_item_listener(
    listener: &Reference, invoke: u8, parent: &Reference, row: Option<&Reference>,
    position: i32, id: i64, handled: *mut bool,
) -> *mut c_void {
    finish(unsafe { with_adapter_view(parent, |owner| {
        let listener = InstalledItemListener::issued(listener)?;
        let parent = owner.base().view().reference()?;
        let row = row.map(|view| acquire_view_reference(view)).transpose()?;
        if let Some(row) = &row { check_ui_owner(row.view())?; }
        let child = row.as_ref();
        let result = match (invoke, listener) {
            (0, InstalledItemListener::Click(listener)) => {
                listener.on_item_click(&parent, child, position, id)?;
                true
            }
            (1, InstalledItemListener::LongClick(listener)) => listener.on_item_long_click(&parent, child, position, id)?,
            (2, InstalledItemListener::Selection(listener)) => {
                listener.on_item_selected(&parent, child, position, id)?;
                true
            }
            (3, InstalledItemListener::Selection(listener)) => {
                listener.on_nothing_selected(&parent)?;
                true
            }
            _ => return Err(native_throwable_sdk::class_cast_message(None)),
        };
        handled.write(result);
        Ok(())
    }) })
}

/// # Safety
/// View and nullable listener reference borrow the original Looper.
// API: M:android.widget.AdapterView#setOnItemSelectedListener(android.widget.AdapterView.OnItemSelectedListener)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_set_on_item_selected_listener(
    view: &Reference,
    listener: *const ItemListener,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let listener = listener
                .as_ref()
                .map(foreign_selected_listener)
                .transpose()?;
            owner.base().set_on_item_selected_listener(listener);
            Ok(())
        })
    })
}

/// # Safety
/// View and its optional row are live on the original owner through dispatch.
// API: M:android.widget.AdapterView#performItemClick(android.view.View,int,long)
#[no_mangle]
pub unsafe extern "C" fn native_list_view_sdk_perform_item_click(
    view: &Reference,
    row: *const Reference,
    position: i32,
    id: i64,
    handled: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_adapter_view(view, |owner| {
            let row = row
                .as_ref()
                .map(|reference| acquire_view_reference(reference))
                .transpose()?;
            if let Some(row) = &row {
                check_ui_owner(row.view())?;
            }
            handled.write(owner.perform_click(row.as_ref(), position, id)?);
            Ok(())
        })
    })
}

enum AdapterReceiver<'a> {
    List(&'a ListView),
    Spinner(&'a Spinner),
}

impl<'a> AdapterReceiver<'a> {
    fn base(&self) -> &'a AdapterView {
        match self {
            Self::List(list) => list.adapter_view(),
            Self::Spinner(spinner) => spinner.adapter_view(),
        }
    }

    fn set_empty_view(&self, empty: Option<&super::ViewReference>) -> Result<()> {
        match self {
            Self::List(list) => unsafe { list.adapter_view().set_empty_view(*list, empty) },
            Self::Spinner(spinner) => unsafe { spinner.adapter_view().set_empty_view(*spinner, empty) },
        }
    }

    fn selected_view(&self) -> Result<Option<super::ViewReference>> {
        match self {
            Self::List(list) => list.selected_view(),
            Self::Spinner(spinner) => spinner.selected_view(),
        }
    }

    fn item(&self, selected: bool, position: i32) -> Result<Option<super::super::AdapterItem>> {
        fn resolve(owner: &impl AdapterViewOwner, selected: bool, position: i32)
            -> Result<Option<super::super::AdapterItem>> {
            let base = owner.adapter_view();
            if selected { base.selected_item(owner) } else { base.item_at_position(owner, position) }
        }
        match self {
            Self::List(list) => resolve(*list, selected, position),
            Self::Spinner(spinner) => resolve(*spinner, selected, position),
        }
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        match self {
            Self::List(list) => list.adapter_view().item_id_at_position(*list, position),
            Self::Spinner(spinner) => spinner.adapter_view().item_id_at_position(*spinner, position),
        }
    }

    unsafe fn perform_click(&self, row: Option<&super::ViewReference>, position: i32, id: i64) -> Result<bool> {
        match self {
            Self::List(list) => unsafe { list.perform_list_click(row, position, id) },
            Self::Spinner(spinner) => unsafe { spinner.adapter_view().perform_item_click(row, position, id) },
        }
    }
}

unsafe fn with_adapter_view(
    view: *const Reference,
    operation: impl FnOnce(AdapterReceiver<'_>) -> Result<()>,
) -> Result<()> {
    let view = unsafe { acquire_view_reference(view)? };
    check_ui_owner(view.view())?;
    let allocation = view.allocation()?;
    if let Some(list) = allocation.list_view_superclass() {
        operation(AdapterReceiver::List(list))
    } else if let Some(spinner) = allocation.spinner_superclass() {
        operation(AdapterReceiver::Spinner(spinner))
    } else {
        Err(native_throwable_sdk::class_cast_message(None))
    }
}

unsafe fn with_list_view(
    view: *const Reference,
    operation: impl FnOnce(&ListView) -> Result<()>,
) -> Result<()> {
    unsafe { with_list_view_reference(view, true, operation) }
}

unsafe fn with_list_view_reference(
    view: *const Reference,
    require_owner: bool,
    operation: impl FnOnce(&ListView) -> Result<()>,
) -> Result<()> {
    let view = unsafe { acquire_view_reference(view)? };
    if require_owner {
        check_ui_owner(view.view())?;
    }
    let allocation = view.allocation()?;
    let list = allocation
        .list_view_superclass()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    operation(list)
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
