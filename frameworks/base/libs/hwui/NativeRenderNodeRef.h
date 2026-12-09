/* SPDX-License-Identifier: Apache-2.0 */
#pragma once

#include <utils/StrongPointer.h>

namespace android::uirenderer {
class CallbackResult;
class RenderNode;

// Only the SAME minimal listener fields, with no native strong/back-edge. The
// actual containing holder keeps its original native strong through reset RETURN.
class NativeRenderNodeDataRef {
public:
    NativeRenderNodeDataRef() = default;
    explicit NativeRenderNodeDataRef(RenderNode* node);
    NativeRenderNodeDataRef(const NativeRenderNodeDataRef&) = delete;
    NativeRenderNodeDataRef& operator=(const NativeRenderNodeDataRef&) = delete;
    NativeRenderNodeDataRef(NativeRenderNodeDataRef&& other) noexcept;
    NativeRenderNodeDataRef& operator=(NativeRenderNodeDataRef&& other) noexcept;
    ~NativeRenderNodeDataRef();
    void reset(RenderNode* node, CallbackResult& result);

private:
    static void retire(void* node, void* result);
    const void* mData = nullptr;
};

// One real owning sp plus that same node's fields. get/-> are ordinary borrows;
// no access expands source roots. Native holders reset in their own operation.
class NativeRenderNodeRef {
public:
    NativeRenderNodeRef() = default;
    explicit NativeRenderNodeRef(RenderNode* node);
    NativeRenderNodeRef(const sp<RenderNode>& node);
    NativeRenderNodeRef(const NativeRenderNodeRef&) = delete;
    NativeRenderNodeRef& operator=(const NativeRenderNodeRef&) = delete;
    NativeRenderNodeRef(NativeRenderNodeRef&& other) noexcept;
    NativeRenderNodeRef& operator=(NativeRenderNodeRef&& other) noexcept;
    ~NativeRenderNodeRef();
    RenderNode* get() const;
    RenderNode* operator->() const;
    RenderNode& operator*() const;
    explicit operator bool() const;
    void reset(CallbackResult& result);

private:
    sp<RenderNode> mNode;
    NativeRenderNodeDataRef mData;
};
} // namespace android::uirenderer
