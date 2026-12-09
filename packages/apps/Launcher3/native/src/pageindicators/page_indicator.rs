// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PageIndicator interface on the actually selected same APP View.
//! No replacement View or independent pagination state is stored here.
use super::page_indicator_dots::PageIndicatorDots;
use crate::views::declared_view::cast_declared_view;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember,ViewResult};
#[derive(Clone)]
pub enum PageIndicator{Dots(ViewMember<PageIndicatorDots>)}
impl PageIndicator{
    pub fn from_result(value:ViewResult)->Result<Self,CallbackFailure>{
        // SHOW_DOT_PAGINATION's real Factory2 branch selects this finite class.
        // Other requested classes fail the original cast, not an empty adapter.
        Ok(Self::Dots(cast_declared_view::<PageIndicatorDots>(&value)?.member()))
    }
    pub fn member(&self)->&ViewMember<PageIndicatorDots>{match self{Self::Dots(value)=>value}}
    pub fn rooted(&self)->Result<ViewResult,CallbackFailure>{self.member().rooted()}
    pub fn set_markers_count(&self, count: i32) -> Result<(), CallbackFailure> {
        let dots = self.member().acquire_on_owner()?;
        dots.fields().set_markers_count(dots.view(), count)
    }
    pub fn set_active_marker(&self, page: i32) -> Result<(), CallbackFailure> {
        self.member().acquire_on_owner()?.fields().set_active_marker(page);
        Ok(())
    }
    pub unsafe fn set_scroll(&self, current: i32, total: i32) -> Result<(), CallbackFailure> {
        unsafe { self.member().acquire_on_owner()?.fields().set_scroll(current, total) }
    }
    pub unsafe fn set_should_auto_hide(&self, should: bool) -> Result<(), CallbackFailure> {
        unsafe { self.member().acquire_on_owner()?.fields().set_should_auto_hide(should) }
    }
    /// source is this same getter result held before evaluating the color.
    pub fn set_paint_color(&self,color:i32,source:&ViewResult)->Result<(),CallbackFailure>{
        let dots = self.member().borrow_in_source(source)?
            .ok_or_else(|| crate::boundary("PageIndicator paint receiver differs from its original result"))?;
        dots.fields().set_paint_color(color)
    }
    pub fn pause_animations(&self) -> Result<(), CallbackFailure> {
        self.member().acquire_on_owner()?.fields().pause_animations()
    }
    pub fn skip_animations_to_end(&self) -> Result<(), CallbackFailure> {
        self.member().acquire_on_owner()?.fields().skip_animations_to_end()
    }
}
