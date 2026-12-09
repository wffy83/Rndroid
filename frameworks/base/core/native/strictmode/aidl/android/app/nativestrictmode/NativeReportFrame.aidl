// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativestrictmode;

/** @hide Original Native diagnostic value; fileIndex >= 0 defers only symbol decoding. */
parcelable NativeReportFrame {
    long relativePc;
    long functionOffset;
    @nullable byte[] mapName;
    @nullable byte[] functionName;
    int fileIndex = -1;
}
