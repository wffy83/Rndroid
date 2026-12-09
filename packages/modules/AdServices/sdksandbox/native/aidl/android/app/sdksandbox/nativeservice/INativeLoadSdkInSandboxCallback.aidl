// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

import android.app.sdksandbox.nativeservice.NativeLoadSdkError;
import android.app.sdksandbox.nativeservice.NativeSandboxedSdk;

/** system_server callback for one provider load performed in the sandbox process. */
oneway interface INativeLoadSdkInSandboxCallback {
    void onLoadSdkSuccess(in NativeSandboxedSdk sdk);
    void onLoadSdkError(in NativeLoadSdkError error);
}
