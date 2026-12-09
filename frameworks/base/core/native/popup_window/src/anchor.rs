// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! Anchor/root listeners live on their original Views and ViewTreeObserver.
use super::{PopupWindow, Result};
use crate::{
    native_view::{
        AttachStateCallback, LayoutChangeCallback, ViewBinding, ViewReference, ViewWeakBinding,
    },
    native_view_tree_observer::{OnScrollChangedListener, ViewTreeObserver},
};
use native_application_abi::fields::CallbackSource;
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub(super) struct Anchor {
    view: ViewWeakBinding,
    root: ViewWeakBinding,
    pub(super) scroll_observer: Option<Weak<ViewTreeObserver>>,
    pub root_attached: bool,
}

pub(super) struct Callbacks {
    scroll: Arc<dyn OnScrollChangedListener>,
    attach: Arc<AttachStateCallback>,
    root_attach: Arc<AttachStateCallback>,
    layout: Arc<LayoutChangeCallback>,
}

impl Callbacks {
    pub(super) fn new(popup: &Weak<PopupWindow>) -> Self {
        let (attach, root, layout) = (popup.clone(), popup.clone(), popup.clone());
        Self {
            scroll: Arc::new(Scroll(popup.clone())),
            attach: Arc::new(move |view, attached| {
                if let Some(popup) = attach.upgrade() {
                    unsafe { popup.anchor_attachment_changed(view, attached)? };
                }
                Ok(())
            }),
            root_attach: Arc::new(move |view, attached| {
                if !attached {
                    if let Some(popup) = root.upgrade() {
                        popup.anchor_root_detached(view);
                    }
                }
                Ok(())
            }),
            layout: Arc::new(move |_, _, _| {
                if let Some(popup) = layout.upgrade() {
                    unsafe { popup.align_to_anchor()? };
                }
                Ok(())
            }),
        }
    }

    pub(super) unsafe fn attach(&self, view: &ViewReference) -> Result<Anchor> {
        let root = view.view().root_view()?;
        let mut anchor = Anchor {
            view: weak_view(view)?,
            root: weak_view(&root)?,
            scroll_observer: None,
            root_attached: root.view().is_attached_to_window(),
        };
        if view.view().is_attached_to_window() {
            anchor.scroll_observer = Some(unsafe { self.observe_scroll(view)? });
        }
        if let Err(failure) = view.view().add_attach_state_callback(self.attach.clone()) {
            let _ = self.stop_observing_scroll(anchor.scroll_observer.as_ref());
            return Err(failure);
        }
        if let Err(failure) = root.view().add_attach_state_callback(self.root_attach.clone()) {
            let _ = view.view().remove_attach_state_callback(&self.attach);
            let _ = self.stop_observing_scroll(anchor.scroll_observer.as_ref());
            return Err(failure);
        }
        root.view().add_layout_change_callback(self.layout.clone());
        Ok(anchor)
    }

    pub(super) unsafe fn observe_scroll(&self, view: &ViewReference) -> Result<Weak<ViewTreeObserver>> {
        let observer = unsafe { view.view().get_view_tree_observer_super(view)? };
        observer.add_scroll_changed_callback(self.scroll.clone())?;
        Ok(observer.downgrade())
    }

    pub(super) fn stop_observing_scroll(&self, observer: Option<&Weak<ViewTreeObserver>>) -> Result<()> {
        if let Some(observer) = observer.and_then(Weak::upgrade).filter(|observer| observer.is_alive()) {
            ViewTreeObserver::escaping(observer)?.remove_scroll_changed_callback(&self.scroll)?;
        }
        Ok(())
    }

    pub(super) fn detach(&self, anchor: &Anchor) -> Result<()> {
        let scroll_result = self.stop_observing_scroll(anchor.scroll_observer.as_ref());
        let view_result = match anchor.view.binding() {
            Some(binding) => binding.rooted().and_then(|view| view.view().remove_attach_state_callback(&self.attach)),
            None => Ok(()),
        };
        let root_result = match anchor.root.binding() {
            Some(binding) => binding.rooted().and_then(|root| {
                root.view().remove_layout_change_callback(&self.layout);
                root.view().remove_attach_state_callback(&self.root_attach)
            }),
            None => Ok(()),
        };
        scroll_result.and(view_result).and(root_result)
    }
}

impl Anchor {
    pub(super) fn root(&self) -> Result<Option<ViewReference>> {
        self.root.binding().map(|view| view.rooted()).transpose()
    }

    pub(super) fn view(&self) -> Result<Option<ViewReference>> {
        self.view.binding().map(|view| view.rooted()).transpose()
    }

    pub(super) fn is_root(&self, view: &ViewReference) -> bool {
        self.root
            .binding()
            .is_some_and(|binding| Arc::ptr_eq(binding.inherited_view(), view.view()))
    }

    pub(super) fn is_view(&self, view: &ViewReference) -> bool {
        self.view
            .binding()
            .is_some_and(|binding| Arc::ptr_eq(binding.inherited_view(), view.view()))
    }
}

pub(super) fn weak_view(view: &ViewReference) -> Result<ViewWeakBinding> {
    Ok(ViewBinding::from_allocation(&view.allocation()?).weak_binding())
}

struct Scroll(Weak<PopupWindow>);
impl OnScrollChangedListener for Scroll {
    // The WindowManager-retained decor owns active popups. This registration
    // refers inward and may outlive a previous anchor after a COW snapshot.
    fn capture_callback(&self) -> Result<Option<CallbackSource>> {
        Ok(None)
    }

    unsafe fn on_scroll_changed(&self) -> Result<()> {
        if let Some(popup) = self.0.upgrade() {
            unsafe { popup.align_to_anchor()? };
        }
        Ok(())
    }
}
