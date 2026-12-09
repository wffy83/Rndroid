// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text Layout subclasses and their shared TextLine/paragraph
//! machinery. TextPaint, mature Minikin and Skia remain their original owners.
mod sdk;
mod boring;
mod text_line;
mod layout;
mod span_set;
pub mod tab_stops;
pub use crate::native_text_measured_paragraph::{android_bidi, auto_grow, measured_paragraph, TextDirection};
pub mod precomputed;
mod ellipsizer;
pub mod static_layout;
pub mod dynamic_layout;
pub use boring::{BoringLayout, Metrics, Arguments as BoringArguments,
    Ellipsis as BoringEllipsis, is_boring_text};
pub use layout::{Layout, LayoutLease, LayoutRead, HighlightPaint, HighlightPaths, HighlightPaints, Highlights};
#[cfg(not(native_framework_libcore))]
pub use boring::is_boring;
#[cfg(not(native_framework_libcore))]
pub use layout::LayoutTextRead;
pub use layout::desired_width_with_limit;
pub use span_set::SpanSet;

/// Same original Layout.Alignment value, also borrowed by the light style-class facets.
pub use crate::native_text_style_interfaces::Alignment;

