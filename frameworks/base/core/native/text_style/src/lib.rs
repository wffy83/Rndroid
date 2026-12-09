// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text.style primitive and paragraph span objects.
//! Uses the same TextPaint/Paint/Typeface/Canvas and shared buffer facets.
//! Context constructors compile separately in this same original package;
//! the entity retains its own fields/style/Parcelable consumer cohort.
//! higher editing/link/accessibility and complete public SDK remain distinct.

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_style;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_color_state_list;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_drawable;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_typeface;
#[cfg(not(native_framework_libcore))]
extern crate native_render_node;
#[cfg(not(native_framework_libcore))]
extern crate native_spannable;
#[cfg(not(native_framework_libcore))]
extern crate native_text_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_text_style_interfaces;

pub use crate::native_text_style_interfaces::*;
mod dynamic_drawable;
mod character;
pub use character::*;
mod text_appearance;
pub use text_appearance::{TextAppearanceSpan, TextAppearanceContextFields};
mod paragraph;
pub use paragraph::*;
mod parcel;
mod data;
pub use data::{SpellCheckSpan, SuggestionRangeSpan};
mod clickable;
pub use clickable::URLSpan;
#[cfg(not(native_framework_libcore))]
pub use clickable::ClickableState;
