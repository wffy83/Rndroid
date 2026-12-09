// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide Native form of PackageInstaller.SessionCallback for LauncherApps consumers. */
oneway interface INativeInstallerSessionListener {
    void onSessionCreated(int sessionId);
    void onSessionBadgingChanged(int sessionId);
    void onSessionActiveChanged(int sessionId, boolean active);
    void onSessionProgressChanged(int sessionId, float progress);
    void onSessionFinished(int sessionId, boolean success);
}
