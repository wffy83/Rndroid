// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase.releaseMemory→SQLiteGlobal's original JNI replacement.
//! No APP copy of SQLite or new cache/allocator lives at this public API seam.
// API: M:android.database.sqlite.SQLiteDatabase#releaseMemory()
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_release_memory()->i32{
    extern "C"{
        // ABI-INTEROP: NativeReleaseMemory
        fn native_sqlite_global_release_memory()->i32;
    }
    native_sqlite_global_release_memory()
}
