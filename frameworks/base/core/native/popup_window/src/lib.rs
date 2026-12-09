// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! Original PopupWindow window/anchor authority, using WindowManagerImpl and FrameLayout.
mod abi;
mod anchor;
mod attributes;
mod decor;
pub(crate) mod list_popup;
pub(crate) use list_popup::menu::MenuPopupWindow;
pub(crate) use list_popup::forwarding::{ActionItemPopup, ForwardingListener};
pub(crate) use list_popup::sdk::write_popup_forwarder;
mod placement;
mod sdk;
mod style;
mod transitions;
mod r {
    include!(concat!(env!("OUT_DIR"), "/popup_window_ids.rs"));
}

use crate::{
    native_rect::Rect,
    native_transition::Transition,
    native_view::{
        object_owner::check_ui_owner, with_drawable, DrawableReference, OnTouchListener, ViewContext, ViewReference,
        ViewWeakBinding,
    },
    native_view_root_impl::ActivityConfigCallbackBinding,
    native_window_manager_impl::{WindowManagerImpl, WindowManagerReference},
    native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference},
};
use anchor::{Anchor, Callbacks};
use attributes::Options;
use native_application_abi::SharedReference;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use std::sync::{atomic::Ordering::Relaxed, Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
type DismissListener = dyn Fn() -> Result<()> + Send + Sync;

struct ContextLease {
    context: Arc<dyn ViewContext>,
    source: Option<SharedReference>,
}

#[derive(Clone, Copy)]
enum ContextOwnership {
    Standalone,
    SpinnerMember,
}

impl ContextLease {
    fn new(context: Arc<dyn ViewContext>, ownership: ContextOwnership) -> Result<Self> {
        let source = match ownership {
            ContextOwnership::Standalone => Some(context.retained_context()?),
            // An outward Spinner or an active window roots this same Context.
            // Storing that root in the Spinner's own popup would retain its host tree.
            ContextOwnership::SpinnerMember => None,
        };
        Ok(Self { context, source })
    }

    fn manager(&self) -> Result<Option<PopupManager>> {
        self.context.window_manager_reference()?.as_ref().map(|reference| {
            // The original Context returned its owner-issued manager reference.
            let manager = unsafe { WindowManagerReference::from_sdk_reference(reference)? };
            Ok(if self.source.is_some() {
                PopupManager::Standalone(manager)
            } else {
                PopupManager::SpinnerMember {
                    manager: manager.owner(),
                    configuration: manager.activity_config_callback()
                        .map(|callback| callback.inward_binding()),
                }
            })
        }).transpose()
    }
}

#[derive(Clone)]
enum PopupManager {
    Standalone(WindowManagerReference),
    SpinnerMember {
        manager: Arc<WindowManagerImpl>,
        configuration: Option<ActivityConfigCallbackBinding>,
    },
}

impl PopupManager {
    fn root(self) -> Result<WindowManagerReference> {
        match self {
            Self::Standalone(manager) => Ok(manager),
            Self::SpinnerMember { manager, configuration } => {
                let callback = configuration.map(|binding| {
                    binding.retain().ok_or_else(native_throwable_sdk::null_pointer_failure)
                }).transpose()?;
                manager.reference(callback)
            }
        }
    }
}

#[derive(Clone)]
struct LiveWindow {
    decor: Weak<decor::Decor>,
    background: ViewWeakBinding,
    content_holder: ViewWeakBinding,
    params: WindowAttributesReference,
    inherits_direction: bool,
}

#[derive(Clone)]
struct Dismissal {
    window: Option<LiveWindow>,
    content_holder: Option<ViewWeakBinding>,
    content: Option<ViewWeakBinding>,
    manager: Option<WindowManagerReference>,
}

#[derive(Default)]
struct State {
    options: Options,
    menu_owner: Option<Weak<crate::native_menu::MenuPopupHelper>>,
    context: Option<Arc<ContextLease>>,
    manager: Option<PopupManager>,
    content: Option<ViewReference>,
    background: Option<DrawableReference>,
    directional_backgrounds: Option<[DrawableReference; 2]>,
    active: Option<LiveWindow>,
    anchor: Option<Anchor>,
    anchor_offset: [i32; 2],
    anchored_gravity: i32,
    showing: bool,
    dismissing: bool,
    dropdown: bool,
    gravity: i32,
    above_anchor: bool,
    dismiss_listener: Option<Arc<DismissListener>>,
    touch_interceptor: Option<Arc<dyn OnTouchListener>>,
    enter_transition: Option<Arc<Transition>>,
    exit_transition: Option<Arc<Transition>>,
    epicenter: Option<Rect>,
}

pub(crate) struct PopupWindow {
    same: Weak<Self>,
    owner: std::thread::ThreadId,
    object: ObjectToken,
    callbacks: Callbacks,
    state: Mutex<State>,
}

impl PopupWindow {
    fn allocate() -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            same: same.clone(),
            owner: std::thread::current().id(),
            object: ObjectToken::new(),
            callbacks: Callbacks::new(same),
            state: Mutex::new(State::default()),
        })
    }

    unsafe fn new(
        content: Option<ViewReference>,
        size: [i32; 2],
        focusable: bool,
    ) -> Result<Arc<Self>> {
        let popup = Self::allocate();
        if let Some(view) = &content {
            unsafe { popup.bind_context(view)? };
        }
        unsafe { popup.set_content(content)? };
        {
            let mut state = popup.state();
            state.options.dimensions = size;
            state.options.focusable = focusable;
        }
        Ok(popup)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check_owner(&self) -> Result<()> {
        if self.owner == std::thread::current().id() {
            Ok(())
        } else {
            Err(CallbackFailure::new(
                native_handler_runtime::LooperError::WrongThread,
            ))
        }
    }

    unsafe fn bind_context(&self, view: &ViewReference) -> Result<()> {
        let existing = self.state().context.clone();
        let context = match existing {
            Some(context) => context,
            None => {
                check_ui_owner(view.view())?;
                let context = view
                    .view()
                    .context()
                    .cloned()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let lease = Arc::new(ContextLease::new(context, ContextOwnership::Standalone)?);
                self.state().context = Some(lease.clone());
                lease
            }
        };
        if self.state().manager.is_none() {
            let manager = context.manager()?;
            self.state().manager = manager;
        }
        Ok(())
    }

    pub(crate) unsafe fn set_content(&self, content: Option<ViewReference>) -> Result<()> {
        let retired = {
            let mut state = self.state();
            if state.showing {
                return Ok(());
            }
            std::mem::replace(&mut state.content, content.clone())
        };
        drop(retired);
        if let Some(content) = &content {
            unsafe { self.bind_context(content)? };
        }
        let context = {
            let state = self.state();
            (!state.options.attached_in_decor_set)
                .then(|| state.context.clone())
                .flatten()
        };
        if let Some(context) = context {
            let enabled = context.context.application_target_sdk()? >= 22;
            let mut state = self.state();
            state.options.attached_in_decor = enabled;
            state.options.attached_in_decor_set = true;
        }
        Ok(())
    }

    pub(crate) fn is_showing(&self) -> bool {
        self.state().showing
    }
    fn is_above_anchor(&self) -> bool {
        self.state().above_anchor
    }
    fn touch_interceptor(&self) -> Option<Arc<dyn OnTouchListener>> {
        self.state().touch_interceptor.clone()
    }

    fn set_touch_interceptor(&self, listener: Option<Arc<dyn OnTouchListener>>) {
        let retired = std::mem::replace(&mut self.state().touch_interceptor, listener);
        drop(retired);
    }

    unsafe fn set_background(&self, background: Option<DrawableReference>) -> Result<()> {
        let retired = std::mem::replace(&mut self.state().background, background.clone());
        drop(retired);
        let Some(background) = background else { return Ok(()) };
        unsafe {
            with_drawable(&background, |drawable| {
                if !drawable.is_state_list_drawable()? {
                    return Ok(());
                }
                let above = drawable.state_drawable_index(&[r::STATE_ABOVE_ANCHOR])?;
                let below = (0..drawable.state_count()?).find(|index| Some(*index) != above);
                let variants = match (above, below) {
                    (Some(above), Some(below)) => {
                        let above = drawable.state_child(above)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let below = drawable.state_child(below)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        Some([below.into_drawable_reference(), above.into_drawable_reference()])
                    }
                    _ => None,
                };
                let retired = std::mem::replace(&mut self.state().directional_backgrounds, variants);
                drop(retired);
                Ok(())
            })
        }
    }

    pub(crate) unsafe fn show_at_location(
        &self,
        parent: &ViewReference,
        gravity: i32,
        offsets: [i32; 2],
    ) -> Result<()> {
        check_ui_owner(parent.view())?;
        unsafe { self.show(parent.view().window_token(), gravity, offsets, None) }
    }

    pub(crate) unsafe fn show_at_token(
        &self,
        token: Option<binder::SpIBinder>,
        gravity: i32,
        offsets: [i32; 2],
    ) -> Result<()> {
        self.show(token, gravity, offsets, None)
    }

    unsafe fn show_as_dropdown(
        &self,
        anchor: &ViewReference,
        gravity: i32,
        offsets: [i32; 2],
    ) -> Result<()> {
        check_ui_owner(anchor.view())?;
        unsafe { self.show(None, 0, offsets, Some((anchor, gravity))) }
    }

    unsafe fn show(
        &self,
        token: Option<binder::SpIBinder>,
        gravity: i32,
        offsets: [i32; 2],
        anchored: Option<(&ViewReference, i32)>,
    ) -> Result<()> {
        {
            let state = self.state();
            if state.showing || state.content.is_none() {
                return Ok(());
            }
        }
        unsafe { self.cancel_window_transitions()? };
        {
            let state = self.state();
            if state.showing || state.content.is_none() {
                return Ok(());
            }
        }
        if let Some((view, anchor_gravity)) = anchored {
            unsafe { self.attach_anchor(view, offsets, anchor_gravity)? };
        } else {
            self.detach_anchor()?;
        }
        let dropdown = anchored.is_some();
        {
            let mut state = self.state();
            state.showing = true;
            state.dropdown = dropdown;
            if !dropdown {
                state.gravity = gravity;
            }
        }
        let token = match anchored {
            Some((view, _)) => view.view().application_window_token(),
            None => token,
        };
        let gravity = self.computed_gravity();
        let flags = self.compute_flags(0)?;
        let title = format!("PopupWindow:{:x}", self.object.as_raw())
            .encode_utf16()
            .collect::<Vec<_>>();
        let (params, format) = {
            let (params, background) = {
                let state = self.state();
                let animation = animation_resource(state.options, state.dropdown, state.above_anchor);
                (
                    state.options.create_attributes(gravity, flags, animation, token, title.into()),
                    state.background.clone(),
                )
            };
            let format = background
                .as_ref()
                .map(|drawable| unsafe { with_drawable(drawable, |drawable| drawable.opacity()) })
                .transpose()?
                .unwrap_or(-3); // PixelFormat.TRANSLUCENT
            (params, format)
        };
        let attributes = params.attributes();
        attributes.format.store(format, Relaxed);
        let context = {
            let mut state = self.state();
            state.options.apply_initial_size(attributes);
            state.context.clone().filter(|_| state.content.is_some() && state.manager.is_some())
        };
        let Some(context) = context else {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                crate::native_view::declaration_name!(
                    "You must specify a valid content view by calling setContentView() before attempting to show the popup."
                ),
            )));
        };
        let resources = unsafe { context.context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let accessibility_title = unsafe {
            crate::native_system_resources::resources_text(&resources, r::DEFAULT_TITLE)?
        }.text().to_utf16()?;
        *attributes
            .accessibility_title
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(accessibility_title);

        unsafe { self.cancel_window_transitions()? };
        let (content, background, elevation) = {
            let state = self.state();
            let content = state.content.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (content, state.background.clone(), state.options.elevation)
        };
        let popup = self
            .same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let prepared = unsafe {
            decor::Decor::prepare(
                &popup,
                context.context.clone(),
                &content,
                background,
                elevation,
            )?
        };
        let window = LiveWindow {
            decor: Arc::downgrade(&prepared.decor),
            background: anchor::weak_view(&prepared.background)?,
            content_holder: anchor::weak_view(prepared.content_holder(&content))?,
            params,
            inherits_direction: content.view().raw_layout_direction() == 2,
        };
        self.state().active = Some(window.clone());
        let result = (|| {
            let attributes = window.params.attributes();
            attributes.set_surface_insets(unsafe { prepared.background.view().z()? }, true, true);
            if let Some((view, anchor_gravity)) = anchored {
                let dimensions = [
                    attributes.width.load(Relaxed),
                    attributes.height.load(Relaxed),
                ];
                let above = unsafe {
                    self.position(view, attributes, offsets, dimensions, anchor_gravity, true)?
                };
                unsafe { self.update_above_anchor(above, &window)? };
                attributes
                    .accessibility_id_of_anchor
                    .store(i64::from(view.view().accessibility_view_id()), Relaxed);
            } else {
                attributes.x.store(offsets[0], Relaxed);
                attributes.y.store(offsets[1], Relaxed);
            }
            let package = context.context.package_name()?.map(Into::into);
            *attributes
                .package_name
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = package;
            let inset_decor = self.state().options.layout_inset_decor;
            unsafe {
                prepared
                    .root
                    .view()
                    .set_flags(if inset_decor { 2 } else { 0 }, 2)?
            };
            let anchor = self.anchor()?;
            unsafe {
                self.apply_anchor_direction(&window, anchor.as_ref(), &prepared.root)?
            };
            let manager = self.state().manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let manager = manager.root()?;
            unsafe { manager.add_view(Some(&prepared.root), &window.params)? };
            let enter = {
                let state = self.state();
                state.active.as_ref()
                    .filter(|active| state.showing && active.params.same_instance(&window.params))
                    .and_then(|_| state.enter_transition.clone())
            };
            if let Some(enter) = enter {
                unsafe { prepared.decor.request_enter_transition(enter)? };
            }
            Ok(())
        })();
        if result.is_err()
            && prepared
                .root
                .view()
                .parent()
                .is_ok_and(|parent| parent.is_none())
        {
            // No registry owner can retain a failed window. Release the content
            // parent while both are still live, and let dismiss clear showing.
            let _ = unsafe { remove_content(prepared.content_holder(&content), &content) };
            let retired = self.state().active.take_if(|active| active.params.same_instance(&window.params));
            drop(retired);
        }
        result
    }

    fn computed_gravity(&self) -> i32 {
        let state = self.state();
        state.options.computed_gravity(state.gravity, state.dropdown)
    }

    fn compute_flags(&self, current: i32) -> Result<i32> {
        let (options, context) = {
            let state = self.state();
            (state.options, state.context.clone())
        };
        let flags = options.flags_before_split_touch(current);
        if let Some(split_touch) = options.split_touch {
            return Ok(options.flags_after_split_touch(flags, split_touch));
        }
        let Some(context) = context else {
            return Ok(options.flags_after_split_touch(flags, false));
        };
        let split_touch = context.context.application_target_sdk()? >= 11;
        Ok(self.state().options.flags_after_split_touch(flags, split_touch))
    }

    unsafe fn attach_anchor(
        &self,
        view: &ViewReference,
        offsets: [i32; 2],
        gravity: i32,
    ) -> Result<()> {
        self.detach_anchor()?;
        let next = unsafe { self.callbacks.attach(view)? };
        let mut state = self.state();
        state.anchor = Some(next);
        state.anchor_offset = offsets;
        state.anchored_gravity = gravity;
        Ok(())
    }

    fn detach_anchor(&self) -> Result<()> {
        let current = self.state().anchor.take();
        if let Some(anchor) = current {
            self.callbacks.detach(&anchor)?;
        }
        Ok(())
    }

    unsafe fn anchor_attachment_changed(&self, view: &ViewReference, attached: bool) -> Result<()> {
        let mut state = self.state();
        let Some(anchor) = state.anchor.as_mut().filter(|anchor| anchor.is_view(view)) else {
            return Ok(());
        };
        if !attached {
            self.callbacks.stop_observing_scroll(anchor.scroll_observer.as_ref())?;
            anchor.scroll_observer = None;
            return Ok(());
        }
        let needs_observer = anchor.scroll_observer.is_none();
        drop(state);
        if needs_observer {
            // A detached View can return a different floating observer. Register
            // on the actual window tree after attach and keep that exact identity.
            let observer = unsafe { self.callbacks.observe_scroll(view)? };
            let mut state = self.state();
            if let Some(anchor) = state.anchor.as_mut().filter(|anchor| anchor.is_view(view)) {
                anchor.scroll_observer = Some(observer);
            } else {
                drop(state);
                self.callbacks.stop_observing_scroll(Some(&observer))?;
            }
        }
        unsafe { self.align_to_anchor() }
    }

    fn anchor_root_detached(&self, root: &ViewReference) {
        if let Some(anchor) = self
            .state()
            .anchor
            .as_mut()
            .filter(|anchor| anchor.is_root(root))
        {
            anchor.root_attached = false;
        }
    }

    unsafe fn position(
        &self,
        anchor: &ViewReference,
        params: &WindowAttributes,
        offset: [i32; 2],
        size: [i32; 2],
        anchor_gravity: i32,
        allow_scroll: bool,
    ) -> Result<bool> {
        let (options, gravity, dropdown) = {
            let state = self.state();
            (state.options, state.gravity, state.dropdown)
        };
        let request = placement::Request {
            offset,
            dimensions: size,
            gravity: anchor_gravity,
            overlap_anchor: options.overlap_anchor,
            allow_scroll: allow_scroll && options.allow_scrolling_anchor_parent,
        };
        unsafe {
            placement::position(
                anchor,
                request,
                params,
                options.computed_gravity(gravity, dropdown),
                || {
                    let options = self.state().options;
                    (options.overlap_anchor, options.clip_to_screen)
                },
            )
        }
    }

    unsafe fn update_above_anchor(&self, above: bool, window: &LiveWindow) -> Result<()> {
        let (has_background, directional) = {
            let mut state = self.state();
            if state.above_anchor == above {
                return Ok(());
            }
            state.above_anchor = above;
            (
                state.background.is_some(),
                state
                    .directional_backgrounds
                    .as_ref()
                    .map(|variants| variants[usize::from(above)].clone()),
            )
        };
        if has_background {
            if let Some(view) = window.background.binding() {
                let view = view.rooted()?;
                if let Some(drawable) = directional {
                    unsafe { view.view().set_background_drawable(Some(drawable))? };
                } else {
                    unsafe { view.allocation()?.refresh_drawable_state()? };
                }
            }
        }
        Ok(())
    }

    unsafe fn apply_anchor_direction(
        &self,
        window: &LiveWindow,
        anchor: Option<&ViewReference>,
        root: &ViewReference,
    ) -> Result<()> {
        if window.inherits_direction {
            if let Some(anchor) = anchor {
                unsafe {
                    root.view()
                        .set_layout_direction(anchor.view().layout_direction()?)?
                };
            }
        }
        Ok(())
    }

    fn anchor(&self) -> Result<Option<ViewReference>> {
        let anchor = self.state().anchor.clone();
        match anchor {
            Some(anchor) => anchor.view(),
            None => Ok(None),
        }
    }

    unsafe fn align_to_anchor(&self) -> Result<()> {
        let (Some(anchor), Some(window), offset, gravity) = ({
            let state = self.state();
            (state.anchor.clone(), state.active.clone(), state.anchor_offset, state.anchored_gravity)
        }) else {
            return Ok(());
        };
        let Some(view) = anchor
            .view()?
            .filter(|view| view.view().is_attached_to_window())
        else {
            return Ok(());
        };
        let p = window.params.attributes();
        let above = unsafe {
            self.position(
                &view,
                p,
                offset,
                [p.width.load(Relaxed), p.height.load(Relaxed)],
                gravity,
                false,
            )?
        };
        unsafe {
            self.update_above_anchor(above, &window)?;
            self.update_position(Some([p.x.load(Relaxed), p.y.load(Relaxed)]), [-1; 2], true)
        }
    }

    unsafe fn update_anchor(
        &self,
        anchor: &ViewReference,
        offsets: Option<[i32; 2]>,
        dimensions: [i32; 2],
    ) -> Result<()> {
        check_ui_owner(anchor.view())?;
        let (current, previous, gravity, dropdown) = {
            let state = self.state();
            if !state.showing || state.content.is_none() {
                return Ok(());
            }
            (state.anchor.clone(), state.anchor_offset, state.anchored_gravity, state.dropdown)
        };
        let stored = current.map(|anchor| anchor.view()).transpose()?.flatten();
        let move_anchor = offsets.is_some_and(|offsets| offsets != previous);
        if !stored.is_some_and(|view| view.same_instance(anchor))
            || (move_anchor && !dropdown)
        {
            unsafe { self.attach_anchor(anchor, offsets.unwrap_or_default(), gravity)? };
        } else if let Some(offsets) = offsets.filter(|_| move_anchor) {
            self.state().anchor_offset = offsets;
        }
        let (window, offset, requested, allow_scroll) = {
            let state = self.state();
            (
                state.active.clone(),
                state.anchor_offset,
                state.options.dimensions,
                state.options.allow_scrolling_anchor_parent,
            )
        };
        let window = window.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let p = window.params.attributes();
        let props = [&p.gravity, &p.x, &p.y, &p.width, &p.height];
        let old = props.map(|prop| prop.load(Relaxed));
        let size = std::array::from_fn(|axis| {
            if dimensions[axis] < 0 {
                requested[axis]
            } else {
                dimensions[axis]
            }
        });
        let above = unsafe { self.position(anchor, p, offset, size, gravity, allow_scroll)? };
        unsafe { self.update_above_anchor(above, &window)? };
        let now = props.map(|prop| prop.load(Relaxed));
        let dims = std::array::from_fn(|axis| {
            if size[axis] < 0 {
                size[axis]
            } else {
                now[axis + 3]
            }
        });
        unsafe { self.update_position(Some([now[1], now[2]]), dims, old != now) }
    }

    unsafe fn update_dimensions(&self, size: [i32; 2]) -> Result<()> {
        let decor = self.state().active.as_ref().and_then(|window| window.decor.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = decor.root()?;
        let params = root.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let crate::native_view::ViewLayoutParamsReference::Window(params) = params else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        let p = params.attributes();
        unsafe { self.update_position(Some([p.x.load(Relaxed), p.y.load(Relaxed)]), size, false) }
    }

    pub(crate) unsafe fn update_position(
        &self,
        offsets: Option<[i32; 2]>,
        size: [i32; 2],
        force: bool,
    ) -> Result<()> {
        let (window, options, dropdown, above, manager) = {
            let mut state = self.state();
            state.options.update_size(size);
            if !state.showing || state.content.is_none() {
                return Ok(());
            }
            (
                state.active.clone(),
                state.options,
                state.dropdown,
                state.above_anchor,
                state.manager.clone(),
            )
        };
        let window = window.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let p = window.params.attributes();
        let mut changed = force;
        for (axis, cell) in [&p.width, &p.height].into_iter().enumerate() {
            if size[axis] != -1 {
                let mode = options.dimension_modes[axis];
                let final_size = if mode < 0 {
                    mode
                } else {
                    options.last_dimensions[axis]
                };
                if change(cell, final_size) {
                    self.state().options.last_dimensions[axis] = final_size;
                    changed = true;
                }
            }
        }
        if let Some([x, y]) = offsets {
            changed |= change(&p.x, x) | change(&p.y, y);
        }
        changed |= change(
            &p.window_animations,
            animation_resource(options, dropdown, above),
        );
        changed |= change(
            &p.flags,
            self.compute_flags(p.flags.load(Relaxed))?,
        );
        changed |= change(&p.gravity, self.computed_gravity());
        let anchor = if offsets.is_some() || changed { self.anchor()? } else { None };
        if offsets.is_some() {
            let anchor_id = anchor
                .as_ref()
                .map_or(-1, |view| view.view().accessibility_view_id());
            changed |= p
                .accessibility_id_of_anchor
                .swap(i64::from(anchor_id), Relaxed)
                != i64::from(anchor_id);
        }
        if changed {
            let decor = window
                .decor
                .upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = decor.root()?;
            let manager = manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?.root()?;
            unsafe {
                self.apply_anchor_direction(&window, anchor.as_ref(), &root)?;
                manager.update_view_layout(&root, Some(&window.params))?;
            }
        }
        Ok(())
    }

    unsafe fn maximum_height(
        &self,
        anchor: &ViewReference,
        y: i32,
        ignore_bottom: bool,
    ) -> Result<i32> {
        check_ui_owner(anchor.view())?;
        let overlap = self.state().options.overlap_anchor;
        unsafe {
            placement::maximum_height(anchor, y, ignore_bottom, overlap, || {
                let background = self.state().background.clone();
                let mut p = crate::native_graphics_drawable::Insets::default();
                if let Some(background) = background {
                    with_drawable(&background, |drawable| drawable.get_padding(&mut p))?;
                }
                Ok(Rect {
                    left: p.left,
                    top: p.top,
                    right: p.right,
                    bottom: p.bottom,
                })
            })
        }
    }

    unsafe fn transition_epicenter(&self, decor: &ViewReference) -> Result<Option<Rect>> {
        let Some(anchor) = self.anchor()? else {
            return Ok(None);
        };
        let (mut anchor_location, mut popup_location) = ([0; 2], [0; 2]);
        unsafe {
            anchor
                .view()
                .location_on_screen(Some(&mut anchor_location))?;
            decor.view().location_on_screen(Some(&mut popup_location))?;
        }
        let custom = self.state().epicenter;
        let mut bounds = custom.unwrap_or_else(|| Rect {
            left: 0,
            top: 0,
            right: anchor.view().width(),
            bottom: anchor.view().height(),
        });
        bounds.offset(
            anchor_location[0].wrapping_sub(popup_location[0]),
            anchor_location[1].wrapping_sub(popup_location[1]),
        );
        Ok(Some(bounds))
    }

    pub(crate) unsafe fn dismiss(&self) -> Result<()> {
        self.check_owner()?;
        let (window, content, manager) = {
            let state = self.state();
            if !state.showing || state.dismissing {
                return Ok(());
            }
            (
                state.active.clone(),
                state.content.clone(),
                state.manager.clone(),
            )
        };
        let decor = window.as_ref().and_then(|window| window.decor.upgrade());
        if let Some(decor) = &decor {
            decor.unregister_back_callback()?;
        }
        let content_holder = if let (Some(_), Some(content)) = (&decor, &content) {
            let holder = content.view().parent()?.and_then(|parent| parent.inherited_group());
            holder
                .map(|holder| anchor::weak_view(&holder.view().reference()?))
                .transpose()?
        } else {
            None
        };
        let removal = Dismissal {
            window: window.clone(),
            content_holder,
            manager: manager.map(PopupManager::root).transpose()?,
            content: content.as_ref().map(anchor::weak_view).transpose()?,
        };
        if let Some(decor) = &decor {
            unsafe { decor.cancel_transitions()? };
        }
        let (exit, anchor_root_attached) = {
            let mut state = self.state();
            state.showing = false;
            state.dismissing = true;
            (state.exit_transition.clone(), state.anchor.as_ref().is_none_or(|anchor| anchor.root_attached))
        };
        let deferred = (|| {
            let (Some(decor), Some(exit), Some(window)) = (&decor, exit, &window) else {
                return Ok(false);
            };
            let root = decor.root()?;
            if !root.view().is_laid_out() || !anchor_root_attached {
                return Ok(false);
            }
            attributes::disable_input_for_exit(window.params.attributes());
            let manager = removal
                .manager
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { manager.update_view_layout(&root, Some(&window.params))? };
            let anchor = {
                let state = self.state();
                if state.active.as_ref().is_none_or(|active| !active.params.same_instance(&window.params)) {
                    return Ok(false);
                }
                state.anchor.clone()
            };
            let anchor_root = anchor.as_ref().map(Anchor::root).transpose()?.flatten();
            let epicenter = unsafe { self.transition_epicenter(&root)? };
            let weak = self.same.clone();
            let owned = removal.clone();
            unsafe {
                decor.start_exit_transition(&exit, anchor_root, epicenter, move || {
                    if let Some(popup) = weak.upgrade() {
                        popup.finish_dismissal(owned)?;
                    }
                    Ok(())
                })
            }
        })();
        let mut result = match deferred {
            Ok(true) => Ok(()),
            Ok(false) => unsafe { self.finish_dismissal(removal) },
            Err(failure) => {
                if self.state().dismissing && self.is_current_window(window.as_ref()) {
                    let _ = unsafe { self.finish_dismissal(removal) };
                }
                Err(failure)
            }
        };
        if self.is_current_window(window.as_ref()) {
            result = result.and(self.detach_anchor());
        }
        result?;
        let callback = self.state().dismiss_listener.clone();
        if let Some(callback) = callback {
            callback()?;
        }
        Ok(())
    }

    pub(crate) unsafe fn cancel_window_transitions(&self) -> Result<()> {
        let decor = self.state().active.as_ref().and_then(|window| window.decor.upgrade());
        if let Some(decor) = decor {
            unsafe { decor.cancel_transitions()? };
        }
        Ok(())
    }

    fn is_current_window(&self, reference: Option<&LiveWindow>) -> bool {
        let state = self.state();
        match (state.active.as_ref(), reference) {
            (Some(current), Some(previous)) => current.params.same_instance(&previous.params),
            (None, _) => true,
            (Some(_), None) => false,
        }
    }

    unsafe fn finish_dismissal(&self, removal: Dismissal) -> Result<()> {
        let Dismissal {
            window,
            content_holder,
            content,
            manager,
        } = removal;
        let decor = window.as_ref().and_then(|window| window.decor.upgrade());
        let holder = content_holder.as_ref().and_then(ViewWeakBinding::binding)
            .map(|binding| binding.rooted()).transpose();
        let content = content.as_ref().and_then(ViewWeakBinding::binding)
            .map(|binding| binding.rooted()).transpose();
        let window_result = (|| {
            if let Some(decor) = decor {
                let root = decor.root()?;
                if !decor.transitions.is_detaching() && root.view().parent()?.is_some() {
                    let manager = manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    unsafe { manager.remove_view_immediate(&root)? };
                }
            }
            Ok(())
        })();
        let result = match (holder, content) {
            (Ok(Some(holder)), Ok(Some(content))) => {
                window_result.and(unsafe { remove_content(&holder, &content) })
            }
            (Err(failure), _) | (_, Err(failure)) => Err(failure),
            _ => window_result,
        };
        if self.is_current_window(window.as_ref()) {
            let mut state = self.state();
            state.dismissing = false;
            state.active = None;
        }
        result
    }

    unsafe fn decor_detached(&self, decor: &decor::Decor) -> Result<()> {
        let (window, content, anchor) = {
            let mut state = self.state();
            let matches = state
                .active
                .as_ref()
                .is_some_and(|active| std::ptr::eq(active.decor.as_ptr(), decor));
            if state.dismissing || !matches {
                return Ok(());
            }
            (state.active.take(), state.content.clone(), state.anchor.take())
        };
        // Remove this window's listeners before releasing content. A View
        // callback can open another window and register on the same anchor.
        let detach = anchor.as_ref().map_or(Ok(()), |anchor| self.callbacks.detach(anchor));
        let release = (|| {
            if let (Some(window), Some(content)) = (window, content) {
                if let Some(holder) = window.content_holder.binding() {
                    unsafe { remove_content(&holder.rooted()?, &content)? };
                }
            }
            Ok(())
        })();
        release.and(detach)
    }
}

unsafe fn remove_content(holder: &ViewReference, content: &ViewReference) -> Result<()> {
    if let Some(group) = holder.allocation()?.inherited_group() {
        unsafe { group.remove_view(Some(content.allocation()?), Some(holder), Some(content))? };
    }
    Ok(())
}

fn change(cell: &std::sync::atomic::AtomicI32, value: i32) -> bool {
    cell.swap(value, Relaxed) != value
}

fn animation_resource(options: Options, dropdown: bool, above: bool) -> i32 {
    options.computed_animation(dropdown, above, [r::DROP_DOWN, r::DROP_UP])
}
