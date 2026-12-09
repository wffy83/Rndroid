// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
/** SyncStats' nine counters in the original Parcelable order. */
parcelable NativeSyncStats {
    long numAuthExceptions;
    long numIoExceptions;
    long numParseExceptions;
    long numConflictDetectedExceptions;
    long numInserts;
    long numUpdates;
    long numDeletes;
    long numEntries;
    long numSkippedEntries;
}
