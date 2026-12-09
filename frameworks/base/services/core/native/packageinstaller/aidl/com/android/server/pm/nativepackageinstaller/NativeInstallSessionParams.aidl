// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeInstallSessionParams {
    int mode;
    int installFlags;
    int installLocation;
    long sizeBytes;
    @nullable String appPackageName;
    @nullable byte[] appIconPng;
    @nullable String appLabel;
    @nullable String originatingUri;
    int originatingUid;
    @nullable String referrerUri;
    @nullable String abiOverride;
    @nullable String volumeUuid;
    @nullable String requestedInstallerPackageName;
    boolean multiPackage;
    int packageSource;
    boolean staged;
    long requiredInstalledVersionCode;
    int rollbackDataPolicy;
    boolean forceQueryableOverride;
    int requireUserAction;
    boolean applicationEnabledSettingPersistent;
    boolean requestUpdateOwnership;
    int installReason;
    int installScenario;
    String[] grantedPermissions;
    String[] deniedPermissions;
    String[] whitelistedRestrictedPermissions;
    int autoRevokePermissionsMode;
    int dataLoaderType;
    @nullable String dataLoaderPackageName;
    @nullable String dataLoaderClassName;
    @nullable String dataLoaderArguments;
}
