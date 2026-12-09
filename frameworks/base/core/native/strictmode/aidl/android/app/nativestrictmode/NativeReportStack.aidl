// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativestrictmode;

import android.app.nativestrictmode.NativeReportFrame;
import android.app.nativestrictmode.NativeReportFile;

/** @hide One original process boundary; no receiver-side unwinding or path lookup. */
parcelable NativeReportStack {
    int arch;
    NativeReportFrame[] frames;
    NativeReportFile[] files;
}
