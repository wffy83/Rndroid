// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeInstallSessionInfo {
    int sessionId;
    int userId;
    @nullable String installerPackageName;
    @nullable String installerAttributionTag;
    int installerUid;
    @nullable String appPackageName;
    @nullable String resolvedBaseCodePath;
    @nullable byte[] appIconPng;
    @nullable String appLabel;
    float progress;
    boolean sealed;
    boolean active;
    boolean committed;
    boolean destroyed;
    int mode;
    int installReason;
    int installScenario;
    boolean multiPackage;
    boolean staged;
    boolean forceQueryable;
    int parentSessionId;
    int[] childSessionIds;
    boolean sessionReady;
    boolean sessionApplied;
    boolean sessionFailed;
    int sessionErrorCode;
    @nullable String sessionErrorMessage;
    long createdMillis;
    long updatedMillis;
    int installFlags;
    int installLocation;
    long sizeBytes;
    @nullable String originatingUri;
    int originatingUid;
    @nullable String referrerUri;
    String[] grantedRuntimePermissions;
    String[] whitelistedRestrictedPermissions;
    int autoRevokePermissionsMode;
    int rollbackDataPolicy;
    int packageSource;
    int requireUserAction;
    boolean preapprovalRequested;
    boolean applicationEnabledSettingPersistent;
    int pendingUserActionReason;
}
