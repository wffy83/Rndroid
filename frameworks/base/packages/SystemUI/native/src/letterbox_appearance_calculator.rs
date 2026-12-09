// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LetterboxAppearanceCalculator, retaining the original Rects used by the status bar.

use crate::{
    dump_manager::Dumpable,
    letterbox_background_provider::LetterboxBackgroundProvider,
    light_bar_controller::LightBarController,
    status_bar_bounds_provider::Bounds,
};
use native_handler_runtime::CallbackFailure;
use native_rect_client::Rect;
use native_status_bar_icon_sdk::arrays::{AppearanceRegion, AppearanceRegions, Letterboxes};
use std::sync::Arc;

const APPEARANCE_LIGHT_STATUS_BARS: i32 = 8;
const APPEARANCE_SEMI_TRANSPARENT_STATUS_BARS: i32 = 1 << 5;

#[derive(Clone)]
struct Appearance {
    flags: i32,
    regions: AppearanceRegions,
}

pub(crate) struct LetterboxAppearanceCalculator {
    background: Arc<LetterboxBackgroundProvider>,
    light_bar: Arc<LightBarController>,
}

impl LetterboxAppearanceCalculator {
    pub(crate) fn new(
        light_bar: Arc<LightBarController>, background: Arc<LetterboxBackgroundProvider>,
    ) -> Arc<Self> {
        Arc::new(Self {
            background,
            light_bar,
        })
    }

    pub(crate) fn calculate(
        &self, flags: i32, regions: &AppearanceRegions, letterboxes: &Letterboxes, bounds: Bounds,
    ) -> Result<(i32, AppearanceRegions), CallbackFailure> {
        let output = self.calculate_appearance(flags, regions, letterboxes, bounds)?;
        Ok((output.flags, output.regions))
    }

    fn calculate_appearance(
        &self, flags: i32, regions: &AppearanceRegions, letterboxes: &Letterboxes, bounds: Bounds,
    ) -> Result<Appearance, CallbackFailure> {
        if self.background.is_multi_colored() || intersects_icons(letterboxes, bounds)? {
            return Ok(Appearance { flags: flags | APPEARANCE_SEMI_TRANSPARENT_STATUS_BARS, regions: regions.clone() });
        }
        let mut adjusted = Vec::new();
        for index in 0..regions.len()? {
            let region = regions.get(index as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            adjusted.push(sanitize_region(region, letterboxes)?);
        }
        for index in 0..letterboxes.len()? {
            let item = letterboxes.get(index as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (_, inner, outer) = item.fields()?;
            let outer_flags = self.outer_appearance()?;
            for bounds in outer_bounds(inner.values()?, outer.values()?) {
                let [left, top, right, bottom] = bounds;
                if left >= right || top >= bottom {
                    continue;
                }
                let rect = Rect::new()?;
                rect.set(bounds)?;
                adjusted.push(AppearanceRegion::new(outer_flags, Some(&rect))?);
            }
        }
        let output = AppearanceRegions::new(adjusted.len().try_into()
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?)?;
        for (index, region) in adjusted.iter().enumerate() {
            output.set(index as i32, Some(region))?;
        }
        Ok(Appearance { flags: flags & !APPEARANCE_SEMI_TRANSPARENT_STATUS_BARS, regions: output })
    }

    fn outer_appearance(&self) -> Result<i32, CallbackFailure> {
        use native_contrast_color_util_sdk::calculate_contrast;
        let background = self.background.color();
        let (light_appearance, dark_appearance) = self.light_bar.appearance_icon_colors();
        let dark_contrast = calculate_contrast(dark_appearance, background)?;
        let light_contrast = calculate_contrast(light_appearance, background)?;
        if light_contrast > dark_contrast {
            Ok(APPEARANCE_LIGHT_STATUS_BARS)
        } else {
            Ok(0)
        }
    }
}

impl Dumpable for LetterboxAppearanceCalculator {}

fn sanitize_region(region: AppearanceRegion, letterboxes: &Letterboxes) -> Result<AppearanceRegion, CallbackFailure> {
    let (appearance, bounds) = region.fields()?;
    let bounds = bounds.values()?;
    for index in 0..letterboxes.len()? {
        let details = letterboxes.get(index as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (_, inner, outer) = details.fields()?;
        if outer.values()? == bounds {
            return AppearanceRegion::new(appearance, Some(&inner));
        }
    }
    Ok(region)
}

fn intersects_icons(letterboxes: &Letterboxes, bounds: Bounds) -> Result<bool, CallbackFailure> {
    for index in 0..letterboxes.len()? {
        let details = letterboxes.get(index as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (_, inner, _) = details.fields()?;
        let inner = inner.values()?;
        if overlaps(inner, bounds.start) || overlaps(inner, bounds.end) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn contains(rect: [i32; 4], bounds: [i32; 4]) -> bool {
    rect[0] < rect[2] && rect[1] < rect[3]
        && rect[0] <= bounds[0] && rect[1] <= bounds[1] && rect[2] >= bounds[2] && rect[3] >= bounds[3]
}

fn overlaps(rect: [i32; 4], bounds: [i32; 4]) -> bool {
    !contains(rect, bounds) && !contains(bounds, rect)
        && rect[0] < bounds[2] && bounds[0] < rect[2] && rect[1] < bounds[3] && bounds[1] < rect[3]
}

fn outer_bounds(inner: [i32; 4], outer: [i32; 4]) -> [[i32; 4]; 4] {
    let [left, top, right, bottom] = outer;
    [
        [left, top, inner[0], bottom],
        [left, top, right, inner[1]],
        [inner[2], top, right, bottom],
        [left, inner[3], right, bottom],
    ]
}

#[cfg(test)]
mod tests {
    use super::{outer_bounds, overlaps};

    #[test]
    fn letterbox_overlap_with_start_or_end_requires_scrim() {
        assert!(overlaps([50, 50, 150, 150], [0, 0, 100, 100]));
        assert!(overlaps([150, 50, 250, 150], [200, 0, 300, 100]));
    }

    #[test]
    fn letterbox_containment_does_not_require_scrim() {
        assert!(!overlaps([0, 0, 101, 101], [0, 0, 100, 100]));
        assert!(!overlaps([199, 0, 301, 101], [200, 0, 300, 100]));
        assert!(!overlaps([25, 25, 75, 75], [0, 0, 100, 100]));
    }

    #[test]
    fn letterbox_outer_bounds_preserve_left_top_right_bottom_order() {
        assert_eq!(
            outer_bounds([25, 0, 75, 100], [0, 0, 100, 100]),
            [[0, 0, 25, 100], [0, 0, 100, 0], [75, 0, 100, 100], [0, 100, 100, 100]]
        );
    }
}
