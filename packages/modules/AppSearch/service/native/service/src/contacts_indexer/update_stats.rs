// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContactsUpdateStats fields, mutated on the same indexer executor.
use native_framework::native_array_map::ArrayMap;
/// Original one-update statistics allocation, not a global stats/state registry.
#[derive(Default)]
pub struct ContactsUpdateStats {
    /// Original UNKNOWN=0, DELTA=1 or FULL=2 update type.
    pub update_type: i32,
    /// Original ArraySet<Integer> membership, sharing Framework's signed-hash array machinery.
    pub update_statuses: ArrayMap<i32, ()>,
    /// Original deletion status membership.
    pub delete_statuses: ArrayMap<i32, ()>,
    /// Original update/delete wall-clock start.
    pub update_and_delete_start_ms: i64,
    /// Original failed old/new contact update count.
    pub update_failed: i32,
    /// Original successful old/new contact update count.
    pub update_succeeded: i32,
    /// Original unchanged contact count.
    pub update_skipped: i32,
    /// Original total old/new contact update count.
    pub total_to_update: i32,
    /// Original new contact update count.
    pub new_to_update: i32,
    /// Original failed deletion count excluding NOT_FOUND at the helper callback.
    pub delete_failed: i32,
    /// Original successful deletion count.
    pub delete_succeeded: i32,
    /// Original total deletion count.
    pub total_to_delete: i32,
}
impl ContactsUpdateStats {
    /// Original clear resets these same fields and both occupied membership arrays.
    pub fn clear(&mut self) {
        self.update_type = 0;
        self.update_statuses.clear();
        self.delete_statuses.clear();
        self.update_and_delete_start_ms = 0;
        self.update_failed = 0;
        self.update_succeeded = 0;
        self.update_skipped = 0;
        self.new_to_update = 0;
        self.total_to_update = 0;
        self.delete_failed = 0;
        self.delete_succeeded = 0;
        self.total_to_delete = 0;
    }
}
