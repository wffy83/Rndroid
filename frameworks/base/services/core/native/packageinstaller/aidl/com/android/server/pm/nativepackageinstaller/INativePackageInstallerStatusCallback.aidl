// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

import com.android.server.pm.nativepackageinstaller.NativeInstallResult;

oneway interface INativePackageInstallerStatusCallback {
    void onUserActionRequired(int sessionId, String action, int reason);
    void onPendingStreaming(int sessionId, String message);
    void onResult(in NativeInstallResult result);
}
