// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextUtils.TruncateAt lightweight constants. This is not Layout or
//! an enum/classloader authority; markup stores the SAME MARQUEE class constant.
use crate::native_spannable::{Span, SpanObject};
use once_cell::sync::Lazy;
use std::{any::Any, sync::Arc};

/// Actual original truncation values, in original declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TruncateAt {
    /// Original START.
    Start,
    /// Original MIDDLE.
    Middle,
    /// Original END.
    End,
    /// Original MARQUEE; Resources.StringBlock publishes this constant as span.
    Marquee,
    /// Original END_SMALL.
    EndSmall,
}
static VALUES: Lazy<[Arc<TruncateAt>; 5]> = Lazy::new(|| [Arc::new(TruncateAt::Start),
    Arc::new(TruncateAt::Middle), Arc::new(TruncateAt::End), Arc::new(TruncateAt::Marquee),
    Arc::new(TruncateAt::EndSmall)]);
impl TruncateAt {
    /// Same original class-static allocation, not a fresh enum/markup object.
    pub fn reference(self) -> Arc<Self> { VALUES[self as usize].clone() }
    /// Same original constant projected as a span for StringBlock/text queries.
    pub fn span(self) -> Span { Span::new(self.reference()) }
}
impl SpanObject for TruncateAt { fn as_any(&self) -> &dyn Any { self } }
