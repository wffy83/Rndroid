// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
import android.content.nativecontent.NativeSyncStats;
/** The original SyncResult completion, retaining already-in-progress separately. */
parcelable NativeSyncResult {
    boolean syncAlreadyInProgress;
    boolean tooManyDeletions;
    boolean tooManyRetries;
    boolean databaseError;
    boolean fullSyncRequested;
    boolean partialSyncUnavailable;
    boolean moreRecordsToGet;
    long delayUntil;
    NativeSyncStats stats;
}
