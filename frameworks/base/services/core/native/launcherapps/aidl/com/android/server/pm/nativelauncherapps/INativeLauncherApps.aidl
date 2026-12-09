// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.INativeAppsChangedListener;
import com.android.server.pm.nativelauncherapps.INativeInstallerSessionListener;
import com.android.server.pm.nativelauncherapps.INativeLauncherIntentSender;
import com.android.server.pm.nativelauncherapps.INativeShortcutChangeListener;
import com.android.server.pm.nativelauncherapps.NativeLauncherAction;
import com.android.server.pm.nativelauncherapps.NativeLauncherRequest;
import com.android.server.pm.nativelauncherapps.NativeLauncherResult;
import com.android.server.pm.nativelauncherapps.NativeShortcutQuery;
import com.android.server.pm.nativelauncherapps.NativeActivityInfo;
import com.android.server.pm.nativelauncherapps.NativeApplicationInfo;
import com.android.server.pm.nativelauncherapps.NativeComponent;
import com.android.server.pm.nativepackageinstaller.NativeInstallSessionInfo;
import com.android.server.pm.nativepackageinstaller.INativePackageInstallerCallback;
import com.android.server.pm.nativeshortcut.NativeShortcutInfo;
import android.window.IDumpCallback;

/** @hide Same LauncherApps authority; selected reads retain their original method shape. */
interface INativeLauncherApps {
    NativeLauncherResult query(in NativeLauncherRequest request);
    NativeLauncherResult execute(in NativeLauncherAction action);
    @nullable INativeLauncherIntentSender createLaunchToken(in NativeLauncherRequest request);

    void registerAppsChangedListener(in @nullable char[] callingPackage,
            in INativeAppsChangedListener listener);
    void unregisterAppsChangedListener(in INativeAppsChangedListener listener);
    void registerShortcutChangeCallback(String callingPackage, in NativeShortcutQuery query,
            in INativeShortcutChangeListener listener);
    void unregisterShortcutChangeCallback(String callingPackage,
            in INativeShortcutChangeListener listener);
    void registerInstallerSessionListener(String callingPackage,
            in INativeInstallerSessionListener listener);
    void unregisterInstallerSessionListener(in INativeInstallerSessionListener listener);

    @nullable NativeActivityInfo[] getLauncherActivities(in @nullable char[] callingPackage,
            in @nullable char[] packageName, int userId);
    @nullable NativeActivityInfo resolveLauncherActivityInternal(
            in @nullable char[] callingPackage, in @nullable NativeComponent component, int userId);
    boolean isPackageEnabled(in @nullable char[] callingPackage,
            in @nullable char[] packageName, int userId);
    boolean isActivityEnabled(in @nullable char[] callingPackage,
            in @nullable NativeComponent component, int userId);
    @nullable NativeApplicationInfo getApplicationInfo(in @nullable char[] callingPackage,
            in @nullable char[] packageName, int flags, int userId);
    @nullable NativeActivityInfo[] getShortcutConfigActivities(in @nullable char[] callingPackage,
            in @nullable char[] packageName, int userId);
    NativeInstallSessionInfo[] getAllSessions(in @nullable char[] callingPackage);
    void registerPackageInstallerCallback(in @nullable char[] callingPackage,
            in INativePackageInstallerCallback callback);
    boolean hasShortcutHostPermission(in @nullable char[] callingPackage);
    NativeShortcutInfo[] getShortcuts(in @nullable char[] callingPackage,
            in NativeShortcutQuery query, int userId);
    void registerDumpCallback(in @nullable IDumpCallback callback);
    void unRegisterDumpCallback(in @nullable IDumpCallback callback);
}
