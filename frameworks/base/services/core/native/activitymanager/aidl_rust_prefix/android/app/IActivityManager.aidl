// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app;

import android.app.IUidObserver;
import android.os.ParcelFileDescriptor;

/**
 * Private Rust-generator input for the published API-34 `activity` Binder.
 *
 * It mechanically retains transactions 1..12 from the canonical sibling source. Transaction
 * 13 uses AOSP's unstructured `ApplicationErrorReport.ParcelableCrashInfo`, which the Rust AIDL
 * backend cannot generate. The canonical source retains that exact declaration; the same
 * Binder's owner-local libbinder bridge handles it. This file is neither separately published
 * nor an API or authority definition.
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
}
