// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native owner of the external TextClassifier notification helper reached by ExtServices.
//! The original Java source remains the behavior baseline for notification callbacks.

mod smart_suggestions_helper;

pub use smart_suggestions_helper::{
    SmartSuggestionsConfig, SmartSuggestionsHelper, SmartSuggestionsLogSession,
};
