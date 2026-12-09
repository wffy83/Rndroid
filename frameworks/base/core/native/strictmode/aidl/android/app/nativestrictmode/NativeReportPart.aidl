// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativestrictmode;

import android.app.nativestrictmode.NativeReportStack;

/** @hide Original class/cause/Binder prefix followed by its original capture. */
parcelable NativeReportPart {
    // Original message code units; Rust String would lose isolated surrogates.
    char[] prefix;
    NativeReportStack stack;
}
