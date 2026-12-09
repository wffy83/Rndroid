// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ButtonDropTarget fields and cold TextView subclass operations.
//! Delete and Secondary own their distinct fields on their original View declarations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    drop_target_handler::DropTargetHandler, launcher::Launcher,
};
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use native_text_view_client::TextView;
use native_view_client::{
    ConstructorContext, View, ViewMember, ViewOwner, ViewResult, ViewWeak,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

pub const TOOLTIP_DEFAULT: i32 = 0;
pub struct ButtonDropTargetClassFields {
    temp_coordinates: once_cell::sync::OnceCell<std::sync::Mutex<[i32; 2]>>,
}
impl ButtonDropTargetClassFields {
    pub fn new() -> Self {
        Self {
            temp_coordinates: once_cell::sync::OnceCell::new(),
        }
    }
    pub fn initialize(&self) {
        self.temp_coordinates
            .get_or_init(|| std::sync::Mutex::new([0; 2]));
    }
}
pub struct ButtonDropTarget {
    activity: RefCell<Option<Weak<Launcher>>>,
    handler: RefCell<Option<Rc<DropTargetHandler>>>,
    view: RefCell<Option<ViewWeak>>,
    bar: RefCell<Option<ViewWeak<crate::drop_target_bar::DropTargetBar>>>,
    active: Cell<bool>,
    accessible_drag: Cell<bool>,
    drag_distance_threshold: Cell<i32>,
    drawable_size: Cell<i32>,
    drawable_padding: Cell<i32>,
    text: RefCell<Option<CharSequence>>,
    drawable: RefCell<Option<Drawable>>,
    text_visible: Cell<bool>,
    icon_visible: Cell<bool>,
    text_multi_line: Cell<bool>,
    tooltip: RefCell<Option<native_application_abi::Reference>>,
    tooltip_location: Cell<i32>,
}
impl ButtonDropTarget {
    pub fn uninitialized() -> Self {
        Self {
            activity: RefCell::new(None),
            handler: RefCell::new(None),
            view: RefCell::new(None),
            bar: RefCell::new(None),
            active: Cell::new(false),
            accessible_drag: Cell::new(false),
            drag_distance_threshold: Cell::new(0),
            drawable_size: Cell::new(0),
            drawable_padding: Cell::new(0),
            text: RefCell::new(None),
            drawable: RefCell::new(None),
            text_visible: Cell::new(false),
            icon_visible: Cell::new(false),
            text_multi_line: Cell::new(false),
            tooltip: RefCell::new(None),
            tooltip_location: Cell::new(TOOLTIP_DEFAULT),
        }
    }
    pub fn initialize(
        &self,
        context: &ConstructorContext,
        result: &ViewResult,
        expected: &Weak<Launcher>,
    ) -> Result<(), CallbackFailure> {
        let original = result.weak_binding()?;
        let old = self.view.replace(Some(original));
        drop(old);
        // Original instance initializers run after the complete TextView super,
        // before this constructor performs ActivityContext.lookupContext.
        self.text_visible.set(true);
        self.icon_visible.set(true);
        self.text_multi_line.set(true);
        let activity = crate::views::activity_context::lookup_launcher(Some(context), expected)?;
        let old = self.activity.replace(Some(Rc::downgrade(&activity)));
        drop(old);
        // Original getter constructs a distinct DropTargetHandler for each button.
        let handler = activity.get_drop_target_handler()?;
        // Own the actual handler; its Activity backedge stays weak.
        let old = self.handler.replace(Some(handler));
        drop(old);
        let resources = result
            .view()
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.drag_distance_threshold.set(
            resources
                .dimension(crate::r::DRAG_DISTANCE_THRESHOLD)
                .map_err(|e| e.into_callback_failure())?,
        );
        self.drawable_size.set(
            resources
                .dimension(crate::r::DROP_TARGET_BUTTON_DRAWABLE_SIZE)
                .map_err(|e| e.into_callback_failure())?,
        );
        self.drawable_padding.set(
            resources
                .dimension(crate::r::DROP_TARGET_BUTTON_DRAWABLE_PADDING)
                .map_err(|e| e.into_callback_failure())?,
        );
        Ok(())
    }
    pub fn original_view_field(&self) -> Result<ViewWeak, CallbackFailure> {
        self.view
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn activity(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.activity
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn finish_inflate(&self, view: &View) -> Result<(), CallbackFailure> {
        // TextView's superclass onFinishInflate is the inherited empty View method.
        let text = TextView::original_text(view, false)?;
        let old = self.text.replace(text.clone());
        drop(old);
        view.set_content_description_sequence(text.as_ref())
    }
    pub fn update_text_resource(&self, view: &View, id: u32) -> Result<(), CallbackFailure> {
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text = resources.text_sequence(id)?;
        TextView::set_text_sequence(view, Some(&text))?;
        let text = TextView::original_text(view, false)?;
        let old = self.text.replace(text.clone());
        drop(old);
        view.set_content_description_sequence(text.as_ref())
    }
    pub unsafe fn set_drawable(&self, view: &View, id: u32) -> Result<(), CallbackFailure> {
        let drawable = view
            .context()?
            .drawable(id)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original Context.getDrawable(...).mutate completes before field assignment.
        drawable.mutate()?;
        let old = self.drawable.replace(Some(drawable.clone()));
        drop(old);
        drawable.set_tint_list(TextView::text_colors(view)?.as_ref())?;
        unsafe { self.update_icon_visibility(view) }
    }
    pub fn set_drop_target_bar(&self, bar: &ViewWeak<crate::drop_target_bar::DropTargetBar>) -> Result<(), CallbackFailure> {
        let old = self.bar.replace(Some(bar.clone()));
        drop(old);
        Ok(())
    }
    fn drawable(&self) -> Result<Drawable, CallbackFailure> {
        self.drawable
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn text(&self) -> Result<CharSequence, CallbackFailure> {
        self.text
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub unsafe fn center_icon(&self, view: &View) -> Result<(), CallbackFailure> {
        let x = if self.text_visible.get() {
            0
        } else {
            let bounds = view.bounds()?;
            let padding = view.padding()?;
            bounds[2]
                .wrapping_sub(bounds[0])
                .wrapping_sub(padding[0])
                .wrapping_sub(padding[2])
                / 2
                - self.drawable_size.get() / 2
        };
        self.drawable()?.set_bounds([
            x,
            0,
            x.wrapping_add(self.drawable_size.get()),
            self.drawable_size.get(),
        ])
    }
    unsafe fn update_icon_visibility(&self, view: &View) -> Result<(), CallbackFailure> {
        if self.icon_visible.get() {
            unsafe { self.center_icon(view) }?;
        }
        let drawable = if self.icon_visible.get() {
            Some(self.drawable()?)
        } else {
            None
        };
        TextView::set_compound_drawables_relative(view, [drawable.as_ref(), None, None, None])?;
        { TextView::set_compound_drawable_padding(
            view,
            if self.icon_visible.get() && self.text_visible.get() {
                self.drawable_padding.get()
            } else {
                0
            },
        ) }
    }
    pub unsafe fn set_text_visible(
        &self,
        view: &View,
        visible: bool,
    ) -> Result<(), CallbackFailure> {
        if !visible {
            return Err(crate::boundary(
                "ButtonDropTarget hidden-text interaction is outside initial Home layout",
            ));
        }
        // The original mText read is nullable. TextUtils.equals and setText
        // accept that null; only an actual later CharSequence dereference fails.
        let text = self.text.borrow().clone();
        if self.text_visible.get() != visible || {
            let current = TextView::original_text(view, false)?;
            !native_text_utils_client::equals(text.as_ref(), current.as_ref())?
        } {
            self.text_visible.set(visible);
            TextView::set_text_sequence(view, text.as_ref())?;
            unsafe { self.update_icon_visibility(view) }?;
        }
        Ok(())
    }
    pub unsafe fn set_icon_visible(
        &self,
        view: &View,
        visible: bool,
    ) -> Result<(), CallbackFailure> {
        if self.icon_visible.get() != visible {
            self.icon_visible.set(visible);
            unsafe { self.update_icon_visibility(view) }?;
        }
        Ok(())
    }
    pub fn set_text_multi_line(
        &self,
        view: &View,
        multi: bool,
    ) -> Result<(), CallbackFailure> {
        if self.text_multi_line.get() != multi {
            self.text_multi_line.set(multi);
            TextView::set_single_line(view, !multi)?;
            TextView::set_max_lines(view, if multi { 2 } else { 1 })?;
            TextView::set_input_type(view, if multi { 1 | 0x20000 } else { 1 })?;
        }
        Ok(())
    }
    pub fn set_tooltip_location(&self, location: i32) -> Result<(), CallbackFailure> {
        self.tooltip_location.set(location);
        if self.tooltip.borrow().is_some() {
            return Err(crate::boundary(
                "ButtonDropTarget live PopupWindow dismissal is outside cold Home",
            ));
        }
        Ok(())
    }
    pub unsafe fn on_size_changed(
        &self,
        view: &View,
        w: i32,
        h: i32,
        oldw: i32,
        oldh: i32,
    ) -> Result<(), CallbackFailure> {
        TextView::on_size_changed_super(view, w, h, oldw, oldh)?;
        unsafe { self.center_icon(view) }
    }
    pub unsafe fn is_text_truncated(
        &self,
        view: &View,
        mut width: i32,
    ) -> Result<bool, CallbackFailure> {
        let padding = view.padding()?;
        width = width.wrapping_sub(padding[0].wrapping_add(padding[2]));
        if self.icon_visible.get() {
            width = width.wrapping_sub(
                self.drawable()?
                    .intrinsic_width()?
                    .wrapping_add(TextView::compound_drawable_padding(view)?),
            );
        }
        if width <= 0 {
            return Ok(true);
        }
        // Evaluate the nullable mText argument before getPaint; ellipsize
        // performs its own original null dereference after argument evaluation.
        let text = self.text.borrow().clone();
        let paint = TextView::text_paint(view)?;
        let first = native_text_utils_client::ellipsize(
            text.as_ref(),
            Some(&paint),
            width as f32,
            Some(native_text_utils_client::TruncateAt::End),
        )?;
        if !self.text_multi_line.get() {
            let text = self.text.borrow().clone();
            return Ok(!native_text_utils_client::equals(
                text.as_ref(),
                Some(&first),
            )?);
        }
        let text = self.text.borrow().clone();
        if native_text_utils_client::equals(text.as_ref(), Some(&first))? {
            return Ok(false);
        }
        let text = self.text.borrow().clone();
        let start = first.length()?;
        let end = self.text()?.length()?;
        let remainder = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .sub_sequence(start, end)?;
        let paint = TextView::text_paint(view)?;
        let second = native_text_utils_client::ellipsize(
            Some(&remainder),
            Some(&paint),
            width as f32,
            Some(native_text_utils_client::TruncateAt::End),
        )?;
        let text = self.text.borrow().clone();
        let end = first.length()?;
        let prefix = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .sub_sequence(0, end)?;
        if !native_text_utils_client::equals(Some(&prefix), Some(&first))? {
            return Ok(true);
        }
        // Preserve the original (surprising) secondLine.length end index and
        // evaluate both arguments before dereferencing the saved mText receiver.
        let text = self.text.borrow().clone();
        let start = first.length()?;
        let end = second.length()?;
        let suffix = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .sub_sequence(start, end)?;
        Ok(!native_text_utils_client::equals(
            Some(&suffix),
            Some(&second),
        )?)
    }
    pub fn is_text_clipped_vertically(
        &self,
        view: &View,
        height: i32,
    ) -> Result<bool, CallbackFailure> {
        let mut paint = TextView::paint(view)?;
        let metrics = paint.font_metrics_int()?;
        let metrics = metrics.fields()?;
        let first_count = TextView::line_count(view)?;
        let lines = if first_count <= 0 {
            1
        } else {
            TextView::line_count(view)?
        };
        let text_height = lines.wrapping_mul(metrics[3].wrapping_sub(metrics[0]));
        let padding = view.padding()?;
        Ok(text_height
            .wrapping_add(padding[1])
            .wrapping_add(padding[3])
            >= height)
    }
    pub unsafe fn resize_text_to_fit(&self, view: &View) -> Result<f32, CallbackFailure> {
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let minimum = crate::utilities::Utilities::px_to_sp(
            resources
                .dimension(crate::r::BUTTON_DROP_TARGET_MIN_TEXT_SIZE)
                .map_err(|e| e.into_callback_failure())? as f32,
        )?;
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let step = crate::utilities::Utilities::px_to_sp(
            resources
                .dimension(crate::r::BUTTON_DROP_TARGET_RESIZE_TEXT_INCREMENT)
                .map_err(|e| e.into_callback_failure())? as f32,
        )?;
        let mut size = crate::utilities::Utilities::px_to_sp(TextView::text_size(view)?)?;
        let measured = view.measured_size()?;
        while unsafe { self.is_text_truncated(view, measured[0]) }?
            || self.is_text_clipped_vertically(view, measured[1])?
        {
            size -= step;
            if size < minimum {
                size = minimum;
                TextView::set_text_size(view, 2, size)?;
                break;
            }
            TextView::set_text_size(view, 2, size)?;
        }
        Ok(size)
    }
}

/// Actual ButtonDropTarget interface of the two finite subclasses. It is a
/// typed member of the same View, never another Android listener allocation.
#[derive(Clone)]
pub enum Button {
    Delete(ViewMember<crate::delete_drop_target::DeleteDropTarget>),
    Secondary(ViewMember<crate::secondary_drop_target::SecondaryDropTarget>),
}

impl Button {
    pub fn from_result(result: &ViewResult) -> Result<Self, CallbackFailure> {
        Self::try_from_result(result)?.ok_or_else(|| {
            native_throwable_sdk::class_cast_message(Some(
                &"View cannot be cast to ButtonDropTarget".to_utf16_vec(),
            ))
        })
    }

    pub(crate) fn try_from_result(result: &ViewResult) -> Result<Option<Self>, CallbackFailure> {
        if let Some(view) = crate::delete_drop_target::CLASS.borrow(result)? {
            return Ok(Some(Self::Delete(view.member())));
        }
        if let Some(view) = crate::secondary_drop_target::CLASS.borrow(result)? {
            return Ok(Some(Self::Secondary(view.member())));
        }
        Ok(None)
    }

    pub fn result(&self) -> Result<ViewResult, CallbackFailure> {
        match self {
            Self::Delete(member) => member.rooted(),
            Self::Secondary(member) => member.rooted(),
        }
    }

    pub fn with_view<R>(
        &self,
        owner: &ViewOwner<'_>,
        body: impl FnOnce(&ButtonDropTarget, &View) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        match self {
            Self::Delete(member) => {
                let view = member.acquire(owner)?;
                body(&view.fields().button, view.view())
            }
            Self::Secondary(member) => {
                let view = member.acquire(owner)?;
                body(&view.fields().button, view.view())
            }
        }
    }
}
