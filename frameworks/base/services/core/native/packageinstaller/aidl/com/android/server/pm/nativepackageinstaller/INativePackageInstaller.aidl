// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

import com.android.server.pm.nativepackageinstaller.INativeInstallConstraintsCallback;
import com.android.server.pm.nativepackageinstaller.INativePackageInstallerCallback;
import com.android.server.pm.nativepackageinstaller.INativePackageInstallerSession;
import com.android.server.pm.nativepackageinstaller.INativePackageInstallerStatusCallback;
import com.android.server.pm.nativepackageinstaller.NativeInstallConstraints;
import com.android.server.pm.nativepackageinstaller.NativeInstallSessionInfo;
import com.android.server.pm.nativepackageinstaller.NativeInstallSessionParams;

interface INativePackageInstaller {
    int createSession(in NativeInstallSessionParams params, String installerPackageName,
            @nullable String installerAttributionTag, int userId);
    void updateSessionAppIcon(int sessionId, in @nullable byte[] appIconPng);
    void updateSessionAppLabel(int sessionId, @nullable String appLabel);
    void abandonSession(int sessionId);
    INativePackageInstallerSession openSession(int sessionId);
    @nullable NativeInstallSessionInfo getSessionInfo(int sessionId);
    NativeInstallSessionInfo[] getAllSessions(int userId);
    NativeInstallSessionInfo[] getMySessions(String installerPackageName, int userId);
    NativeInstallSessionInfo[] getStagedSessions();
    void registerCallback(INativePackageInstallerCallback callback, int userId);
    void unregisterCallback(INativePackageInstallerCallback callback);
    void uninstall(String packageName, long versionCode, String callerPackageName, int flags,
            int userId, INativePackageInstallerStatusCallback callback);
    void uninstallExistingPackage(String packageName, long versionCode, String callerPackageName,
            int userId, INativePackageInstallerStatusCallback callback);
    void installExistingPackage(String packageName, int installFlags, int installReason, int userId,
            in String[] allowlistedPermissions, INativePackageInstallerStatusCallback callback);
    void setPermissionsResult(int sessionId, boolean accepted);
    void bypassNextStagedInstallerCheck(boolean value);
    void bypassNextAllowedApexUpdateCheck(boolean value);
    void disableVerificationForUid(int uid);
    void setAllowUnlimitedSilentUpdates(@nullable String installerPackageName);
    void setSilentUpdatesThrottleTime(long throttleTimeSeconds);
    void checkInstallConstraints(String installerPackageName, in String[] packageNames,
            in NativeInstallConstraints constraints, long timeoutMillis,
            INativeInstallConstraintsCallback callback);
}
