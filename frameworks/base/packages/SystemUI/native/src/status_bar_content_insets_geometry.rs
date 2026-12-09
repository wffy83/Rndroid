// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StatusBarContentInsetsProvider.kt geometry helpers. These temporary
//! rectangles are local values; the provider returns/stores the actual Frame
//! Rect objects at the original result allocation points.
pub type Bounds = [i32; 4];

pub fn privacy_chip_bounds(content: Bounds, dot_width: i32, chip_width: i32, rtl: bool) -> Bounds {
    let [left, top, right, bottom] = content;
    if rtl { [left.wrapping_sub(dot_width), top, left.wrapping_add(chip_width), bottom] }
    else { [right.wrapping_sub(chip_width), top, right.wrapping_add(dot_width), bottom] }
}

#[allow(clippy::too_many_arguments)]
pub fn calculate_insets(current_rotation: i32, target_rotation: i32,
    cutout_rectangles: Option<&[Bounds]>, max_bounds: Bounds, status_bar_height: i32,
    min_left: i32, min_right: i32, rtl: bool, dot_width: i32) -> Bounds {
    let rotation_zero = if matches!(current_rotation, 0 | 2) { max_bounds }
        else { [0, 0, max_bounds[3], max_bounds[2]] };
    let logical_width = if matches!(target_rotation, 1 | 3) { rotation_zero[3] } else { rotation_zero[2] };
    let Some(rectangles) = cutout_rectangles.filter(|rectangles| !rectangles.is_empty()) else {
        return [min_left, 0, logical_width.wrapping_sub(min_right), status_bar_height];
    };
    let difference = current_rotation.wrapping_sub(target_rotation);
    let relative = if difference < 0 { difference.wrapping_add(4) } else { difference };
    let width = max_bounds[2].wrapping_sub(max_bounds[0]);
    let height = max_bounds[3].wrapping_sub(max_bounds[1]);
    let status_frame = match relative {
        0 => [0, 0, width, status_bar_height],
        1 => [0, 0, status_bar_height, height],
        2 => [0, height.wrapping_sub(status_bar_height), width, height],
        _ => [width.wrapping_sub(status_bar_height), 0, width, height],
    };
    let mut left = min_left;
    let mut right = min_right;
    for &cutout in rectangles {
        let shares_short_edge = if width < height {
            intersects(status_frame, [0, cutout[1], width, cutout[3]])
        } else if width > height {
            intersects(status_frame, [cutout[0], 0, cutout[2], height])
        } else { false };
        if !shares_short_edge { continue; }
        let touches_left = match relative {
            0 => cutout[0] <= 0, 1 => cutout[3] >= height,
            2 => cutout[2] >= width, _ => cutout[1] <= 0,
        };
        let touches_right = match relative {
            0 => cutout[2] >= width, 1 => cutout[1] <= 0,
            2 => cutout[0] <= 0, _ => cutout[3] >= height,
        };
        let size = if matches!(relative, 0 | 2) { cutout[2].wrapping_sub(cutout[0]) }
            else { cutout[3].wrapping_sub(cutout[1]) };
        if touches_left {
            left = left.max(if rtl { size.wrapping_add(dot_width) } else { size });
        } else if touches_right {
            right = right.max(if !rtl { size.wrapping_add(dot_width) } else { size });
        }
    }
    [left, 0, logical_width.wrapping_sub(right), status_bar_height]
}

fn intersects(a: Bounds, b: Bounds) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}
