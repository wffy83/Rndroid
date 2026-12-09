// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

import android.os.IBinder;

/** SDK Binder endpoint plus Package-owned SDK identity attached by system_server. */
parcelable NativeSandboxedSdk {
    IBinder sdkInterface;
    String sdkName;
    String providerPackageName;
    long versionCode;
}
