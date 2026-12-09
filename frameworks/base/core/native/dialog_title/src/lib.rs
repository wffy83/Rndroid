// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DialogTitle protected measurement on the SAME TextView allocation.
use native_handler_runtime::CallbackFailure;
use crate::native_text_view::{TextView, TextViewParentMethods};
use crate::native_view::{ConstructorResources, ViewContext, ViewObject};
use std::sync::Arc;
mod r { include!(concat!(env!("OUT_DIR"), "/dialog_title_ids.rs")); }
struct DialogTitleMethods;

static DIALOG_TITLE_METHODS: std::sync::LazyLock<Arc<DialogTitleMethods>> =
    std::sync::LazyLock::new(|| Arc::new(DialogTitleMethods));
impl TextViewParentMethods for DialogTitleMethods {
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("com.android.internal.widget.DialogTitle"))
    }
    unsafe fn measure_text_view(&self, owner: &TextView, spec: [i32; 2], read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        owner.measure_text_super(spec[0], spec[1], read)?;
        let Some(layout) = owner.layout_reference()? else { return Ok(()); };
        let count = layout.layout().line_count()?;
        if count > 0 && layout.layout().ellipsis_count(count - 1)? > 0 {
            owner.set_single_line(false, read)?;
            owner.set_max_lines(2)?;
            let view = owner.inherited_view();
            let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut attributes = theme.obtain_styled_attributes_null_classified(&r::TEXTAPPEARANCE,
                r::TEXT_APPEARANCE_MEDIUM_ATTR, r::TEXT_APPEARANCE_MEDIUM_STYLE)?;
            let size = attributes.get_dimension_pixel_size(r::TEXTAPPEARANCE_TEXTSIZE, 0)?;
            if size != 0 { owner.set_text_size(0, size as f32)?; }
            attributes.recycle_classified()?;
            owner.measure_text_super(spec[0], spec[1], read)?;
        }
        Ok::<_, CallbackFailure>(())
    }
}
/// Original DialogTitle constructors; this class has no additional Android fields.
pub struct DialogTitle;
impl DialogTitle {
    /// Same TextView super with its actual declaring methods and exact XML cursor.
    /// # Safety
    /// Actual Context/hierarchy owner and source through every constructor callback/RETURN.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser, source: u32) -> Result<(Arc<TextView>, crate::native_view::ViewReference), CallbackFailure> {
        Self::new_styled(context, ids, Some(parser), source,
            [native_system_resources_client::styleables::TEXTVIEWSTYLE, 0])
    }
    /// All original constructor forms use the SAME TextView state and this actual override.
    /// # Safety
    /// Same original Context/parser/component owner and complete source through RETURN.
    pub unsafe fn new_styled(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: Option<&mut native_system_resources_client::XmlResourceParser>, source: u32, style: [u32; 2])
        -> Result<(Arc<TextView>, crate::native_view::ViewReference), CallbackFailure> {
        TextView::new_styled_with_parent(context, ids, parser, source, style,
            crate::native_view::declaration_name!("com.android.internal.widget.DialogTitle"), (None, DIALOG_TITLE_METHODS.clone()))
    }
}
