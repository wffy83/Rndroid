// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeLaunchIntent;

/** Original ResultInfo values; resultWho uses raw UTF16 units without lossy conversion. */
parcelable NativeResultInfo {
    @nullable int[] resultWho;
    int requestCode;
    int resultCode;
    @nullable NativeLaunchIntent data;
}
