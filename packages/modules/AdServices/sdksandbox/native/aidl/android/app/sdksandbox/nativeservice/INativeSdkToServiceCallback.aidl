// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

import android.app.sdksandbox.nativeservice.NativeSandboxedSdk;

/** Sandbox-process bridge back to the one system_server SDK Sandbox authority. */
interface INativeSdkToServiceCallback {
    NativeSandboxedSdk[] getSandboxedSdks(String clientPackageName);
    oneway void logLatenciesFromSandbox(int systemServerToSandboxMillis,
            int sandboxMillis, int method, boolean success);
}
