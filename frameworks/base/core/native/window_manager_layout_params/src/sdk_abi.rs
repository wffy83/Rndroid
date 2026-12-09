// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LayoutParams integer fields required by system-bar windows.

/// Selector for a field of the original class, never a different state store.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum IntField {
    /// ViewGroup.LayoutParams.width.
    Width = 0,
    /// ViewGroup.LayoutParams.height.
    Height = 1,
    /// LayoutParams.type.
    WindowType = 2,
    /// LayoutParams.flags.
    Flags = 3,
    /// LayoutParams.privateFlags.
    PrivateFlags = 4,
    /// LayoutParams.format.
    Format = 5,
    /// LayoutParams.gravity.
    Gravity = 6,
    /// LayoutParams.layoutInDisplayCutoutMode.
    CutoutMode = 7,
    /// Original set/getFitInsetsTypes.
    FitInsetsTypes = 8,
    /// Original set/getFitInsetsSides.
    FitInsetsSides = 9,
    /// LayoutParams.softInputMode.
    SoftInputMode = 10,
    /// LayoutParams.screenOrientation.
    ScreenOrientation = 11,
    /// LayoutParams.windowAnimations.
    WindowAnimations = 12,
    /// LayoutParams.inputFeatures.
    InputFeatures = 13,
    /// LayoutParams.insetsFlags.behavior.
    InsetsBehavior = 14,
    /// The original vertical offset from gravity.
    Y = 15,
}
