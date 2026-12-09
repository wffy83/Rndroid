// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! PopupDecorView requests transitions at the original layout/visibility boundaries.
use super::{decor::Decor, Result};
use crate::{
    native_rect::Rect,
    native_transition::{Transition, TransitionManager, VisibilityTransition},
    native_view::{AttachStateCallback, ViewObject, ViewReference, ViewWeakBinding},
    native_view_tree_observer::OnGlobalLayoutListener,
};
use native_application_abi::fields::CallbackSource;
use std::sync::{Arc, Mutex, PoisonError, Weak};

#[derive(Default)]
pub(super) struct Transitions(Mutex<Playback>);

#[derive(Default)]
struct Playback {
    enter: Option<Arc<dyn OnGlobalLayoutListener>>,
    running: Option<Arc<VisibilityTransition>>,
    exit_anchor: Option<(ViewWeakBinding, Arc<AttachStateCallback>)>,
    detaching: bool,
}

impl Transitions {
    pub(super) fn mark_detaching(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .detaching = true;
    }

    pub(super) fn is_detaching(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .detaching
    }
}

impl Decor {
    pub(super) unsafe fn request_enter_transition(
        self: &Arc<Self>,
        transition: Arc<Transition>,
    ) -> Result<()> {
        let root = self.root()?;
        let observer = unsafe { root.view().get_view_tree_observer_super(&root)? };
        let enter: Arc<dyn OnGlobalLayoutListener> = Arc::new(Enter {
            decor: Arc::downgrade(self),
            transition: transition.clone_transition(),
        });
        observer.add_global_layout_callback(enter.clone())?;
        self.transitions
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .enter = Some(enter);
        Ok(())
    }

    unsafe fn unregister_enter(&self) -> Result<Option<ViewReference>> {
        let Some(enter) = self
            .transitions
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .enter
            .take()
        else {
            return Ok(None);
        };
        let root = self.root()?;
        // Attachment merges the floating observer's listeners into AttachInfo.
        // Java removes this listener from the current observer after the merge.
        let observer = unsafe { root.view().get_view_tree_observer_super(&root)? };
        observer.remove_global_layout_callback(&enter)?;
        Ok(Some(root))
    }

    unsafe fn start_enter_transition(&self, transition: Arc<Transition>) -> Result<()> {
        let Some(root) = (unsafe { self.unregister_enter()? }) else {
            return Ok(());
        };
        let children = self.transition_targets()?;
        let epicenter = unsafe { self.popup.transition_epicenter(&root)? };
        for child in &children {
            child.view().set_transition_visibility(4);
        }
        let run = unsafe {
            TransitionManager::begin_visibility_transition(
                &root, transition, &children, epicenter, None,
            )
        };
        for child in &children {
            child.view().set_transition_visibility(0);
        }
        self.transitions
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .running = run?;
        Ok(())
    }

    pub(super) unsafe fn start_exit_transition(
        self: &Arc<Self>,
        transition: &Transition,
        anchor: Option<ViewReference>,
        epicenter: Option<Rect>,
        finish: impl FnOnce() -> Result<()> + Send + Sync + 'static,
    ) -> Result<bool> {
        let root = self.root()?;
        let children = self.transition_targets()?;
        let weak = Arc::downgrade(self);
        let end = Box::new(move || {
            let result = finish();
            result.and(
                weak.upgrade()
                    .map_or(Ok(()), |decor| decor.unregister_exit_anchor()),
            )
        });
        let result = (|| {
            if let Some(anchor) = anchor {
                let decor = Arc::downgrade(self);
                let listener: Arc<AttachStateCallback> = Arc::new(move |_, attached| {
                    if !attached {
                        if let Some(decor) = decor.upgrade() {
                            decor.unregister_exit_anchor()?;
                            if decor.inherited_view().is_attached_to_window() {
                                unsafe { decor.cancel_transitions()? };
                            }
                        }
                    }
                    Ok(())
                });
                let binding = super::anchor::weak_view(&anchor)?;
                anchor.view().add_attach_state_callback(listener.clone())?;
                self.transitions
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .exit_anchor = Some((binding, listener));
            }
            let run = unsafe {
                TransitionManager::begin_visibility_transition(
                    &root,
                    transition.clone_transition(),
                    &children,
                    epicenter,
                    Some(end),
                )?
            };
            let Some(run) = run else {
                self.unregister_exit_anchor()?;
                return Ok(false);
            };
            self.transitions
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .running = Some(run.clone());
            for child in &children {
                if run.is_finished() {
                    break;
                }
                unsafe { child.view().set_visibility(4)? };
            }
            Ok(true)
        })();
        if let Err(failure) = result {
            let _ = unsafe { self.cancel_transitions() };
            return Err(failure);
        }
        result
    }

    fn unregister_exit_anchor(&self) -> Result<()> {
        let anchor = self
            .transitions
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .exit_anchor
            .take();
        if let Some((anchor, listener)) = anchor {
            if let Some(anchor) = anchor.binding() {
                anchor
                    .inherited_view()
                    .remove_attach_state_callback(&listener)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn cancel_transitions(&self) -> Result<()> {
        let result = unsafe { self.unregister_enter() }.map(|_| ());
        let run = self
            .transitions
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .running
            .take();
        let finished = run.map_or(Ok(()), |run| unsafe { run.end() });
        result.and(finished).and(self.unregister_exit_anchor())
    }
}

struct Enter {
    decor: Weak<Decor>,
    transition: Arc<Transition>,
}
impl OnGlobalLayoutListener for Enter {
    fn capture_callback(&self) -> Result<Option<CallbackSource>> {
        Ok(None)
    }

    unsafe fn on_global_layout(&self) -> Result<()> {
        if let Some(decor) = self.decor.upgrade() {
            unsafe { decor.start_enter_transition(self.transition.clone())? };
        }
        Ok(())
    }
}
