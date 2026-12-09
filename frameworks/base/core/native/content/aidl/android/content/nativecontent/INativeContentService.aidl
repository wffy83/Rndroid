// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.INativeContentObserver;
import android.content.nativecontent.NativeContentUri;
import android.content.nativecontent.NativeSyncAccount;
import android.content.nativecontent.NativeSyncExtra;
import android.content.nativecontent.NativeSyncRequest;
import android.content.nativecontent.NativeContentStringUtf16;

/** Observer subset of Android's existing `content` service; sync remains its original owner. */
interface INativeContentService {
    boolean registerContentObserver(in NativeContentUri uri, boolean notifyForDescendants,
            INativeContentObserver observer, int userId, int targetSdkVersion);
    void unregisterContentObserver(INativeContentObserver observer);
    void notifyChange(in NativeContentUri[] uris, @nullable INativeContentObserver observer,
            boolean observerWantsSelfNotifications, int flags, int userId,
            int targetSdkVersion, String callingPackage);
    @nullable String getSyncAdapterPackageAsUser(String accountType, String authority, int userId);
    void requestSync(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority, in @nullable NativeSyncExtra[] extras,
            @nullable String callingPackage);
    void syncAsUser(in NativeSyncRequest request, int userId, @nullable String callingPackage);
    void cancelSyncAsUser(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority, int userId);
    void cancelRequest(in NativeSyncRequest request);
    boolean getSyncAutomaticallyAsUser(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority, int userId);
    void setSyncAutomaticallyAsUser(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority, boolean enabled, int userId);
    int getIsSyncableAsUser(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority, int userId);
    void setIsSyncableAsUser(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority, int syncable, int userId);
    void addPeriodicSync(in @nullable NativeSyncAccount account, in @nullable NativeContentStringUtf16 authority,
            in @nullable NativeSyncExtra[] extras, long periodSeconds);
    void removePeriodicSync(in @nullable NativeSyncAccount account, in @nullable NativeContentStringUtf16 authority,
            in @nullable NativeSyncExtra[] extras);
    NativeSyncRequest[] getPeriodicSyncs(in @nullable NativeSyncAccount account,
            in @nullable NativeContentStringUtf16 authority);
}
