// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! PopupWindow's FrameLayout subclasses, input and window back callback.
use super::{
    attributes::{MATCH_PARENT, WRAP_CONTENT},
    r, PopupWindow, Result,
};
use crate::{
    native_frame_layout::{FrameLayout, LayoutParams},
    native_key_event::KeyEvent,
    native_motion_event::MotionEvent,
    native_state_set::DrawableState,
    native_view::{
        ConstructorResources, DrawableReference, View, ViewContext,
        ViewGroup, ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference,
    },
    native_window_on_back_invoked_dispatcher::{self as back, BackCallback},
};
use native_application_abi::SourceLease;
use std::sync::{Arc, Mutex, PoisonError, Weak};

macro_rules! frame_methods {
    () => {
        fn inherited_view(&self) -> Arc<View> {
            self.frame.view().clone()
        }
        fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
            Some(self.frame.group().clone())
        }
        fn frame_layout_superclass(&self) -> Option<&FrameLayout> {
            Some(self.frame.as_ref())
        }
        fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
            Some(self.frame.as_ref())
        }
        fn has_transient_state(&self) -> bool {
            self.frame.group().has_transient_state()
        }
        fn should_delay_child_pressed_state_super(&self) -> bool {
            false
        }
        fn on_finish_inflate(&self) -> Result<()> {
            self.frame.on_finish_inflate()
        }
        fn on_set_alpha(&self, alpha: i32) -> Result<bool> {
            self.frame.on_set_alpha(alpha)
        }
        fn resolve_layout_params(&self) -> Result<()> {
            self.frame.resolve_layout_params()
        }
        fn resolve_layout_params_in_read(&self, source: &ViewReadLoan<'_>) -> Result<()> {
            self.frame.resolve_layout_params_in_read(source)
        }

        unsafe fn invalidate_drawable(&self, drawable: *const std::ffi::c_void) -> Result<()> {
            unsafe { self.frame.invalidate_drawable(drawable) }
        }

        unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
            unsafe { self.frame.on_measure_super_in_read(self, width, height, None) }
        }

        unsafe fn on_measure_in_read(
            &self,
            width: i32,
            height: i32,
            source: &ViewReadLoan<'_>,
        ) -> Result<()> {
            unsafe {
                self.frame
                    .on_measure_super_in_read(self, width, height, Some(source))
            }
        }

        unsafe fn measure_child_with_margins_in_read(
            &self,
            child: &ViewReadLoan<'_>,
            spec: [i32; 2],
            used: [i32; 2],
        ) -> Result<()> {
            unsafe {
                self.frame
                    .measure_child_with_margins_in_read(child, spec, used)
            }
        }

        unsafe fn on_layout(
            &self,
            _changed: bool,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        ) -> Result<()> {
            unsafe { self.frame.layout_children(left, top, right, bottom, false) }
        }
    };
}

pub(super) struct Decor {
    frame: Arc<FrameLayout>,
    // Once WindowManager accepts the decor, it keeps the original popup alive
    // through input and detach. The popup's reverse window edge stays weak.
    pub(super) popup: Arc<PopupWindow>,
    // The actual attached decor owns the enclosing menu helper through removal.
    // The menu helper reaches this decor only via PopupWindow's weak window edge.
    _menu_owner: Option<Arc<crate::native_menu::MenuPopupHelper>>,
    _popup_menu: Option<Arc<crate::native_menu::PopupMenu>>,
    pub(super) transitions: super::transitions::Transitions,
    back_callback: Mutex<Option<Arc<dyn BackCallback>>>,
}

struct Background {
    frame: Arc<FrameLayout>,
    popup: Weak<PopupWindow>,
}

pub(super) struct Prepared {
    pub decor: Arc<Decor>,
    pub root: ViewReference,
    pub background: ViewReference,
}

impl Prepared {
    pub(super) fn content_holder(&self, content: &ViewReference) -> &ViewReference {
        if content.same_instance(&self.background) {
            &self.root
        } else {
            &self.background
        }
    }
}

impl Decor {
    pub(super) unsafe fn prepare(
        popup: &Arc<PopupWindow>,
        context: Arc<dyn ViewContext>,
        content: &ViewReference,
        background: Option<DrawableReference>,
        elevation: f32,
    ) -> Result<Prepared> {
        let resources = &ConstructorResources::framework();
        // Both wrappers size themselves from PopupWindow's content. The new
        // background frame has no layout parameters until the decor adds it.
        let content_height = || {
            if content.view().layout_params().is_some_and(|params| params.size().1 == WRAP_CONTENT) {
                WRAP_CONTENT
            } else {
                MATCH_PARENT
            }
        };
        let background = if let Some(drawable) = background {
            let frame = unsafe {
                FrameLayout::new_context(
                    context.clone(),
                    crate::native_view::declaration_name!(
                        "android.widget.PopupWindow$PopupBackgroundView"
                    ),
                    resources,
                )?
            };
            let view = Arc::new(Background {
                frame,
                popup: Arc::downgrade(popup),
            });
            let allocation: Arc<dyn ViewObject> = view.clone();
            view.frame.view().bind_allocation(&allocation);
            let result = view.frame.view().reference()?;
            let configured = unsafe { add_child(&view.frame, &result, content, content_height()) }
                .and_then(|()| unsafe { result.view().set_background_drawable(Some(drawable)) });
            if let Err(failure) = configured {
                let _ = unsafe { super::remove_content(&result, content) };
                return Err(failure);
            }
            result
        } else {
            content.clone()
        };

        let prepared = (|| {
            let frame = unsafe {
                FrameLayout::new_context(
                    context,
                    crate::native_view::declaration_name!(
                        "android.widget.PopupWindow$PopupDecorView"
                    ),
                    resources,
                )?
            };
            let menu_owner = popup.state().menu_owner.as_ref().and_then(Weak::upgrade);
            let popup_menu = menu_owner.as_ref().and_then(|helper| helper.popup_menu());
            let decor = Arc::new(Self {
                frame,
                popup: popup.clone(),
                _menu_owner: menu_owner,
                _popup_menu: popup_menu,
                back_callback: Mutex::new(None),
                transitions: Default::default(),
            });
            let allocation: Arc<dyn ViewObject> = decor.clone();
            decor.frame.view().bind_allocation(&allocation);
            let root = decor.frame.view().reference()?;
            let configured = (|| unsafe {
                add_child(&decor.frame, &root, &background, content_height())?;
                decor.frame.group().set_clip_children(false)?;
                decor.frame.group().set_clip_to_padding(false)?;
                root.view().set_is_root_namespace(true);
                background.view().set_elevation(elevation)
            })();
            if let Err(failure) = configured {
                let _ = unsafe { super::remove_content(&root, &background) };
                return Err(failure);
            }
            Ok(Prepared {
                decor,
                root,
                background: background.clone(),
            })
        })();
        if prepared.is_err() && !background.same_instance(content) {
            let _ = unsafe { super::remove_content(&background, content) };
        }
        prepared
    }

    pub(super) fn unregister_back_callback(&self) -> Result<()> {
        let callback = self
            .back_callback
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let (Some(callback), Some(dispatcher)) = (
            callback,
            self.frame
                .view()
                .view_root()?
                .and_then(|root| root.on_back_invoked_dispatcher()),
        ) {
            dispatcher.unregister_callback(&callback)?;
        }
        Ok(())
    }

    pub(super) fn root(&self) -> Result<ViewReference> {
        self.frame.view().reference()
    }

    pub(super) fn transition_targets(&self) -> Result<Vec<ViewReference>> {
        let group = self.frame.group();
        (0..group.child_count())
            .map(|index| {
                group.with_child_at_rooted(index, |_, source| {
                    source.cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
                })
            })
            .collect()
    }
}

unsafe fn add_child(
    frame: &FrameLayout,
    parent: &ViewReference,
    child: &ViewReference,
    height: i32,
) -> Result<()> {
    unsafe {
        frame.group().add_view_in_source(
            Some(child.allocation()?),
            -1,
            LayoutParams::new(MATCH_PARENT, height),
            Some(child),
            Some(parent),
        )
    }
}

impl ViewObject for Decor {
    frame_methods!();

    unsafe fn dispatch_key_event(&self, event: &KeyEvent) -> Result<bool> {
        if matches!(event.key_code(), 4 | 111) {
            if let Some(state) = self.frame.view().key_dispatcher_state() {
                if event.action() == 0 && event.repeat_count() == 0 {
                    let token = self.frame.view().reference()?.object_token()?;
                    state.start_tracking(event, Some(token))?;
                    return Ok(true);
                }
                if event.action() == 1 && state.is_tracking(event) && !event.is_canceled() {
                    unsafe { self.popup.dismiss()? };
                    return Ok(true);
                }
            }
        }
        unsafe { self.dispatch_key_event_super(event) }
    }

    unsafe fn dispatch_touch_event(&self, event: &MotionEvent) -> Result<bool> {
        if let Some(interceptor) = self.popup.touch_interceptor() {
            if unsafe { interceptor.on_touch(&self.frame.view().reference()?, event)? } {
                return Ok(true);
            }
        }
        unsafe { self.frame.group().dispatch_touch_event_super(self, event) }
    }

    unsafe fn on_touch_event(&self, event: &MotionEvent) -> Result<bool> {
        let point = event.point(0)?;
        let (x, y) = (point.x as i32, point.y as i32);
        let outside =
            x < 0 || x >= self.frame.view().width() || y < 0 || y >= self.frame.view().height();
        if (event.action() == 0 && outside) || event.action() == 4 {
            unsafe { self.popup.dismiss()? };
            return Ok(true);
        }
        unsafe { self.on_touch_event_super(event) }
    }

    unsafe fn on_attached_to_window_in_read(&self, source: &ViewReadLoan<'_>) -> Result<()> {
        unsafe {
            self.frame
                .group()
                .on_attached_to_window_super(self, source)?
        };
        let view = self.frame.view();
        if !back::is_on_back_invoked_callback_enabled(view.context().map(Arc::as_ref))? {
            return Ok(());
        }
        if let Some(dispatcher) = view
            .view_root()?
            .and_then(|root| root.on_back_invoked_dispatcher())
        {
            let callback: Arc<dyn BackCallback> = Arc::new(Back(Arc::downgrade(&self.popup)));
            *self
                .back_callback
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(callback.clone());
            dispatcher.register_application_callback(0, Some(callback))?;
        }
        Ok(())
    }

    unsafe fn on_detached_from_window_in_read(&self, _source: &ViewReadLoan<'_>) -> Result<()> {
        self.frame.group().on_detached_from_window_super();
        self.transitions.mark_detaching();
        self.unregister_back_callback()
            .and(unsafe { self.cancel_transitions() })
            .and(unsafe { self.popup.decor_detached(self) })
    }
}

impl ViewObject for Background {
    frame_methods!();

    fn on_create_drawable_state(
        &self,
        extra: i32,
        source: Option<&ViewReadLoan<'_>>,
    ) -> Result<Option<DrawableState>> {
        let above = self
            .popup
            .upgrade()
            .is_some_and(|popup| popup.is_above_anchor());
        let state = self
            .frame
            .group()
            .on_create_drawable_state_in_source(extra.wrapping_add(i32::from(above)), source)?;
        if !above {
            return Ok(state);
        }
        let extra_state = crate::native_state_set::new_drawable_state(vec![r::STATE_ABOVE_ANCHOR]);
        crate::native_view::merge_drawable_states(state.as_ref(), Some(&extra_state)).map(Some)
    }
}

struct Back(Weak<PopupWindow>);
impl BackCallback for Back {
    fn retain_activity(&self) -> Result<SourceLease> {
        self.0
            .upgrade()
            .map(|popup| SourceLease::Rust(popup))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn is_animation_callback(&self) -> bool {
        false
    }

    fn to_string_utf16(&self) -> Result<Vec<u16>> {
        Ok("android.widget.PopupWindow.OnBackInvokedCallback"
            .encode_utf16()
            .collect())
    }

    unsafe fn on_back_invoked(&self) -> Result<()> {
        if let Some(popup) = self.0.upgrade() {
            unsafe { popup.dismiss()? };
        }
        Ok(())
    }
}
