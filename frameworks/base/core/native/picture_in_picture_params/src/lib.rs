// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original PictureInPictureParams value constructed by a new ActivityRecord.
//!
//! This is the closed, default-Builder construction path, not a general PiP API
//! implementation. No non-empty producer is exposed: adding an options/APP/Parcel
//! producer requires its actual typed fields and aliases before this domain can
//! grow. In particular, an unknown action or aspect ratio cannot become null.

#[cfg(not(native_framework_libcore))]
extern crate self as native_picture_in_picture_params;

use std::sync::Arc;

// The sole represented construction assigns all ten original nullable fields
// null. This construction provenance is immutable; it is not a heuristic based
// on a missing Native producer, a selected application, or a running sample.
enum Construction {
    DefaultBuilder,
}

/// One original parameter object produced by the currently paired Builder path.
pub struct PictureInPictureParams {
    construction: Construction,
}

/// The argument-less original Builder, whose nullable fields all start unset.
/// Setters, copyOnlySet and Parcel construction are intentionally not published.
pub struct Builder {
    construction: Construction,
}

impl Builder {
    /// Original new PictureInPictureParams.Builder(), before any setter.
    #[allow(clippy::new_without_default)] // Only the actual original Builder construction is exposed.
    pub fn new() -> Self {
        Self { construction: Construction::DefaultBuilder }
    }

    /// Original Builder.build creates a distinct parameter object for this Record.
    pub fn build(self) -> Arc<PictureInPictureParams> {
        Arc::new(PictureInPictureParams { construction: self.construction })
    }
}

impl PictureInPictureParams {
    /// Original toString for this exact default-Builder construction: getAspectRatio
    /// returns null (not getAspectRatioFloat's 0.0), expanded ratio/source/text stay null, seamless
    /// resize defaults true. No unrepresented non-empty field is guessed null.
    pub fn java_to_string(&self) -> String {
        match self.construction {
            Construction::DefaultBuilder => "PictureInPictureParams( aspectRatio=null expandedAspectRatio=null sourceRectHint=null hasSetActions=false hasSetCloseAction=false isAutoPipEnabled=false isSeamlessResizeEnabled=true title=null subtitle=null isLaunchIntoPip=false)".to_owned(),
        }
    }

    /// Original equals for the represented default-Builder objects: all ten nullable
    /// fields are null. A new construction variant must provide its actual comparisons.
    pub fn equals(&self, other: &Self) -> bool {
        match (&self.construction, &other.construction) {
            (Construction::DefaultBuilder, Construction::DefaultBuilder) => true,
        }
    }
    /// Original empty(): each tested nullable field is unset in this exact
    /// constructor domain. A future non-empty producer cannot use this variant.
    pub fn empty(&self) -> bool {
        match self.construction {
            Construction::DefaultBuilder => true,
        }
    }

    /// Original null mIsLaunchIntoPip means false, not an inferred task default.
    pub fn is_launch_into_pip(&self) -> bool {
        match self.construction {
            Construction::DefaultBuilder => false,
        }
    }

    /// Original copy constructor for the represented value. There are no set
    /// reference fields in this construction; the outer object is still distinct.
    pub fn copy_of(other: &Self) -> Arc<Self> {
        match other.construction {
            Construction::DefaultBuilder => Builder::new().build(),
        }
    }
}
