// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
/** Original one-way ISyncAdapterUnsyncableAccountCallback. */
oneway interface INativeSyncAdapterUnsyncableAccountCallback {
    void onUnsyncableAccountDone(boolean isReady);
}
