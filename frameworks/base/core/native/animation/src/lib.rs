// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/Animation.java
// Copyright (C) 2006 The Android Open Source Project

//! Original shared Animation superclass, Alpha/Translate/Set and Transformation.
//! XML loading stays in AnimationUtils. Listener publication, other concrete
//! animation classes and View legacy-animation attachment are not issued here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_view_animation;
#[cfg(not(native_framework_libcore))]
extern crate native_typed_value_owner;

mod alpha;
mod scale;
mod animation;
pub mod animation_sdk;
mod transformation;
pub use alpha::AlphaAnimation;
pub use scale::ScaleAnimation;
pub use animation::{Animation, Description, TranslateInfo, XmlAnimationKind};
pub use crate::native_interpolator_owner::SharedInterpolator;
pub use transformation::Transformation;
