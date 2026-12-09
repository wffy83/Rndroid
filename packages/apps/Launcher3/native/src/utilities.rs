// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original Utilities class-static Android state.
//! The selected AllApps AlphabeticIndex consumer uses the original trim
//! Pattern; unused transform matrices are not new path dependencies.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
#[path="utilities/drop_target.rs"] mod drop_target;
#[path="utilities/recents.rs"] mod recents;

pub struct Utilities {
    trim_pattern: native_regex_client::Pattern,
    pub atleast_p: bool,
    pub atleast_q: bool,
    pub atleast_r: bool,
    pub atleast_s: bool,
    pub atleast_t: bool,
    pub atleast_u: bool,
    test_harness: AtomicBool,
    matrix: once_cell::sync::OnceCell<native_graphics_matrix_sdk::Matrix>,
    inverse_matrix: once_cell::sync::OnceCell<native_graphics_matrix_sdk::Matrix>,
}
impl Utilities {
    /// Original pointInView's half-open bounds and slop, on the same View.
    pub fn point_in_view(view:&native_view_client::View,x:f32,y:f32,slop:f32)->Result<bool,CallbackFailure>{
        Self::get()?;
        if !(x>= -slop&&y>= -slop){return Ok(false);}
        let bounds=view.bounds()?;
        Ok(x<bounds[2].wrapping_sub(bounds[0])as f32+slop&&y<bounds[3].wrapping_sub(bounds[1])as f32+slop)
    }
    /// Original Utilities.isRtl(Resources), after that class's actual clinit.
    pub fn is_rtl(resources: &native_system_resources_client::Resources) -> Result<bool, CallbackFailure> {
        Self::get()?;
        Ok(resources.configuration()?.layout_direction()? == 1)
    }
    /// Original e.getCause() instanceof TransactionTooLargeException OR a
    /// SECOND e.getCause() instanceof DeadObjectException. Native unknown
    /// metadata escapes intact rather than making the WidgetsModel catch true.
    pub fn is_binder_size_error(original: &CallbackFailure) -> Result<bool, CallbackFailure> {
        Self::get()?;
        if native_binder_failure_sdk::original_cause_is_transaction_too_large(original)
            .ok_or_else(|| original.clone())? { return Ok(true); }
        native_binder_failure_sdk::original_cause_is_dead_object(original)
            .ok_or_else(|| original.clone())
    }
    /// Original same-Handler asynchronous public Message callback. Runnable
    /// keeps its one shared callback token through post/removal/recycle.
    pub fn post_async_callback(handler:&native_handler_runtime::Handler,
        runnable:&crate::util::looper_executor::Runnable,source:&native_application_abi::SharedReference)
        ->Result<(),CallbackFailure>{
        Self::get()?;
        runnable.post_async_to(handler,source)
    }
    /// Original Utilities.scaleRectAboutCenter. Rect offset/center arithmetic
    /// wraps as Java int; the per-edge float conversion truncates, not round().
    pub fn scale_rect_about_center(rect: &mut [i32; 4], scale: f32) {
        if scale != 1.0_f32 {
            let cx = rect[0].wrapping_add(rect[2]) >> 1;
            let cy = rect[1].wrapping_add(rect[3]) >> 1;
            rect[0] = rect[0].wrapping_sub(cx);
            rect[1] = rect[1].wrapping_sub(cy);
            rect[2] = rect[2].wrapping_sub(cx);
            rect[3] = rect[3].wrapping_sub(cy);
            for edge in rect.iter_mut() { *edge = (*edge as f32 * scale + 0.5_f32) as i32; }
            rect[0] = rect[0].wrapping_add(cx);
            rect[1] = rect[1].wrapping_add(cy);
            rect[2] = rect[2].wrapping_add(cx);
            rect[3] = rect[3].wrapping_add(cy);
        }
    }
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let trim_pattern = native_regex_client::Pattern::compile(Some(&
            "^[\\s|\\p{javaSpaceChar}]*(.*)[\\s|\\p{javaSpaceChar}]*$".to_utf16_vec()))
            .map_err(native_regex_client::MatchError::into_callback_failure)?;
        // Each original initializer reads the same shared Build.VERSION field;
        // no local property cache, replacement Build state or API-level constant.
        let atleast_p = native_build_version::sdk_int()? >= 28;
        let atleast_q = native_build_version::sdk_int()? >= 29;
        let atleast_r = native_build_version::sdk_int()? >= 30;
        let atleast_s = native_build_version::sdk_int()? >= 31;
        let atleast_t = native_build_version::sdk_int()? >= 33;
        let atleast_u = native_build_version::sdk_int()? >= 34;
        let test_harness = native_activity_manager_graphics_sdk::is_running_in_test_harness()?;
        Ok(Arc::new(Self { trim_pattern, atleast_p, atleast_q, atleast_r,
            atleast_s, atleast_t, atleast_u, test_harness: AtomicBool::new(test_harness),
            matrix: once_cell::sync::OnceCell::new(), inverse_matrix: once_cell::sync::OnceCell::new() }))
    }
    pub fn get() -> Result<Arc<Self>, CallbackFailure> { crate::image::class_fields()?.utilities() }
    /// Original shared scratch matrices, used only on the caller's UI thread.
    /// The private, previously unused fields are allocated on first use; they
    /// retain neither Views nor Context and are never per-call replacements.
    pub fn map_coord_in_self_to_descendant(descendant:&native_view_client::ViewResult,
        root:&native_view_client::ViewResult,point:&mut[f32;2])->Result<(),CallbackFailure>{
        let fields=Self::get()?;
        let matrix=fields.matrix.get_or_try_init(native_graphics_matrix_sdk::Matrix::new)?;
        let inverse=fields.inverse_matrix.get_or_try_init(native_graphics_matrix_sdk::Matrix::new)?;
        matrix.reset()?;
        let mut ancestor=None;
        loop{
            let current=ancestor.as_ref().unwrap_or(descendant);
            if current.member().is_same_object(root.member()){break;}
            let view=current.view();
            matrix.post_translate(view.scroll()?[0].wrapping_neg() as f32,view.scroll()?[1].wrapping_neg() as f32)?;
            matrix.post_concat(&view.matrix()?)?;
            matrix.post_translate(view.bounds()?[0] as f32,view.bounds()?[1] as f32)?;
            let parent=view.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            ancestor=Some(parent.as_view()?.ok_or_else(||native_throwable_sdk::class_cast_message(
                Some(&"ViewParent cannot be cast to android.view.View".to_utf16_vec())))?);
        }
        let current=ancestor.as_ref().unwrap_or(descendant);
        matrix.post_translate(current.view().scroll()?[0].wrapping_neg() as f32,current.view().scroll()?[1].wrapping_neg() as f32)?;
        matrix.invert(inverse)?; // Original ignores false and uses the prior inverse.
        inverse.map_points(Some(point))
    }
    pub fn is_running_in_test_harness() -> Result<bool, CallbackFailure> {
        Ok(Self::get()?.test_harness.load(Ordering::Relaxed))
    }
    pub fn is_boot_completed() -> Result<bool, CallbackFailure> {
        Self::get()?;
        match native_system_properties_read_sdk::get("sys.boot_completed") {
            Ok(value) => Ok(if value.is_empty() { true } else { value == "1" }),
            Err(original) if native_throwable_sdk::is_exception(&original) => {
                native_log_output::debug_nullable(native_log_output::MAIN,
                    Some(&"Launcher.Utilities".to_utf16_vec()),
                    Some(&"Unable to read system properties".to_utf16_vec()))?;
                Ok(true)
            },
            Err(original) => Err(original),
        }
    }
    pub fn trim(input: Option<&[u16]>) -> Result<Vec<u16>, CallbackFailure> {
        let fields = Self::get()?;
        let Some(input) = input else { return Ok(Vec::new()); };
        fields.trim_pattern.matcher(Some(input))?.replace_all(Some(&[36, 49]))
    }
    pub fn create_db_selection_query(column: &str, values: &crate::util::int_array::IntArray)
        -> Result<Vec<u16>, CallbackFailure> {
        // Original fixed Locale.ENGLISH "%s IN (%s)" and IntArray comma-space
        // concatenation. No caller-controlled formatter pattern is interpreted.
        let mut result = column.to_utf16_vec();
        result.extend(" IN (".encode_utf16());
        for index in 0..values.size() {
            if index > 0 { result.extend(", ".encode_utf16()); }
            let value=values.get(index)?;
            result.extend(value.to_string().encode_utf16());
        }
        result.push(b')' as u16);
        Ok(result)
    }
}
