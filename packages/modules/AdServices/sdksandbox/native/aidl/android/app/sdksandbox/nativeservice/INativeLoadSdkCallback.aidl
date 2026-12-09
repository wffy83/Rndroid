// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

import android.app.sdksandbox.nativeservice.NativeLoadSdkError;
import android.app.sdksandbox.nativeservice.NativeSandboxedSdk;

/** Application callback for one asynchronous load request. */
oneway interface INativeLoadSdkCallback {
    void onLoadSdkSuccess(in NativeSandboxedSdk sdk, long timeSystemServerCalledApp);
    void onLoadSdkFailure(in NativeLoadSdkError error, long timeSystemServerCalledApp);
}
