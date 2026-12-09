// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

import android.os.IBinder;
import android.app.sdksandbox.nativeservice.INativeLoadSdkCallback;
import android.app.sdksandbox.nativeservice.INativeSdkSandboxProcessDeathCallback;
import android.app.sdksandbox.nativeservice.NativeSandboxedSdk;

/** Native Framework client surface published under Android's sdk_sandbox service name. */
interface INativeSdkSandboxManager {
    void addSdkSandboxProcessDeathCallback(String callingPackageName,
            long timeAppCalledSystemServer,
            in INativeSdkSandboxProcessDeathCallback callback);
    void removeSdkSandboxProcessDeathCallback(String callingPackageName,
            long timeAppCalledSystemServer,
            in INativeSdkSandboxProcessDeathCallback callback);
    oneway void loadSdk(String callingPackageName, in IBinder appProcessToken,
            String sdkName, long timeAppCalledSystemServer, in byte[] parameters,
            in INativeLoadSdkCallback callback);
    void unloadSdk(String callingPackageName, String sdkName,
            long timeAppCalledSystemServer);
    NativeSandboxedSdk[] getSandboxedSdks(String callingPackageName,
            long timeAppCalledSystemServer);
    void stopSdkSandbox(String callingPackageName);
    void logLatencyFromSystemServerToApp(String method, int latencyMillis);
}
