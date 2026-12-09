// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

import com.android.server.integrity.nativeappintegrity.NativeIntegrityFormula;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntegrityRule {
    // Exactly one complete pre-order formula tree. Empty, truncated, overlong, or malformed
    // childCount encodings are rejected by the owner before a rule set is persisted.
    NativeIntegrityFormula[] formulaNodes;
    // IntegrityRule: deny=0, force-allow=1.
    int effect;
}
