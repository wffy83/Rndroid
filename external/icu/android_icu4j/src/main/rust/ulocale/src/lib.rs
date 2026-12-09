// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Selected stateless locale-ID operations, private in the Soong graph to the
//! original locale owner. No default state or business-side parser copy.
#![allow(missing_docs)]
mod for_locale;
mod language_tag;
mod locale_id;
mod locale_ids;
mod name;
pub use locale_id::{
    base_name, keyword_value, normalized_base, normalized_name, parts, script, variant, Parts,
};
pub use name::{
    for_language_tag, for_locale_name, get_name, legacy_type_fallback, ForLocaleError, NameContext,
};
