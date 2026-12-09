// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AbsListView's legacy software scrolling cache and its View Handler action.
use super::{input::{InputAction, Kind}, ListView, Result};

impl ListView {
    pub(super) unsafe fn set_scrolling_cache_enabled(&self, enabled: bool) -> Result<()> {
        if self.state().scrolling_cache_enabled && !enabled {
            self.clear_scrolling_cache()?;
        }
        self.state().scrolling_cache_enabled = enabled;
        Ok(())
    }

    pub(super) unsafe fn create_scrolling_cache(&self) -> Result<()> {
        if self.base.view().is_hardware_accelerated() { return Ok(()); }
        {
            let state = self.state();
            if !state.scrolling_cache_enabled || state.caching_started { return Ok(()); }
        }
        let group = self.base.group();
        group.set_children_drawn_with_cache(true);
        group.set_children_drawing_cache_enabled(true)?;
        let mut state = self.state();
        state.caching_started = true;
        state.caching_active = true;
        Ok(())
    }

    pub(super) unsafe fn clear_scrolling_cache(&self) -> Result<()> {
        if self.base.view().is_hardware_accelerated() { return Ok(()); }
        let action = self.state().clear_scrolling_cache.get_or_insert_with(||
            InputAction::new(self.same.clone(), Kind::ClearScrollingCache)).clone();
        self.base.view().reference()?.post_queued_action(action, 0).map(|_| ())
    }

    pub(super) unsafe fn finish_scrolling_cache(&self) -> Result<()> {
        {
            let mut state = self.state();
            if !state.caching_started { return Ok(()); }
            state.caching_started = false;
            state.caching_active = false;
        }
        let group = self.base.group();
        group.set_children_drawn_with_cache(false);
        if group.persistent_drawing_cache() & 2 == 0 { group.set_children_drawing_cache_enabled(false)?; }
        if !group.always_drawn_with_cache() { self.base.view().invalidate()?; }
        Ok(())
    }

    pub(super) unsafe fn detach_scrolling_cache(&self) -> Result<()> {
        let action = self.state().clear_scrolling_cache.clone();
        let removal = if let Some(action) = action {
            self.base.view().reference()?.remove_queued_action(action.as_ref()).map(|_| ())
        } else { Ok(()) };
        removal.and(self.finish_scrolling_cache())
    }

    pub(crate) fn child_drawing_cache_failed(&self) {
        self.state().caching_active = false;
    }

    pub(super) fn is_list_opaque(&self) -> Result<bool> {
        let opaque_cache = {
            let state = self.state();
            state.caching_active && state.cache_color_opaque && state.divider_is_opaque
                && self.base.view().has_opaque_scrollbars()
        };
        if !opaque_cache && !self.base.view().is_opaque_base() { return Ok(false); }
        let padding = self.state().list_padding;
        let Some(first) = self.child(0)? else { return Ok(false); };
        if first.view().bounds()[1] > padding[1] { return Ok(false); }
        let Some(last) = self.child(self.base.group().child_count() as i32 - 1)? else { return Ok(false); };
        Ok(last.view().bounds()[3] >= self.base.view().height().wrapping_sub(padding[3]))
    }
}
