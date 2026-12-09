// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
import android.content.nativecontent.NativeContentStringUtf16;
import android.content.nativecontent.NativeSyncAccount;
import android.content.nativecontent.NativeSyncExtra;
/** Existing provider/account SyncRequest. Caller identity is captured by ContentService. */
parcelable NativeSyncRequest {
    @nullable NativeSyncAccount account;
    @nullable NativeContentStringUtf16 authority;
    @nullable NativeSyncExtra[] extras;
    boolean isPeriodic;
    long runTimeSeconds;
    long flexTimeSeconds;
}
