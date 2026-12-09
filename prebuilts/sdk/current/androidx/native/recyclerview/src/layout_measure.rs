// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecyclerView.LayoutManager measurement helpers, not ViewGroup's
//! different getChildMeasureSpec policy. Grid/Linear share this one library body.
use native_handler_runtime::CallbackFailure;
use native_view_client::View;
pub const MODE_MASK: i32 = 0xc0000000u32 as i32;
pub const UNSPECIFIED: i32 = 0;
pub const EXACTLY: i32 = 0x40000000;
pub const AT_MOST: i32 = 0x80000000u32 as i32;
pub fn mode(spec: i32) -> i32 { spec & MODE_MASK }
pub fn size(spec: i32) -> i32 { spec & !MODE_MASK }
pub fn make_spec(size: i32, mode: i32) -> i32 { (size & !MODE_MASK) | (mode & MODE_MASK) }
pub fn choose_size(spec: i32, desired: i32, minimum: i32) -> i32 {
    match mode(spec) { EXACTLY => size(spec), AT_MOST => size(spec).min(desired.max(minimum)), _ => desired.max(minimum) }
}
pub fn child_measure_spec(parent_size: i32, parent_mode: i32, padding: i32, dimension: i32, can_scroll: bool) -> i32 {
    let available = parent_size.wrapping_sub(padding).max(0);
    let (mut result_size, mut result_mode) = (0, 0);
    if can_scroll {
        if dimension >= 0 { result_size = dimension; result_mode = EXACTLY; }
        else if dimension == -1 {
            match parent_mode { AT_MOST | EXACTLY => { result_size = available; result_mode = parent_mode; }, _ => {} }
        }
    } else if dimension >= 0 { result_size = dimension; result_mode = EXACTLY; }
    else if dimension == -1 { result_size = available; result_mode = parent_mode; }
    else if dimension == -2 {
        result_size = available;
        result_mode = if parent_mode == AT_MOST || parent_mode == EXACTLY { AT_MOST } else { UNSPECIFIED };
    }
    make_spec(result_size, result_mode)
}
pub fn measurement_up_to_date(child_size: i32, spec: i32, dimension: i32) -> bool {
    if dimension > 0 && child_size != dimension { return false; }
    match mode(spec) { UNSPECIFIED => true, AT_MOST => size(spec) >= child_size, EXACTLY => size(spec) == child_size, _ => false }
}
pub unsafe fn should_measure_child(child: &View, width: i32, height: i32, dimensions: [i32; 2], cache_enabled: bool, remeasure: bool)
    -> Result<bool, CallbackFailure> {
    if !remeasure && child.is_layout_requested()? { return Ok(true); }
    if !cache_enabled { return Ok(true); }
    let measured = if remeasure { child.measured_size()? } else { let geometry = child.geometry()?; [geometry[0], geometry[1]] };
    Ok(!measurement_up_to_date(measured[0], width, dimensions[0]) || !measurement_up_to_date(measured[1], height, dimensions[1]))
}
pub unsafe fn default_on_measure(view: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
    let geometry = view.geometry()?;
    let w = choose_size(width, geometry[2].wrapping_add(geometry[4]), view.minimum_width()?);
    let geometry = view.geometry()?;
    let h = choose_size(height, geometry[3].wrapping_add(geometry[5]), view.minimum_height()?);
    view.set_measured_dimension(w, h)
}
