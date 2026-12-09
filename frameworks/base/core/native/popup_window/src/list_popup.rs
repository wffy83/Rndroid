// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! ListPopupWindow's list, adapter observation, and original PopupWindow sizing.
#[path = "list_popup/keyboard.rs"]
mod keyboard;
#[path = "list_popup/forwarding.rs"]
pub(super) mod forwarding;
#[path = "list_popup/prompt.rs"]
mod prompt;
#[path = "list_popup/queue.rs"]
mod queue;
#[path = "list_popup_sdk.rs"]
pub(super) mod sdk;
#[path = "list_popup/selection.rs"]
mod selection;
use super::{
    attributes::{MATCH_PARENT, WRAP_CONTENT},
    ContextOwnership, PopupWindow, Result,
};
use crate::{
    native_adapter::{list_view::ListView, ItemClickListener, ItemSelectedListener, ListAdapter},
    native_database_observable::DataSetObserver,
    native_graphics_drawable::Insets,
    native_rect::Rect,
    native_view::{
        ConstructorResources, DrawableReference, MeasureSpec, ViewContext, ViewObject,
        ViewReference, ViewWeakBinding,
    },
};
use native_system_resources_client::XmlResourceParser;
use std::sync::{atomic::AtomicI32, Arc, Mutex, MutexGuard, PoisonError, Weak};

pub(super) mod menu;

const INPUT_METHOD_NEEDED: i32 = 1;
const INPUT_METHOD_NOT_NEEDED: i32 = 2;
const TYPE_APPLICATION_SUB_PANEL: i32 = 1002;
const INVALID_POSITION: i32 = -1;

#[derive(Clone)]
enum Anchor {
    /// Anchor View / weak / resolve the source without retaining its drag listener / replaced or popup drop.
    /// The standalone SDK handle retains the anchor independently.
    Hierarchy(ViewWeakBinding),
    /// Menu anchor or parent row / shared / position the menu window / replaced or presenter drop.
    Menu(ViewReference),
}

enum DropDownKind {
    List,
    /// Menu hover listener / weak / forward entry and exit events / replaced or presenter drop.
    Menu(Option<Weak<dyn crate::native_adapter::list_view::MenuHoverListener>>),
}

struct Fields {
    kind: DropDownKind,
    /// Data observer / shared / refit or close on adapter changes / unregistered on adapter replacement or popup drop.
    observer: Option<Arc<dyn DataSetObserver>>,
    /// ListAdapter / shared / supply rows to each dropdown list / replaced or popup drop.
    adapter: Option<Arc<dyn ListAdapter>>,
    /// Source View binding / owned / resolve the current anchor / replaced or popup drop.
    anchor: Option<Anchor>,
    /// DropDownListView / owned / measure, display and handle rows / dismiss or failed content construction.
    list: Option<Arc<ListView>>,
    /// Prompt View / shared / reuse the optional header or footer / replaced or popup drop.
    prompt: Option<ViewReference>,
    prompt_position: i32,
    /// Selector Drawable / shared / configure each dropdown list / replaced or popup drop.
    selector: Option<DrawableReference>,
    /// Click listener / shared / dispatch clicks through the popup and resident list / replaced or popup drop.
    item_click: Option<Arc<dyn ItemClickListener>>,
    /// Selection listener / shared / configure each new dropdown list / replaced or popup drop.
    item_selected: Option<Arc<dyn ItemSelectedListener>>,
    dimensions: [i32; 2],
    offsets: [i32; 2],
    vertical_offset_set: bool,
    gravity: i32,
    layout_type: i32,
    modal: bool,
    ignore_outside_touch: bool,
    always_visible: bool,
    overlap_anchor: Option<bool>,
    epicenter: Option<Rect>,
    /// Show task / shared with Handler messages / reopen after anchor layout / replaced on content build or popup drop.
    show_action: Option<Arc<queue::PopupAction>>,
    expand_maximum: i32,
}

pub(crate) struct ListPopupWindow {
    /// This list popup / weak / give observer and Handler callbacks their original receiver / popup drop.
    same: Weak<Self>,
    key_target: native_handler_runtime::ObjectToken,
    /// Handler and reusable tasks / owned / show, resize and hide selection / release queued work on popup drop.
    handler: queue::PopupActions,
    /// Context / shared / resolve theme and measurements / popup drop.
    context: Arc<dyn ViewContext>,
    /// PopupWindow / owned / own visible content and its window / popup drop.
    popup: Arc<PopupWindow>,
    fields: Mutex<Fields>,
}

impl ListPopupWindow {
    pub(crate) unsafe fn new(
        context: Arc<dyn ViewContext>,
        parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
    ) -> Result<Arc<Self>> {
        unsafe { Self::new_with_kind(context, parser, style, DropDownKind::List, ContextOwnership::Standalone) }
    }

    pub(crate) unsafe fn for_spinner(
        context: Arc<dyn ViewContext>,
        parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
    ) -> Result<Arc<Self>> {
        unsafe { Self::new_with_kind(context, parser, style, DropDownKind::List, ContextOwnership::SpinnerMember) }
    }

    unsafe fn new_with_kind(
        context: Arc<dyn ViewContext>,
        mut parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
        kind: DropDownKind,
        ownership: ContextOwnership,
    ) -> Result<Arc<Self>> {
        let handler = queue::PopupActions::handler()?;
        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = if let Some(parser) = parser.as_deref_mut() {
            theme.obtain_styled_attributes_xml_classified(
                parser,
                &super::r::LISTPOPUPWINDOW,
                style[0],
                style[1],
            )?
        } else {
            theme.obtain_styled_attributes_null_classified(
                &super::r::LISTPOPUPWINDOW,
                style[0],
                style[1],
            )?
        };
        let offsets = [
            attributes.get_dimension_pixel_offset(
                super::r::LISTPOPUPWINDOW_DROPDOWNHORIZONTALOFFSET,
                0,
            )?,
            attributes
                .get_dimension_pixel_offset(super::r::LISTPOPUPWINDOW_DROPDOWNVERTICALOFFSET, 0)?,
        ];
        attributes.recycle_classified()?;
        let popup = unsafe { PopupWindow::new_styled(context.clone(), parser, style, ownership)? };
        popup.state().options.input_method_mode = INPUT_METHOD_NEEDED;
        Ok(Arc::new_cyclic(|same| Self {
            same: same.clone(),
            key_target: native_handler_runtime::ObjectToken::new(),
            handler: queue::PopupActions::new(handler, same.clone()),
            context,
            popup,
            fields: Mutex::new(Fields {
                kind,
                observer: None,
                adapter: None,
                anchor: None,
                list: None,
                prompt: None,
                prompt_position: 0,
                selector: None,
                item_click: None,
                item_selected: None,
                dimensions: [WRAP_CONTENT; 2],
                offsets,
                vertical_offset_set: offsets[1] != 0,
                gravity: 0,
                layout_type: TYPE_APPLICATION_SUB_PANEL,
                modal: false,
                ignore_outside_touch: false,
                always_visible: false,
                overlap_anchor: None,
                epicenter: None,
                show_action: None,
                expand_maximum: i32::MAX,
            }),
        }))
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_showing(&self) -> bool { self.popup.is_showing() }

    /// Original AutoCompleteTextView option, applied on the next show or update.
    #[allow(dead_code, reason = "Framework-private option used by AutoCompleteTextView")]
    pub(crate) fn set_force_ignore_outside_touch(&self, ignore: bool) {
        self.fields().ignore_outside_touch = ignore;
    }

    /// Original AutoCompleteTextView option to use all available dropdown height.
    #[allow(dead_code, reason = "Framework-private option used by AutoCompleteTextView")]
    pub(crate) fn set_drop_down_always_visible(&self, visible: bool) {
        self.fields().always_visible = visible;
    }

    #[allow(dead_code, reason = "Framework-private option queried by AutoCompleteTextView")]
    pub(crate) fn is_drop_down_always_visible(&self) -> bool {
        self.fields().always_visible
    }

    pub(crate) fn set_overlap_anchor(&self, overlap: bool) {
        self.fields().overlap_anchor = Some(overlap);
    }

    /// Original limit for expanding the list when it is touched.
    #[allow(dead_code, reason = "Framework-private option used by AutoCompleteTextView")]
    pub(crate) fn set_list_item_expand_max(&self, max: i32) {
        self.fields().expand_maximum = max;
    }

    pub(crate) unsafe fn configure_spinner(&self, selector: Option<DrawableReference>, background: Option<DrawableReference>,
        click: Arc<dyn ItemClickListener>) -> Result<()> {
        {
            let mut fields = self.fields();
            fields.modal = true;
            fields.selector = selector;
            fields.item_click = Some(click);
        }
        self.popup.state().options.focusable = true;
        unsafe { self.set_background(background) }
    }

    pub(crate) fn set_on_dismiss(&self, callback: Arc<super::DismissListener>) {
        let previous = self.popup.state().dismiss_listener.replace(callback);
        drop(previous);
    }

    pub(crate) fn width(&self) -> i32 { self.fields().dimensions[0] }

    pub(crate) fn offsets(&self) -> [i32; 2] {
        let fields = self.fields();
        [fields.offsets[0], if fields.vertical_offset_set { fields.offsets[1] } else { 0 }]
    }

    pub(crate) fn set_offset(&self, axis: usize, value: i32) {
        let mut fields = self.fields();
        fields.offsets[axis] = value;
        if axis == 1 { fields.vertical_offset_set = true; }
    }

    pub(crate) fn background(&self) -> Option<DrawableReference> { self.popup.state().background.clone() }

    pub(crate) unsafe fn set_background(&self, drawable: Option<DrawableReference>) -> Result<()> {
        unsafe { self.popup.set_background(drawable) }
    }

    pub(crate) fn disable_input_method(&self) {
        self.popup.state().options.input_method_mode = INPUT_METHOD_NOT_NEEDED;
    }

    pub(crate) fn set_anchor(&self, anchor: Option<&ViewReference>) {
        let anchor = anchor.map(|view| Anchor::Hierarchy(view.inward_binding().weak_binding()));
        let retired = std::mem::replace(&mut self.fields().anchor, anchor);
        drop(retired);
    }

    fn anchor(&self) -> Result<Option<ViewReference>> {
        let anchor = self.fields().anchor.clone();
        match anchor {
            Some(Anchor::Hierarchy(anchor)) => anchor.binding().map(|view| view.rooted()).transpose(),
            Some(Anchor::Menu(anchor)) => Ok(Some(anchor)),
            None => Ok(None),
        }
    }

    fn anchor_has_window_token(&self) -> bool {
        let anchor = self.fields().anchor.clone();
        match anchor {
            Some(Anchor::Hierarchy(anchor)) => anchor.binding()
                .is_some_and(|view| view.inherited_view().window_token().is_some()),
            Some(Anchor::Menu(anchor)) => anchor.view().window_token().is_some(),
            None => false,
        }
    }

    pub(crate) unsafe fn set_content_width(
        &self,
        width: i32,
    ) -> Result<()> {
        let background = self.popup.state().background.clone();
        let mut padding = Insets::default();
        if let Some(background) = background {
            unsafe {
                crate::native_view::with_drawable(&background, |drawable| {
                    drawable.get_padding(&mut padding)
                })?
            };
        }
        self.fields().dimensions[0] = width.wrapping_add(padding.left).wrapping_add(padding.right);
        Ok(())
    }

    pub(crate) fn set_adapter(&self, next: Option<Arc<dyn ListAdapter>>) -> Result<()> {
        let (observer, previous) = {
            let mut fields = self.fields();
            let previous = fields.adapter.clone();
            let observer = fields.observer.get_or_insert_with(|| Arc::new(Observer {
                popup: self.same.clone(),
                identity_hash: AtomicI32::new(0),
            }));
            (observer.clone(), previous)
        };
        if let Some(previous) = previous {
            previous.unregister_data_set_observer(Some(&observer))?;
        }
        let retired = std::mem::replace(&mut self.fields().adapter, next);
        drop(retired);
        let adapter = self.fields().adapter.clone();
        if let Some(adapter) = adapter {
            adapter.register_data_set_observer(Some(&observer))?;
        }
        let (list, adapter) = {
            let fields = self.fields();
            (fields.list.clone(), fields.adapter.clone())
        };
        if let Some(list) = list {
            list.bind_dropdown_adapter(adapter)?;
        }
        Ok(())
    }

    pub(crate) unsafe fn show(&self) -> Result<()> {
        self.popup.check_owner()?;
        let measured = unsafe { self.build_drop_down()? };
        let no_input = self.popup.state().options.input_method_mode == INPUT_METHOD_NOT_NEEDED;
        let (dimensions, offsets, layout_type, outside, gravity, overlap, epicenter) = {
            let fields = self.fields();
            (
                fields.dimensions,
                fields.offsets,
                fields.layout_type,
                !fields.ignore_outside_touch && !fields.always_visible,
                fields.gravity,
                fields.overlap_anchor,
                fields.epicenter,
            )
        };
        {
            let mut popup = self.popup.state();
            popup.options.allow_scrolling_anchor_parent = !no_input;
            popup.options.window_type = layout_type;
        }
        let anchor = self.anchor()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let showing = self.popup.is_showing();
        if showing && !anchor.view().is_attached_to_window() {
            return Ok(());
        }
        let [width, height] = dimensions;
        let width_spec = if width == WRAP_CONTENT {
            anchor.view().width()
        } else {
            width
        };
        let height_spec =
            if height == WRAP_CONTENT || (showing && height == MATCH_PARENT && no_input) {
                measured
            } else {
                height
            };
        if showing {
            {
                let mut popup = self.popup.state();
                if height == MATCH_PARENT {
                    popup.options.dimensions = [
                        if width == MATCH_PARENT {
                            MATCH_PARENT
                        } else {
                            0
                        },
                        if no_input { 0 } else { MATCH_PARENT },
                    ];
                }
                popup.options.outside_touchable = outside;
            }
            unsafe {
                self.popup.update_anchor(
                    &anchor,
                    Some(offsets),
                    [width_spec.max(-1), height_spec.max(-1)],
                )?
            };
        } else {
            // Measuring an adapter row or the prompt can dismiss this popup.
            // Load the current list before attaching its content to WMS.
            self.require_list()?;
            {
                let mut popup = self.popup.state();
                popup.options.dimensions = [width_spec, height_spec];
                popup.options.clip_to_screen = true;
                popup.options.outside_touchable = outside;
                popup.epicenter = epicenter;
                popup.touch_interceptor.get_or_insert_with(||
                    Arc::new(queue::PopupTouchInterceptor(self.same.clone())));
            }
            if let Some(overlap) = overlap {
                self.popup.state().options.overlap_anchor = overlap;
            }
            unsafe { self.popup.show_as_dropdown(&anchor, gravity, offsets)? };
            self.require_list()?.select_dropdown_item(INVALID_POSITION)?;
        }
        let content = self.popup.state().content.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { content.allocation()?.restore_default_focus()? };
        if !showing {
            let modal = self.fields().modal;
            if !modal || self.require_list()?.is_in_touch_mode()? {
                self.clear_list_selection()?;
            }
            if !self.fields().modal {
                self.handler.hide_selector()?;
            }
        }
        Ok(())
    }

    unsafe fn install_drop_down_content(&self, modal: bool, is_menu: bool) -> Result<i32> {
        let attempt = queue::PopupAction::show(self.same.clone());
        let retired = self.fields().show_action.replace(attempt.clone());
        drop(retired);
        let installed = (|| {
            let list = if is_menu {
                unsafe { self.menu_dropdown(!modal)? }
            } else {
                unsafe {
                    ListView::new_dropdown(self.context.clone(), &ConstructorResources::framework(), !modal)?
                }
            };
            // Publish the original list before the adapter or a View can call back.
            let retired = self.fields().list.replace(list);
            drop(retired);
            let selector = self.fields().selector.clone();
            if let Some(selector) = selector {
                unsafe { self.require_list()?.set_dropdown_selector(selector)? };
            }
            let adapter = self.fields().adapter.clone();
            self.require_list()?.bind_dropdown_adapter(adapter)?;
            let list = self.require_list()?;
            let click = self.fields().item_click.clone();
            list.set_dropdown_item_click_listener(click);
            unsafe {
                self.require_list()?.inherited_view().set_focusable(1)?;
                self.require_list()?.inherited_view().set_focusable_in_touch_mode(true)?;
            }
            self.install_selection_visibility()?;
            unsafe {
                self.require_list()?.replace_scroll_listener(Some(Arc::new(queue::PopupScroll(
                    self.same.clone(),
                ))))?
            };
            let selected = self.fields().item_selected.clone();
            if let Some(selected) = selected {
                self.require_list()?.set_dropdown_item_selected_listener(selected);
            }
            unsafe { self.install_popup_content(&self.require_list()?) }
        })();
        if installed.is_err() && !self.popup.is_showing() {
            let retired = {
                let mut fields = self.fields();
                if fields.show_action.as_ref().is_some_and(|action| Arc::ptr_eq(action, &attempt)) {
                    Some((fields.list.take(), fields.show_action.take()))
                } else {
                    None
                }
            };
            if let Some(retired) = retired {
                self.handler.cancel(&attempt);
                let content = self.popup.state().content.take();
                drop(content);
                drop(retired);
            }
        }
        installed
    }

    unsafe fn build_drop_down(&self) -> Result<i32> {
        let (create_list, modal, is_menu) = {
            let fields = self.fields();
            (fields.list.is_none(), fields.modal, matches!(fields.kind, DropDownKind::Menu(_)))
        };
        let prompt_height = if create_list {
            unsafe { self.install_drop_down_content(modal, is_menu)? }
        } else {
            self.prompt_height()?
        };

        let background = self.popup.state().background.clone();
        let mut padding = Insets::default();
        if let Some(background) = background {
            unsafe {
                crate::native_view::with_drawable(&background, |drawable| {
                    drawable.get_padding(&mut padding)
                })?
            };
            let mut fields = self.fields();
            if !fields.vertical_offset_set {
                fields.offsets[1] = padding.top.wrapping_neg();
            }
        }
        let ignore_bottom = self.popup.state().options.input_method_mode == INPUT_METHOD_NOT_NEEDED;
        let anchor = self.anchor()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let vertical = self.fields().offsets[1];
        let maximum = unsafe {
            self.popup
                .maximum_height(&anchor, vertical, ignore_bottom)?
        };
        let background_height = padding.top.wrapping_add(padding.bottom);
        let (width, height, always_visible) = {
            let fields = self.fields();
            (fields.dimensions[0], fields.dimensions[1], fields.always_visible)
        };
        if always_visible || height == MATCH_PARENT {
            return Ok(maximum.wrapping_add(background_height));
        }
        let width_spec = if matches!(width, WRAP_CONTENT | MATCH_PARENT) {
            let resources = unsafe { self.context.view_resources()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            let width_pixels = metrics.fields().width_pixels;
            let mode = if width == WRAP_CONTENT {
                MeasureSpec::AT_MOST
            } else {
                MeasureSpec::EXACTLY
            };
            MeasureSpec::make(
                width_pixels.wrapping_sub(padding.left.wrapping_add(padding.right)),
                mode,
            )
        } else {
            MeasureSpec::make(width, MeasureSpec::EXACTLY)
        };
        let mut children = unsafe {
            self.require_list()?.measure_dropdown_children(width_spec, maximum.wrapping_sub(prompt_height))?
        };
        if children > 0 {
            let [_, top, _, bottom] = self.require_list()?.inherited_view().padding();
            children = children
                .wrapping_add(background_height)
                .wrapping_add(top.wrapping_add(bottom));
        }
        Ok(children.wrapping_add(prompt_height))
    }

    pub(crate) unsafe fn dismiss(&self) -> Result<()> {
        let dismissed = unsafe { self.popup.dismiss() };
        if self.popup.is_showing() || (dismissed.is_err() && self.popup.check_owner().is_err()) {
            return dismissed;
        }
        let prompt = unsafe { self.remove_prompt_view() };
        let content = unsafe { self.popup.set_content(None) };
        // A dismissal or detach callback can open a fresh window. Retire only
        // the detached list and its resize task, even when a listener failed.
        if !self.popup.is_showing() {
            let retired = self.fields().list.take();
            self.handler.cancel_resize();
            drop(retired);
        }
        dismissed.and(prompt).and(content)
    }

    /// Original hidden entry: clear the configured exit transition before dismissal.
    #[allow(dead_code, reason = "Framework-private ListPopupWindow API has no current caller")]
    pub(crate) unsafe fn dismiss_immediate(&self) -> Result<()> {
        self.popup.check_owner()?;
        let exit = self.popup.state().exit_transition.take();
        drop(exit);
        unsafe { self.dismiss() }
    }
}

impl Drop for ListPopupWindow {
    fn drop(&mut self) {
        let fields = self
            .fields
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let (Some(adapter), Some(observer)) = (fields.adapter.take(), fields.observer.as_ref()) {
            // A shared adapter may outlive this Window and all its Views.
            let _ = adapter.unregister_data_set_observer(Some(observer));
        }
    }
}

struct Observer {
    /// ListPopupWindow / weak / forward adapter notifications / popup drop.
    popup: Weak<ListPopupWindow>,
    identity_hash: AtomicI32,
}

impl DataSetObserver for Observer {
    fn on_changed(&self) -> Result<()> {
        if let Some(popup) = self
            .popup
            .upgrade()
            .filter(|popup| popup.popup.is_showing())
        {
            unsafe { popup.show()? };
        }
        Ok(())
    }

    fn on_invalidated(&self) -> Result<()> {
        if let Some(popup) = self.popup.upgrade() {
            unsafe { popup.dismiss()? };
        }
        Ok(())
    }

    fn object_to_string(&self) -> Result<Option<Vec<u16>>> {
        let class = "android.widget.ListPopupWindow$PopupDataSetObserver";
        let hash = crate::native_java_lang_object::identity_hash_code(&self.identity_hash);
        crate::native_java_lang_object::default_to_string(class, hash)
            .map(Some)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
}
