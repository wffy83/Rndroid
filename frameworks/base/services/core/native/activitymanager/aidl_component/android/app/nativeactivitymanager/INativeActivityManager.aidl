// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

import android.app.nativeactivitythread.INativeApplicationThread;
import android.app.nativeactivitythread.NativeBroadcastRequest;
import android.app.nativeactivitythread.NativeBroadcastResult;
import android.app.nativeactivitythread.NativeIntent;
import android.app.nativeactivitythread.NativeReceiverRegistration;
import android.app.nativeactivitythread.NativeServiceBindingRequest;
import android.app.nativeactivitythread.NativeServiceForegroundRequest;
import android.app.nativeactivitythread.NativeServiceRequest;
import android.app.nativeactivitythread.NativeStickyResult;
import android.app.nativeactivitythread.NativeComponentName;
import android.app.nativestrictmode.INativeUnsafeIntentStrictModeCallback;
import android.app.nativestrictmode.NativeViolationReport;
import android.app.nativeactivitymanager.NativePendingIntentRequest;
import android.app.nativeactivitymanager.NativeContentProviderAppProcessHandoff;
import android.content.nativecontent.INativeContentProviderConnection;
import android.content.nativecontent.INativeExternalProviderToken;
import android.content.nativecontent.NativeAcquiredExternalProvider;
import android.content.nativecontent.NativeContentProviderAcquireResult;
import android.content.nativecontent.NativePublishedContentProvider;
import android.net.Uri;

/** @hide Native component lifecycle extension attached to the one AOSP `activity` Binder. */
interface INativeActivityManager {
    void attachApplication(in INativeApplicationThread applicationThread, long startSeq);
    void finishAttachApplication(long startSeq);
    void publishService(in IBinder serviceToken, in NativeIntent intent,
            in @nullable IBinder endpoint);
    void unbindFinished(in IBinder serviceToken, in NativeIntent intent, boolean doRebind);
    void serviceDoneExecuting(in IBinder serviceToken, int type, int startId, int result);
    NativeStickyResult registerReceiver(in NativeReceiverRegistration registration);
    void unregisterReceiver(in IBinder receiver);
    int broadcastIntent(in NativeBroadcastRequest request);
    void finishReceiver(in NativeBroadcastResult result);
    @nullable NativeComponentName startService(in NativeServiceRequest request);
    int stopService(in NativeServiceRequest request);
    void setServiceForeground(in NativeServiceForegroundRequest request);
    boolean shouldServiceTimeOut(in NativeComponentName component, in IBinder serviceToken);
    int bindService(in NativeServiceBindingRequest request);
    boolean unbindService(in IBinder connection);
    void updateServiceGroup(in IBinder connection, int group, int importance);
    @nullable IBinder getPendingIntent(in NativePendingIntentRequest request);
    void addPackageDependency(String packageName);

    // API-34 ContentProviderHelper remains on the one ActivityManager Binder extension. These are
    // the same D05 carriers consumed by ContentResolver/ActivityThread; AMS never returns a
    // second manager Binder or duplicates ProviderInfo/connection/token state.
    NativeContentProviderAcquireResult acquireProvider(String callingPackage, String authority,
            int userId, int referenceKind, long readyTimeoutMillis);
    boolean adjustProviderRefs(INativeContentProviderConnection connection,
            int stableDelta, int unstableDelta);
    void removeProvider(INativeContentProviderConnection connection, boolean stable);
    void unstableProviderDied(INativeContentProviderConnection connection);
    @nullable NativeAcquiredExternalProvider acquireExternalProvider(String authority, int userId,
            String callingTag, INativeExternalProviderToken token, long readyTimeoutMillis);
    boolean removeExternalProvider(INativeExternalProviderToken token, String authority,
            int userId, long generation);
    void appNotRespondingViaProvider(INativeContentProviderConnection connection);
    void publishContentProviders(IBinder caller, long processGeneration, long packageGeneration,
            in @nullable NativePublishedContentProvider[] providers);
    NativeContentProviderAppProcessHandoff takeContentProviderAppProcessHandoff(long startSeq);
    int getCurrentUserId();
    @nullable String getTagForIntentSender(in @nullable IBinder target, @nullable String prefix);
    void registerStrictModeCallback(in INativeUnsafeIntentStrictModeCallback callback);
    void handleApplicationStrictModeViolation(@nullable IBinder app, int penaltyMask,
            in NativeViolationReport info);
    // UserController retains Binder identity and the original name cookie; no registration replay.
    void registerUserSwitchObserver(in @nullable IBinder observer, @nullable String name);
    void unregisterUserSwitchObserver(in @nullable IBinder observer);
    int getPackageProcessState(String packageName, @nullable String callingPackage);
    // The Rust AIDL backend rejects this original unstructured Parcelable.
    // Framework's canonical component_binder.rs implements this same contract
    // and descriptor, preserving the local object or original Uri.CREATOR body.
    int checkUriPermission(in Uri uri, int pid, int uid, int modeFlags,
            int userId, @nullable IBinder callerToken);
    oneway void getMimeTypeFilterAsync(in Uri uri, int userId, in IBinder resultCallback);
}
