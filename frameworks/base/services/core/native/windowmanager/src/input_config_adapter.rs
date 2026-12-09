// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original InputConfigAdapter's two immutable flag tables.

const FEATURES: [(i32, i32, bool); 3] = [(1, 1, false), (2, 1 << 11, false), (4, 1 << 14, false)];
const FLAGS: [(i32, i32, bool); 4] = [(0x10, 1 << 3, false),
    (0x0080_0000, 1 << 4, true), (0x0004_0000, 1 << 9, false), (0x2000_0000, 1 << 10, false)];

pub(in crate::window_manager) fn mask() -> i32 {
    FEATURES.iter().chain(FLAGS.iter()).fold(1 << 6, |mask, (_, config, _)| mask | config)
}
pub(in crate::window_manager) fn input_config(window_type: i32, flags: i32, features: i32) -> i32 {
    fn apply(value: i32, mappings: &[(i32, i32, bool)]) -> i32 {
        mappings.iter().fold(0, |config, (flag, mapped, inverted)|
            config | if (value & flag != 0) != *inverted { *mapped } else { 0 })
    }
    (if window_type == 2013 { 1 << 6 } else { 0 }) | apply(flags, &FLAGS) | apply(features, &FEATURES)
}
