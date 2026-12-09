// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CascadingMenuPopup keeps one window per showing menu, in parent-to-child order.
use super::{
    adapter::{MenuAdapter, MenuRows},
    popup::{
        self, lock, popup_presenter_methods, AnchorWatch, Dismiss, Options, PopupCallbacks,
        PresenterCallback,
    },
    popup_helper::MenuPopupHelper,
    r, MenuBuilder, MenuItem, Presenter, Result,
};
use crate::{
    native_adapter::{
        list_view::{ListView, MenuHoverListener},
        BaseAdapterOverrides, ListAdapter,
    },
    native_handler_runtime_owner::{Handler, Looper, uptime_millis},
    native_message::{obtain_with_callback, RustMessageCallback},
    native_popup_window::MenuPopupWindow,
    native_view::{ViewContext, ViewObject, ViewReference},
};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, Mutex, Weak};

const SUBMENU_TIMEOUT_MS: u64 = 200;

#[derive(Clone)]
struct Showing {
    /// MenuPopupWindow / owned / display one level of the cascade / level closes.
    window: MenuPopupWindow,
    /// MenuBuilder / shared / identify the shown level and its children / level closes.
    menu: Arc<MenuBuilder>,
    right: bool,
}

struct Fields {
    /// Anchor View / shared / position new menu windows / replacement or presenter drop.
    anchor: ViewReference,
    /// Showing anchor / shared / resolve the visible frame and observe layout / chain closes.
    shown_anchor: Option<ViewReference>,
    options: Options,
    gravity: i32,
    force_icon: bool,
    initial_right: bool,
    immediate_close: bool,
    /// Menus / shared / retain the presenters' input before show / first successful show or presenter drop.
    pending: Vec<Arc<MenuBuilder>>,
    pending_revision: u32,
    /// Attached levels / owned / order placement and retirement from root to leaf / corresponding dismissal.
    showing: Vec<Showing>,
    showing_revision: u32,
    /// Presenter callback / shared / notify opening and closure / replacement or presenter drop.
    callback: Option<Arc<dyn PresenterCallback>>,
    /// Dismiss listener / shared / release the helper after the last window closes / replacement or presenter drop.
    dismiss: Option<Arc<Dismiss>>,
    /// Hover menu / shared / cancel only the pending operation for this level / exit, replacement or dispatch.
    hover: Option<(Arc<MenuBuilder>, CallbackToken)>,
}

impl Fields {
    fn shows_root(&self, root: &MenuPopupWindow) -> bool {
        self.showing.first().is_some_and(|info| {
            info.window.same_instance(root) && info.window.is_showing()
        })
    }

    fn last_position_right(&self) -> bool {
        self.showing.last().map_or(self.initial_right, |last| last.right)
    }

    fn remove_showing(&mut self, index: usize) -> Showing {
        let removed = self.showing.remove(index);
        self.showing_revision = self.showing_revision.wrapping_add(1);
        removed
    }
}

pub(super) struct CascadingMenuPopup {
    /// This presenter / weak / resume window and hover callbacks / presenter drop.
    same: Weak<Self>,
    /// MenuPopupHelper / weak / bind the attached chain to its external owner / helper drop.
    owner: Weak<MenuPopupHelper>,
    /// Context / shared / resolve menu resources and windows / presenter drop.
    context: Arc<dyn ViewContext>,
    style: [u32; 2],
    overflow_only: bool,
    maximum_width: i32,
    row: u32,
    /// Handler / owned / deliver hover work on the creating Looper / presenter drop.
    handler: Handler,
    /// Anchor registration / owned / observe the attached menu chain / final dismissal.
    watch: Arc<AnchorWatch>,
    /// Listener callbacks / shared / route layout and key events / window and registration retirement.
    callbacks: Arc<PopupCallbacks>,
    fields: Mutex<Fields>,
}

impl CascadingMenuPopup {
    pub(super) unsafe fn new(
        owner: Weak<MenuPopupHelper>,
        context: Arc<dyn ViewContext>,
        anchor: ViewReference,
        style: [u32; 2],
        overflow_only: bool,
    ) -> Result<Arc<Self>> {
        let right = anchor.view().layout_direction()? != 1;
        let maximum_width = unsafe { popup::menu_max_width(context.as_ref())? };
        let queue = Looper::current_queue();
        let handler = Handler::new_on_queue(queue.as_ref()).map_err(|failure| unsafe {
            CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle())
        })?;
        let new_menu = crate::native_activity_thread_package_manager::get_int_core_setting(
            "text__enable_new_context_menu",
            0,
        )? != 0;
        let row = if new_menu {
            r::CASCADING_ITEM_MATERIAL
        } else {
            r::CASCADING_ITEM
        };
        Ok(Arc::new_cyclic(|same| Self {
            same: same.clone(),
            owner,
            context,
            style,
            overflow_only,
            maximum_width,
            row,
            handler,
            watch: Arc::new(AnchorWatch::default()),
            callbacks: Arc::new(PopupCallbacks::Cascading(same.clone())),
            fields: Mutex::new(Fields {
                anchor,
                shown_anchor: None,
                options: Options::default(),
                gravity: 0,
                force_icon: false,
                initial_right: right,
                immediate_close: false,
                pending: Vec::new(),
                pending_revision: 0,
                showing: Vec::new(),
                showing_revision: 0,
                callback: None,
                dismiss: None,
                hover: None,
            }),
        }))
    }

    pub(super) fn set_anchor(&self, anchor: ViewReference) -> Result<()> {
        let (retired, gravity) = {
            let mut fields = lock(&self.fields);
            if fields.anchor.same_instance(&anchor) {
                return Ok(());
            }
            (std::mem::replace(&mut fields.anchor, anchor.clone()), fields.options.gravity)
        };
        drop(retired);
        let rtl = anchor.view().layout_direction()? == 1;
        lock(&self.fields).gravity = crate::native_view_gravity::absolute(gravity, rtl);
        Ok(())
    }

    pub(super) fn set_gravity(&self, gravity: i32) -> Result<()> {
        let anchor = {
            let mut fields = lock(&self.fields);
            if fields.options.gravity == gravity {
                return Ok(());
            }
            fields.options.gravity = gravity;
            fields.anchor.clone()
        };
        let rtl = anchor.view().layout_direction()? == 1;
        lock(&self.fields).gravity = crate::native_view_gravity::absolute(gravity, rtl);
        Ok(())
    }

    pub(super) fn update_options(&self, update: impl FnOnce(&mut Options)) {
        update(&mut lock(&self.fields).options);
    }

    pub(super) fn set_force_show_icon(&self, force: bool) {
        lock(&self.fields).force_icon = force;
    }

    pub(super) fn set_dismiss(&self, callback: Arc<Dismiss>) {
        let retired = lock(&self.fields).dismiss.replace(callback);
        drop(retired);
    }

    pub(super) fn set_callback(&self, callback: Option<Arc<dyn PresenterCallback>>) {
        let retired = std::mem::replace(&mut lock(&self.fields).callback, callback);
        drop(retired);
    }

    pub(super) fn is_showing(&self) -> bool {
        lock(&self.fields)
            .showing
            .first()
            .is_some_and(|info| info.window.is_showing())
    }

    pub(super) fn list(&self) -> Option<Arc<ListView>> {
        lock(&self.fields)
            .showing
            .last()
            .and_then(|info| info.window.list())
    }

    pub(super) fn add_menu(self: &Arc<Self>, menu: Arc<MenuBuilder>) -> Result<()> {
        let registration: Arc<dyn Presenter> = self.clone();
        menu.add_presenter(&registration, &self.context)?;
        let mut fields = lock(&self.fields);
        fields.pending.push(menu);
        fields.pending_revision = fields.pending_revision.wrapping_add(1);
        Ok(())
    }

    pub(super) unsafe fn show(self: &Arc<Self>) -> Result<()> {
        if self.is_showing() {
            return Ok(());
        }
        let result = (|| {
            let expected = lock(&self.fields).pending_revision;
            let mut index = 0;
            loop {
                let menu = {
                    let fields = lock(&self.fields);
                    if index == fields.pending.len() {
                        break;
                    }
                    if fields.pending_revision != expected {
                        return Err(native_throwable_sdk::concurrent_modification_failure());
                    }
                    fields.pending.get(index).cloned()
                        .ok_or_else(native_throwable_sdk::concurrent_modification_failure)?
                };
                unsafe { self.show_menu(menu, None)? };
                index += 1;
            }
            let retired = {
                let mut fields = lock(&self.fields);
                fields.pending_revision = fields.pending_revision.wrapping_add(1);
                std::mem::take(&mut fields.pending)
            };
            drop(retired);
            let anchor = {
                let mut fields = lock(&self.fields);
                let anchor = fields.anchor.clone();
                fields.shown_anchor = Some(anchor.clone());
                anchor
            };
            unsafe { self.watch.install(&anchor, &self.callbacks) }
        })();
        if result.is_err() {
            let _ = unsafe { self.dismiss() };
        }
        result
    }

    unsafe fn show_menu(
        self: &Arc<Self>,
        menu: Arc<MenuBuilder>,
        root: Option<&MenuPopupWindow>,
    ) -> Result<bool> {
        let inflater = unsafe { popup::inflater(self.context.as_ref())? };
        let adapter = MenuAdapter::new_menu_adapter(
            menu.clone(),
            inflater.clone(),
            self.overflow_only,
            self.row,
        )?;
        if self.is_showing() {
            adapter.set_force_show_icon(unsafe { popup::should_preserve_icon_spacing(&menu)? });
        } else if lock(&self.fields).force_icon {
            adapter.set_force_show_icon(true);
        }
        let width = unsafe {
            popup::measure_individual_menu_width(
                adapter.as_ref(),
                None,
                &self.context,
                self.maximum_width,
            )?
        };
        let window = unsafe { MenuPopupWindow::new(self.context.clone(), None, self.style)? };
        window.retain_owner_on_show(&self.owner);
        let hover: Arc<dyn MenuHoverListener> = self.clone();
        window.set_hover_listener(Some(Arc::downgrade(&hover)));
        popup::install_click(&window);
        let owner = self.same.clone();
        window.set_on_dismiss(Some(Arc::new(move || {
            if let Some(owner) = owner.upgrade() {
                owner.on_dismiss()?;
            }
            Ok(())
        })));
        let anchor = lock(&self.fields).anchor.clone();
        window.set_anchor(Some(anchor));
        window.set_modal(true);
        window.set_input_method_not_needed();
        let binding: Arc<dyn ListAdapter> = adapter.clone();
        window.set_adapter(binding)?;
        unsafe { window.set_content_width(width)? };
        let (parent, gravity) = {
            let fields = lock(&self.fields);
            (fields.showing.last().cloned(), fields.gravity)
        };
        window.set_dropdown_gravity(gravity);

        let parent_row = parent
            .as_ref()
            .map(|parent| Self::parent_row(parent, &menu))
            .transpose()?
            .flatten();
        let right = if let Some(row) = parent_row {
            window.set_anchor(Some(row.clone()));
            window.set_touch_modal(false);
            window.set_enter_transition(None);
            let right = unsafe { self.next_position(width)? };
            let gravity = lock(&self.fields).gravity;
            let row_width = row.view().width();
            let x_offset = match (gravity & 5 == 5, right) {
                (true, true) => width,
                (true, false) => row_width.wrapping_neg(),
                (false, true) => row_width,
                (false, false) => width.wrapping_neg(),
            };
            window.set_horizontal_offset(x_offset);
            window.set_overlap_anchor(true);
            window.set_vertical_offset(0);
            right
        } else {
            let options = lock(&self.fields).options.clone();
            if let Some([x, y]) = options.offsets {
                window.set_horizontal_offset(x);
                window.set_vertical_offset(y);
            }
            window.set_epicenter(options.epicenter);
            lock(&self.fields).last_position_right()
        };
        {
            let mut fields = lock(&self.fields);
            // App visibility and row measurement can dismiss the cascade.
            if root.is_some_and(|root| !fields.shows_root(root)) {
                return Ok(false);
            }
            fields.showing.push(Showing {
                window: window.clone(),
                menu: menu.clone(),
                right,
            });
            fields.showing_revision = fields.showing_revision.wrapping_add(1);
        }
        let result = unsafe {
            self.show_window(&window, parent.is_none(), &menu, &inflater)
        };
        if result.is_err() {
            let remove = {
                let mut fields = lock(&self.fields);
                fields
                    .showing
                    .iter()
                    .position(|info| info.window.same_instance(&window))
                    .map(|index| fields.remove_showing(index))
            };
            // Opening failure is not the normal dismissal of a shown menu.
            // Leave the pending menu's presenter registered for a retry.
            window.set_on_dismiss(None);
            let _ = unsafe { window.dismiss() };
            drop(remove);
        }
        result.map(|()| window.is_showing())
    }

    unsafe fn show_window(
        &self,
        window: &MenuPopupWindow,
        is_root: bool,
        menu: &MenuBuilder,
        inflater: &crate::native_layout_inflater::LayoutInflaterReference,
    ) -> Result<()> {
        unsafe { window.show()? };
        let list = window
            .list()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        list.inherited_view()
            .set_framework_key_listener(self.callbacks.clone());
        let show_title = lock(&self.fields).options.title;
        if is_root && show_title && menu.header_title().is_some() {
            unsafe {
                popup::add_title(&list, menu, inflater, true)?;
                window.show()?;
            }
        }
        Ok(())
    }

    fn parent_row(info: &Showing, submenu: &MenuBuilder) -> Result<Option<ViewReference>> {
        let mut owner = None;
        for index in 0..info.menu.size() {
            let item = info.menu.item(index as i32)?;
            if item.submenu().is_some_and(|child| std::ptr::eq(child.as_ref(), submenu)) {
                owner = Some(item);
                break;
            }
        }
        let Some(item) = owner else {
            return Ok(None);
        };
        let list = info
            .window
            .list()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let adapter = list
            .dropdown_adapter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let headers = adapter.header_view_adapter().map_or(0, |wrapper| wrapper.headers_count());
        let (_, menu) = MenuRows::from_popup_adapter(adapter.as_ref())?;
        for index in 0..menu.count()? {
            if Arc::ptr_eq(&item, &menu.menu_item(index)?) {
                return list.dropdown_row(index.wrapping_add(headers));
            }
        }
        Ok(None)
    }

    unsafe fn next_position(&self, width: i32) -> Result<bool> {
        let window = lock(&self.fields).showing.last().map(|info| info.window.clone())
            .ok_or_else(|| MenuBuilder::index_failure((-1, 0)))?;
        let list = window
            .list()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = list.inherited_view();
        let mut location = [0, 0];
        unsafe { view.location_on_screen(Some(&mut location))? };
        let anchor = lock(&self.fields).shown_anchor.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let frame = unsafe { anchor.view().window_display_frame(true)? };
        let right = lock(&self.fields).last_position_right();
        if right {
            Ok(location[0].wrapping_add(view.width()).wrapping_add(width) <= frame.right)
        } else {
            Ok(location[0].wrapping_sub(width) < 0)
        }
    }

    pub(super) fn global_layout(&self) -> Result<()> {
        if self.is_showing() {
            let (anchor, root) = {
                let fields = lock(&self.fields);
                (fields.shown_anchor.clone(), fields.showing.first().map(|info| info.window.clone()))
            };
            if root.as_ref().is_some_and(|window| !window.is_modal()) {
                if anchor
                    .map(|anchor| anchor.view().is_shown())
                    .transpose()?
                    .unwrap_or(false)
                {
                    self.for_each_showing_window(|window| unsafe { window.show() })?;
                } else {
                    unsafe { self.dismiss()? };
                }
            }
        }
        Ok(())
    }

    fn for_each_showing_window(&self, mut visit: impl FnMut(&MenuPopupWindow) -> Result<()>) -> Result<()> {
        let expected = lock(&self.fields).showing_revision;
        let mut index = 0;
        loop {
            let window = {
                let fields = lock(&self.fields);
                if index == fields.showing.len() { return Ok(()); }
                if fields.showing_revision != expected {
                    return Err(native_throwable_sdk::concurrent_modification_failure());
                }
                fields.showing.get(index).map(|info| info.window.clone())
                    .ok_or_else(native_throwable_sdk::concurrent_modification_failure)?
            };
            visit(&window)?;
            index += 1;
        }
    }

    pub(super) unsafe fn dismiss(&self) -> Result<()> {
        let windows: Vec<_> = lock(&self.fields).showing.iter()
            .rev().map(|info| info.window.clone()).collect();
        let mut closed = Ok(());
        for window in windows {
            if window.is_showing() {
                closed = closed.and(unsafe { window.dismiss() });
            }
        }
        closed
    }

    fn on_dismiss(&self) -> Result<()> {
        let released = lock(&self.fields)
            .showing
            .iter()
            .find(|info| !info.window.is_showing())
            .map(|info| info.menu.clone());
        if let Some(menu) = released {
            menu.close(false)?;
        }
        Ok(())
    }

    fn cancel_hover(&self, for_menu: Option<&Arc<MenuBuilder>>) {
        let canceled = {
            let mut fields = lock(&self.fields);
            if for_menu.is_some_and(|menu| {
                fields
                    .hover
                    .as_ref()
                    .is_none_or(|(held, _)| !Arc::ptr_eq(held, menu))
            }) {
                return;
            }
            fields.hover.take()
        };
        if let Some((_, token)) = canceled {
            let token = unsafe {
                crate::native_handler_runtime_owner::CallbackToken::from_raw(token.as_raw())
            };
            self.handler.remove_callbacks(token, None);
        }
    }
}

impl Presenter for CascadingMenuPopup {
    popup_presenter_methods!();

    fn update_menu_view(&self, _structure_changed: bool) -> Result<()> {
        self.for_each_showing_window(|window| {
            let list = window.list().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let adapter = list.dropdown_adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (adapter, _) = MenuRows::from_popup_adapter(adapter.as_ref())?;
            adapter.notify_base_data_set(false)
        })
    }

    fn submenu_selected(&self, submenu: &Arc<MenuBuilder>) -> Result<bool> {
        let (root, existing) = {
            let fields = lock(&self.fields);
            let Some(root) = fields.showing.first() else {
                return Ok(false);
            };
            let existing = fields.showing.iter().find(|info| Arc::ptr_eq(&info.menu, submenu));
            (root.window.clone(), existing.cloned())
        };
        if let Some(info) = existing {
            let list = info
                .window
                .list()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { list.request_focus(130, None)? };
            return Ok(true);
        }
        if !submenu.has_visible_items()? || !lock(&self.fields).shows_root(&root) {
            return Ok(false);
        }
        let same = self
            .same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let registration: Arc<dyn Presenter> = same.clone();
        submenu.add_presenter(&registration, &self.context)?;
        let opened = unsafe { same.show_menu(submenu.clone(), Some(&root)) };
        if !matches!(opened, Ok(true)) {
            submenu.remove_presenter(&registration);
            return opened;
        }
        let callback = lock(&self.fields).callback.clone();
        if let Some(callback) = callback {
            callback.submenu_opened(Some(submenu))?;
        }
        Ok(true)
    }

    fn close_menu(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        let (window, next) = {
            let fields = lock(&self.fields);
            let Some(index) = fields
                .showing
                .iter()
                .position(|info| std::ptr::eq(info.menu.as_ref(), menu))
            else {
                return Ok(());
            };
            (
                fields.showing[index].window.clone(),
                fields.showing.get(index + 1).cloned(),
            )
        };
        let descendants = if let Some(next) = next {
            let closed = next.menu.close(false);
            if closed.is_err() && lock(&self.fields).showing.iter().any(|info| info.window.same_instance(&next.window)) {
                // A child window which failed before retirement still needs its parent anchor.
                return closed;
            }
            closed
        } else {
            Ok(())
        };
        let (info, immediate) = {
            let mut fields = lock(&self.fields);
            let Some(index) = fields.showing.iter().position(|info| info.window.same_instance(&window)) else {
                return descendants;
            };
            (fields.remove_showing(index), fields.immediate_close)
        };
        self.cancel_hover(Some(&info.menu));
        if let Some(presenter) = self.same.upgrade() {
            let registration: Arc<dyn Presenter> = presenter;
            info.menu.remove_presenter(&registration);
        }
        if immediate {
            info.window.set_exit_transition(None);
            info.window.set_animation_style(0);
        }
        let removed = unsafe { info.window.dismiss() };
        let (empty, anchor) = {
            let fields = lock(&self.fields);
            (
                fields.showing.is_empty(),
                fields.anchor.clone(),
            )
        };
        let direction = if empty {
            anchor.view().layout_direction().map(|direction| {
                lock(&self.fields).initial_right = direction != 1;
            })
        } else {
            Ok(())
        };
        let closed = descendants.and(removed).and(direction);
        if empty {
            self.cancel_hover(None);
            let (callback, shown_anchor) = {
                let mut fields = lock(&self.fields);
                (fields.callback.clone(), fields.shown_anchor.take())
            };
            let notified = if closed.is_ok() {
                callback.map_or(Ok(()), |callback| callback.menu_closed(menu, true))
            } else {
                Ok(())
            };
            if !lock(&self.fields).showing.is_empty() {
                return closed.and(notified);
            }
            let unregistered = unsafe { self.watch.remove(shown_anchor.as_ref()) };
            let retired = closed.and(notified).and(unregistered);
            let dismiss = lock(&self.fields).dismiss.clone();
            let dismissed = dismiss.map_or(Ok(()), |dismiss| dismiss(retired.is_ok()));
            retired.and(dismissed)
        } else {
            let root_closed = if all {
                let root = lock(&self.fields)
                    .showing
                    .first()
                    .map(|root| root.menu.clone());
                root.map_or(Ok(()), |root| root.close(false))
            } else { Ok(()) };
            closed.and(root_closed)
        }
    }
}

impl MenuHoverListener for CascadingMenuPopup {
    fn enter(&self, menu: &Arc<MenuBuilder>, item: &Arc<MenuItem>) -> Result<()> {
        self.cancel_hover(None);
        let next = {
            let fields = lock(&self.fields);
            let Some(index) = fields
                .showing
                .iter()
                .position(|info| Arc::ptr_eq(&info.menu, menu))
            else {
                return Ok(());
            };
            fields.showing.get(index + 1).map(|info| info.menu.clone())
        };
        let token = CallbackToken::new();
        let callback = Arc::new(Hover {
            token,
            owner: self.same.clone(),
            menu: menu.clone(),
            item: item.clone(),
            next,
        });
        lock(&self.fields).hover = Some((menu.clone(), token));
        let deadline = uptime_millis().wrapping_add(SUBMENU_TIMEOUT_MS);
        let posted = obtain_with_callback(Some(callback)).send_at_time(&self.handler, deadline);
        if !matches!(posted, Ok(true)) {
            lock(&self.fields).hover.take();
        }
        posted.map(|_| ())
    }

    fn exit(&self, menu: &Arc<MenuBuilder>, _item: &Arc<MenuItem>) -> Result<()> {
        self.cancel_hover(Some(menu));
        Ok(())
    }
}

struct Hover {
    token: CallbackToken,
    /// Presenter / weak / act on a live cascade / cascade drop.
    owner: Weak<CascadingMenuPopup>,
    /// Host menu and item / shared / perform the hovered selection / queued callback retires.
    menu: Arc<MenuBuilder>,
    item: Arc<MenuItem>,
    /// Next menu / shared / close the previous submenu first / queued callback retires.
    next: Option<Arc<MenuBuilder>>,
}

impl RustMessageCallback for Hover {
    fn identity(&self) -> CallbackToken {
        self.token
    }

    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some(
            crate::native_view::declaration_name!(
                "com.android.internal.view.menu.CascadingMenuPopup$3$1"
            )
            .to_vec(),
        )
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        lock(&owner.fields).hover.take();
        if let Some(next) = &self.next {
            lock(&owner.fields).immediate_close = true;
            let close = next.close(false);
            lock(&owner.fields).immediate_close = false;
            close?;
        }
        if self.item.is_enabled() && self.item.has_submenu() {
            unsafe {
                self.menu
                    .perform_item_action(Some(self.item.clone()), None, 0)?
            };
        }
        Ok(())
    }
}

impl Drop for CascadingMenuPopup {
    fn drop(&mut self) {
        self.cancel_hover(None);
    }
}
