// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import android.content.AttributionSourceState;
import com.android.server.appop.nativeappops.INativeAppOpsActiveCallback;
import com.android.server.appop.nativeappops.INativeAppOpsAsyncNotedCallback;
import com.android.server.appop.nativeappops.INativeAppOpsModeCallback;
import com.android.server.appop.nativeappops.INativeAppOpsNotedCallback;
import com.android.server.appop.nativeappops.INativeAppOpsStartedCallback;
import com.android.server.appop.nativeappops.INativeHistoricalOpsCallback;
import com.android.server.appop.nativeappops.NativeAsyncNotedAppOp;
import com.android.server.appop.nativeappops.NativeAppOpResult;
import com.android.server.appop.nativeappops.NativeAppOpSamplingConfig;
import com.android.server.appop.nativeappops.NativeAppOpTarget;
import com.android.server.appop.nativeappops.NativePackageAppOps;
import com.android.server.appop.nativeappops.NativePackageTags;
import com.android.server.appop.nativeappops.NativeHistoricalOps;
import com.android.server.appop.nativeappops.NativeHistoricalOpsRequest;
import com.android.server.appop.nativeappops.NativeRuntimeAppOpAccessMessage;

/**
 * @hide Owner-specific AppOps surface for Native Framework and Native system applications.
 *
 * The service captures Binder UID/PID and derives attribution trust from the supplied registered
 * token. No caller supplies either authority decision directly.
 */
interface INativeAppOps {
    int checkOperation(int code, in NativeAppOpTarget target, boolean raw);
    int checkAudioOperation(int code, int usage, in NativeAppOpTarget target);

    /** @framework_binder_dispatch com.android.server.appop.AppOpsService */
    NativeAppOpResult noteOperation(int code, in NativeAppOpTarget target,
            boolean shouldCollectAsyncNotedOp, @nullable String message, boolean shouldCollectMessage);
    /** @framework_binder_dispatch com.android.server.appop.AppOpsService */
    NativeAppOpResult startOperation(IBinder clientToken, int code,
            in NativeAppOpTarget target, boolean startIfModeDefault,
            boolean shouldCollectAsyncNotedOp, @nullable String message, boolean shouldCollectMessage,
            int attributionFlags, int attributionChainId);
    void finishOperation(IBinder clientToken, int code, in NativeAppOpTarget target);

    /** @framework_binder_dispatch com.android.server.appop.AppOpsService */
    NativeAppOpResult noteProxyOperation(int code, in AttributionSourceState attributionSource,
            boolean shouldCollectAsyncNotedOp, @nullable String message, boolean shouldCollectMessage,
            boolean skipProxyOperation);
    /** @framework_binder_dispatch com.android.server.appop.AppOpsService */
    NativeAppOpResult startProxyOperation(IBinder clientToken, int code,
            in AttributionSourceState attributionSource, boolean startIfModeDefault,
            boolean shouldCollectAsyncNotedOp, @nullable String message, boolean shouldCollectMessage,
            boolean skipProxyOperation, int proxyAttributionFlags,
            int proxiedAttributionFlags, int attributionChainId);
    void finishProxyOperation(IBinder clientToken, int code,
            in AttributionSourceState attributionSource, boolean skipProxyOperation);

    int checkPackage(int uid, @nullable String packageName);
    int permissionToOpCode(@nullable String permissionName);
    /** @framework_binder_dispatch com.android.server.appop.AppOpsService */
    boolean shouldCollectNotes(int opCode);

    void setUidMode(int code, int uid, int mode);
    void setMode(int code, int uid, String packageName, int mode);
    void resetAllModes(int requestedUserId, @nullable String requestedPackageName);
    void resetPackageOpsNoHistory(String packageName);
    void setAudioRestriction(int code, int usage, int uid, int mode,
            in @nullable String[] exceptionPackages);
    void setCameraAudioRestriction(int mode);

    @nullable NativePackageAppOps[] getPackagesForOps(in @nullable int[] operations);
    @nullable NativePackageAppOps[] getOpsForPackage(int uid, String packageName,
            in @nullable int[] operations);
    @nullable NativePackageAppOps[] getUidOps(int uid, in @nullable int[] operations);
    boolean isOperationActive(int code, int uid, String packageName);
    boolean isProxying(int code, String proxyPackageName, String proxyAttributionTag,
            int proxiedUid, String proxiedPackageName);

    void startWatchingMode(int op, @nullable String packageName, int flags,
            INativeAppOpsModeCallback callback);
    void stopWatchingMode(INativeAppOpsModeCallback callback);
    void startWatchingActive(in int[] operations, INativeAppOpsActiveCallback callback);
    void stopWatchingActive(INativeAppOpsActiveCallback callback);
    void startWatchingStarted(in int[] operations, INativeAppOpsStartedCallback callback);
    void stopWatchingStarted(INativeAppOpsStartedCallback callback);
    void startWatchingNoted(in int[] operations, INativeAppOpsNotedCallback callback);
    void stopWatchingNoted(INativeAppOpsNotedCallback callback);

    void startWatchingAsyncNoted(String packageName, INativeAppOpsAsyncNotedCallback callback);
    void stopWatchingAsyncNoted(String packageName, INativeAppOpsAsyncNotedCallback callback);
    @nullable NativeAsyncNotedAppOp[] extractAsyncOps(String packageName);

    void setUserRestrictions(in String[] enabledRestrictions, IBinder token, int userHandle);
    void setUserRestriction(int code, boolean restricted, IBinder token, int userHandle,
            in NativePackageTags[] excludedPackageTags);
    void removeUser(int userHandle);

    void getHistoricalOps(in NativeHistoricalOpsRequest request,
            INativeHistoricalOpsCallback callback);
    void getHistoricalOpsFromDiskRaw(in NativeHistoricalOpsRequest request,
            INativeHistoricalOpsCallback callback);
    void setHistoryParameters(int mode, long baseSnapshotIntervalMillis,
            int intervalCompressionMultiplier);
    void offsetHistory(long offsetMillis);
    void addHistoricalOps(in NativeHistoricalOps operations);
    void resetHistoryParameters();
    void clearHistory();
    void rebootHistory(long offlineDurationMillis);

    /** @framework_binder_dispatch com.android.server.appop.AppOpsService */
    NativeAppOpSamplingConfig reportRuntimeAppOpAccessMessageAndGetConfig(String packageName,
            int opCode, @nullable String attributionTag, String message);
    @nullable NativeRuntimeAppOpAccessMessage collectRuntimeAppOpAccessMessage();

    void reloadNonHistoricalState();
}
