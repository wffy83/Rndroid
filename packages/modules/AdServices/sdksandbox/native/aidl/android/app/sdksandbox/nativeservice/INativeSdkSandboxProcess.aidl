// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

import android.app.sdksandbox.nativeservice.INativeLoadSdkInSandboxCallback;
import android.app.sdksandbox.nativeservice.INativeSdkSandboxProcessInitializationCallback;
import android.app.sdksandbox.nativeservice.INativeSdkToServiceCallback;
import android.app.sdksandbox.nativeservice.INativeUnloadSdkCallback;
import android.app.sdksandbox.nativeservice.NativeSdkLoadRequest;

/** Per-client process endpoint hosted in the real SDK sandbox process. */
oneway interface INativeSdkSandboxProcess {
    void initialize(in INativeSdkToServiceCallback sdkToService,
            boolean customizedSdkContextEnabled,
            in INativeSdkSandboxProcessInitializationCallback callback);
    void loadSdk(in NativeSdkLoadRequest request,
            in INativeLoadSdkInSandboxCallback callback);
    void unloadSdk(String sdkName, in INativeUnloadSdkCallback callback);
}
