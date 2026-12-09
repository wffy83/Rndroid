// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

/** Folded Native form of LoadSdkException. */
parcelable NativeLoadSdkError {
    int errorCode;
    String message;
    byte[] extraInformation;
}
