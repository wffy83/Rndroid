// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/app/Fragment.java
//   Copyright (C) 2010 The Android Open Source Project
// frameworks/base/core/java/android/app/FragmentManager.java
//   Copyright (C) 2010 The Android Open Source Project

//! FragmentManager option and context menu dispatch on the original Activity owner.
use super::{object::{Fragment, Host}, FragmentManager};
use crate::native_menu::{inflater::MenuInflater, MenuBuilder, MenuItem};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const CREATED: i32 = 1;
const RESUMED: i32 = 5;

#[derive(Clone, Copy)]
pub(super) enum MenuEvent<'a> {
    Create(&'a MenuBuilder, &'a Arc<MenuInflater>),
    Prepare(&'a MenuBuilder),
    Close(Option<&'a MenuBuilder>),
    Destroy,
}

impl FragmentManager {
    // None means the manager is below CREATED and keeps its previous menu owners.
    fn visit_menu_fragments(&self, mut visit: impl FnMut(&Arc<Fragment>) -> Result<bool>) -> Result<Option<bool>> {
        let added = {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.current_state < CREATED {
                return Ok(None);
            }
            state.added.clone()
        };
        let mut index = 0;
        while index < added.size() {
            if let Some(entry) = added.get(index)? {
                let fragment = unsafe { super::sdk_owner::inward_acquire(entry.as_reference())? };
                if visit(&fragment)? {
                    return Ok(Some(true));
                }
            }
            index += 1;
        }
        Ok(Some(false))
    }

    pub(crate) fn create_options_menu(&self, menu: &MenuBuilder, inflater: &Arc<MenuInflater>) -> Result<bool> {
        let mut created = Vec::new();
        let dispatched = self.visit_menu_fragments(|fragment| {
            if fragment.perform_menu_event(MenuEvent::Create(menu, inflater))? {
                created.push(fragment.clone());
            }
            Ok(false)
        })?;
        if dispatched.is_none() {
            return Ok(false);
        }

        let mut index = 0;
        loop {
            let previous = self.state.lock().unwrap_or_else(PoisonError::into_inner)
                .created_menus.get(index).cloned();
            let Some(previous) = previous else { break; };
            if !created.iter().any(|fragment| Arc::ptr_eq(fragment, &previous)) {
                // This notification is independent of the Fragment's current visibility.
                unsafe { previous.callbacks.options_menu(&previous, MenuEvent::Destroy)?; }
            }
            index += 1;
        }
        let show = !created.is_empty();
        let retired = std::mem::replace(
            &mut self.state.lock().unwrap_or_else(PoisonError::into_inner).created_menus,
            created,
        );
        drop(retired);
        Ok(show)
    }

    pub(crate) fn prepare_options_menu(&self, menu: &MenuBuilder) -> Result<bool> {
        let mut show = false;
        self.visit_menu_fragments(|fragment| {
            show |= fragment.perform_menu_event(MenuEvent::Prepare(menu))?;
            Ok(false)
        })?;
        Ok(show)
    }

    pub(crate) fn close_options_menu(&self, menu: Option<&MenuBuilder>) -> Result<()> {
        self.visit_menu_fragments(|fragment| {
            fragment.perform_menu_event(MenuEvent::Close(menu))?;
            Ok(false)
        })?;
        Ok(())
    }

    pub(crate) fn menu_item_selected(&self, item: &Arc<MenuItem>, context: bool) -> Result<bool> {
        Ok(self.visit_menu_fragments(|fragment| fragment.perform_menu_selection(item, context))?.unwrap_or(false))
    }

    fn resumed_menu_host(&self, pending_only: bool) -> Option<Arc<dyn Host>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if pending_only && !state.need_menu_invalidate {
            return None;
        }
        let host = if state.current_state == RESUMED {
            state.host.as_ref().and_then(Weak::upgrade)
        } else {
            None
        };
        if host.is_none() {
            state.need_menu_invalidate = true;
        }
        host
    }

    pub(super) fn invalidate_options_menu(&self) -> Result<()> {
        if let Some(host) = self.resumed_menu_host(false) {
            host.invalidate_options_menu()?;
        }
        Ok(())
    }

    pub(super) fn dispatch_pending_menu_invalidation(&self) -> Result<()> {
        if let Some(host) = self.resumed_menu_host(true) {
            host.invalidate_options_menu()?;
            self.state.lock().unwrap_or_else(PoisonError::into_inner).need_menu_invalidate = false;
        }
        Ok(())
    }
}

impl Fragment {
    fn perform_menu_event(self: &Arc<Self>, event: MenuEvent<'_>) -> Result<bool> {
        let show = {
            let state = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if state.hidden {
                return Ok(false);
            }
            state.has_menu && state.menu_visible
        };
        if show {
            unsafe { self.callbacks.options_menu(self, event)?; }
        }
        let Some(child) = self.child() else { return Ok(show); };
        match event {
            MenuEvent::Create(menu, inflater) => Ok(show | child.create_options_menu(menu, inflater)?),
            MenuEvent::Prepare(menu) => Ok(show | child.prepare_options_menu(menu)?),
            MenuEvent::Close(menu) => { child.close_options_menu(menu)?; Ok(false) }
            MenuEvent::Destroy => unreachable!("destruction is dispatched directly to the removed Fragment"),
        }
    }

    fn perform_menu_selection(self: &Arc<Self>, item: &Arc<MenuItem>, context: bool) -> Result<bool> {
        let select = {
            let state = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if state.hidden {
                return Ok(false);
            }
            context || (state.has_menu && state.menu_visible)
        };
        if select && unsafe { self.callbacks.menu_item_selected(self, item, context)? } {
            return Ok(true);
        }
        self.child().map_or(Ok(false), |child| child.menu_item_selected(item, context))
    }

    pub(super) fn set_menu_flag(&self, options_flag: bool, value: bool) -> Result<()> {
        let manager = {
            let mut state = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let flag = if options_flag { &mut state.has_menu } else { &mut state.menu_visible };
            if *flag == value {
                return Ok(());
            }
            *flag = value;
            if (options_flag || state.has_menu) && state.added && state.host.is_some() && !state.hidden {
                Some(state.manager.as_ref().and_then(Weak::upgrade)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?)
            } else {
                None
            }
        };
        if let Some(manager) = manager {
            manager.invalidate_options_menu()?;
        }
        Ok(())
    }
}
