// Copyright (C) 1997, 2013, Oracle and/or its affiliates.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original HashSet default construction over the one mature Core HashMap.
#![deny(missing_docs)]
use native_application_abi::Reference;

/// Original class's independent backing map. No table or PRESENT entry is
/// allocated by its constructor; future element operations remain unpaired.
pub struct HashSet {
    _map: crate::native_integer_hash_map::HashMap<Reference, Reference>,
}
impl HashSet {
    /// Original HashSet() executes exactly new HashMap() for this one instance.
    pub fn new() -> Self {
        // This constructor-only private map never admits any entries or invokes
        // Reference::clone. Selected operational families bind their own V.
        Self { _map: unsafe { crate::native_integer_hash_map::HashMap::new() } }
    }
}
impl Default for HashSet {
    fn default() -> Self { Self::new() }
}
/// Default constructor API projection in the same original CoreOj product.
pub mod sdk_owner;
/// Original HashSet's selected nullable String collection operations. The one
/// backing table/iteration algorithm remains in the mature Core HashMap owner.
pub mod string_set;
/// The actual MAIN object-value HashSet family used by ExtendedEditText. Its
/// map and iterator stay in the same original Core HashMap owner.
pub mod main_object;
/// Same original set backed by the Core ComponentName-key HashMap family.
pub mod component_set;
/// Original HashSet of canonical File objects, backed by the same Core HashMap/PRESENT.
pub mod file_set;
/// Same Core HashSet for the finite permanently resident, default-identity object profile.
pub mod resident_identity;
