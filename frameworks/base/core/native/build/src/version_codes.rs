// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Build.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Build.VERSION_CODES numeric API constants, no VM metadata.
/// Original Android Build CUR_DEVELOPMENT value or operation.
pub const CUR_DEVELOPMENT: i32 = 10000;
/// Original Android Build BASE value or operation.
pub const BASE: i32 = 1;
/// Original Android Build BASE_1_1 value or operation.
pub const BASE_1_1: i32 = 2;
/// Original Android Build CUPCAKE value or operation.
pub const CUPCAKE: i32 = 3;
/// Original Android Build DONUT value or operation.
pub const DONUT: i32 = 4;
/// Original Android Build ECLAIR value or operation.
pub const ECLAIR: i32 = 5;
/// Original Android Build ECLAIR_0_1 value or operation.
pub const ECLAIR_0_1: i32 = 6;
/// Original Android Build ECLAIR_MR1 value or operation.
pub const ECLAIR_MR1: i32 = 7;
/// Original Android Build FROYO value or operation.
pub const FROYO: i32 = 8;
/// Original Android Build GINGERBREAD value or operation.
pub const GINGERBREAD: i32 = 9;
/// Original Android Build GINGERBREAD_MR1 value or operation.
pub const GINGERBREAD_MR1: i32 = 10;
/// Original Android Build HONEYCOMB value or operation.
pub const HONEYCOMB: i32 = 11;
/// Original Android Build HONEYCOMB_MR1 value or operation.
pub const HONEYCOMB_MR1: i32 = 12;
/// Original Android Build HONEYCOMB_MR2 value or operation.
pub const HONEYCOMB_MR2: i32 = 13;
/// Original Android Build ICE_CREAM_SANDWICH value or operation.
pub const ICE_CREAM_SANDWICH: i32 = 14;
/// Original Android Build ICE_CREAM_SANDWICH_MR1 value or operation.
pub const ICE_CREAM_SANDWICH_MR1: i32 = 15;
/// Original Android Build JELLY_BEAN value or operation.
pub const JELLY_BEAN: i32 = 16;
/// Original Android Build JELLY_BEAN_MR1 value or operation.
pub const JELLY_BEAN_MR1: i32 = 17;
/// Original Android Build JELLY_BEAN_MR2 value or operation.
pub const JELLY_BEAN_MR2: i32 = 18;
/// Original Android Build KITKAT value or operation.
pub const KITKAT: i32 = 19;
/// Original Android Build KITKAT_WATCH value or operation.
pub const KITKAT_WATCH: i32 = 20;
/// Original Android Build L value or operation.
pub const L: i32 = 21;
/// Original Android Build LOLLIPOP value or operation.
pub const LOLLIPOP: i32 = 21;
/// Original Android Build LOLLIPOP_MR1 value or operation.
pub const LOLLIPOP_MR1: i32 = 22;
/// Original Android Build M value or operation.
pub const M: i32 = 23;
/// Original Android Build N value or operation.
pub const N: i32 = 24;
/// Original Android Build N_MR1 value or operation.
pub const N_MR1: i32 = 25;
/// Original Android Build O value or operation.
pub const O: i32 = 26;
/// Original Android Build O_MR1 value or operation.
pub const O_MR1: i32 = 27;
/// Original Android Build P value or operation.
pub const P: i32 = 28;
/// Original Android Build Q value or operation.
pub const Q: i32 = 29;
/// Original Android Build R value or operation.
pub const R: i32 = 30;
/// Original Android Build S value or operation.
pub const S: i32 = 31;
/// Original Android Build S_V2 value or operation.
pub const S_V2: i32 = 32;
/// Original Android Build TIRAMISU value or operation.
pub const TIRAMISU: i32 = 33;
/// Original Android Build UPSIDE_DOWN_CAKE value or operation.
pub const UPSIDE_DOWN_CAKE: i32 = 34;
/// SDK-visible declared constants for the CTS codename consistency sample. The
/// platform-only hidden L alias is absent from that sample's reflection surface.
/// This is fixed test data, not a reflection or class registry.
pub const DECLARED: &[(&str, i32)] = &[
    ("CUR_DEVELOPMENT", CUR_DEVELOPMENT),
    ("BASE", BASE),
    ("BASE_1_1", BASE_1_1),
    ("CUPCAKE", CUPCAKE),
    ("DONUT", DONUT),
    ("ECLAIR", ECLAIR),
    ("ECLAIR_0_1", ECLAIR_0_1),
    ("ECLAIR_MR1", ECLAIR_MR1),
    ("FROYO", FROYO),
    ("GINGERBREAD", GINGERBREAD),
    ("GINGERBREAD_MR1", GINGERBREAD_MR1),
    ("HONEYCOMB", HONEYCOMB),
    ("HONEYCOMB_MR1", HONEYCOMB_MR1),
    ("HONEYCOMB_MR2", HONEYCOMB_MR2),
    ("ICE_CREAM_SANDWICH", ICE_CREAM_SANDWICH),
    ("ICE_CREAM_SANDWICH_MR1", ICE_CREAM_SANDWICH_MR1),
    ("JELLY_BEAN", JELLY_BEAN),
    ("JELLY_BEAN_MR1", JELLY_BEAN_MR1),
    ("JELLY_BEAN_MR2", JELLY_BEAN_MR2),
    ("KITKAT", KITKAT),
    ("KITKAT_WATCH", KITKAT_WATCH),
    ("LOLLIPOP", LOLLIPOP),
    ("LOLLIPOP_MR1", LOLLIPOP_MR1),
    ("M", M),
    ("N", N),
    ("N_MR1", N_MR1),
    ("O", O),
    ("O_MR1", O_MR1),
    ("P", P),
    ("Q", Q),
    ("R", R),
    ("S", S),
    ("S_V2", S_V2),
    ("TIRAMISU", TIRAMISU),
    ("UPSIDE_DOWN_CAKE", UPSIDE_DOWN_CAKE),
];
