// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app;

import android.app.ApplicationErrorReport;
import android.app.IUidObserver;
import android.os.ParcelFileDescriptor;

/**
 * API-34 IActivityManager transaction prefix shared with mature Native callers.
 *
 * Method order is a wire ABI. Native component APIs belong on this Binder's extension, never in
 * this prefix.
 * @hide
 */
interface IActivityManager {
    @nullable ParcelFileDescriptor openContentUri(in String uriString);
    void registerUidObserver(in IUidObserver observer, int which, int cutpoint,
            @nullable String callingPackage);
    void unregisterUidObserver(in IUidObserver observer);
    IBinder registerUidObserverForUids(in IUidObserver observer, int which, int cutpoint,
            String callingPackage, in int[] uids);
    void addUidToObserver(in IBinder observerToken, String callingPackage, int uid);
    void removeUidFromObserver(in IBinder observerToken, String callingPackage, int uid);
    boolean isUidActive(int uid, String callingPackage);
    int getUidProcessState(int uid, in String callingPackage);
    int checkPermission(in @nullable String permission, int pid, int uid);
    oneway void logFgsApiBegin(int apiType, int appUid, int appPid);
    oneway void logFgsApiEnd(int apiType, int appUid, int appPid);
    oneway void logFgsApiStateChanged(int apiType, int state, int appUid, int appPid);

    // API-34 transaction 13. This exact unstructured Parcelable is decoded by the one
    // owner-local libbinder bridge because the Rust AIDL backend rejects unstructured
    // Parcelables. Keep this position and Java wire type synchronized with AOSP.
    void handleApplicationCrash(in IBinder app,
            in ApplicationErrorReport.ParcelableCrashInfo crashInfo);
}
