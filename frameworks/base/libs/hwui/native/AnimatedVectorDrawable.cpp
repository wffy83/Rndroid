/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_vector_animator.h"
#include "../PropertyValuesAnimatorSet.h"
#include "../VectorDrawable.h"
#include <log/log.h>

using namespace android::uirenderer;

void* native_hwui_vector_animator_create() {
    auto* animator = new PropertyValuesAnimatorSet();
    animator->incStrong(animator);
    return animator;
}
void native_hwui_vector_animator_release(void* value) {
    auto* animator = static_cast<PropertyValuesAnimatorSet*>(value);
    animator->decStrong(animator);
}
void native_hwui_vector_animator_set_target(void* value, void* tree) {
    static_cast<PropertyValuesAnimatorSet*>(value)->setVectorDrawable(
            static_cast<VectorDrawable::Tree*>(tree));
}
void* native_hwui_vector_animator_group_holder(void* group, int property, float start, float end) {
    return new GroupPropertyValuesHolder(static_cast<VectorDrawable::Group*>(group), property, start, end);
}
void* native_hwui_vector_animator_path_holder(void* path, int property, float start, float end) {
    return new FullPathPropertyValuesHolder(static_cast<VectorDrawable::FullPath*>(path), property, start, end);
}
// ABI-INTEROP: AnimatedVectorDrawable.nCreatePathDataPropertyHolder
void* native_hwui_vector_animator_path_data_holder(void* path, const void* start, const void* end) {
    // The original holder immediately copies both PathData values.
    return new PathDataPropertyValuesHolder(static_cast<VectorDrawable::Path*>(path),
            const_cast<PathData*>(static_cast<const PathData*>(start)),
            const_cast<PathData*>(static_cast<const PathData*>(end)));
}
void* native_hwui_vector_animator_color_holder(void* path, int property, int start, int end) {
    return new FullPathColorPropertyValuesHolder(static_cast<VectorDrawable::FullPath*>(path), property, start, end);
}
void* native_hwui_vector_animator_alpha_holder(void* tree, float start, float end) {
    return new RootAlphaPropertyValuesHolder(static_cast<VectorDrawable::Tree*>(tree), start, end);
}
void native_hwui_vector_animator_float_data(void* holder, const float* data, int length) {
    static_cast<PropertyValuesHolderImpl<float>*>(holder)->setPropertyDataSource(
            const_cast<float*>(data), length);
}
void native_hwui_vector_animator_int_data(void* holder, const int* data, int length) {
    static_cast<PropertyValuesHolderImpl<int>*>(holder)->setPropertyDataSource(
            const_cast<int*>(data), length);
}
void native_hwui_vector_animator_add(void* set, void* holder, void* interpolator,
        int64_t delay, int64_t duration, int repeatCount, int repeatMode) {
    static_cast<PropertyValuesAnimatorSet*>(set)->addPropertyAnimator(
            static_cast<PropertyValuesHolder*>(holder), static_cast<Interpolator*>(interpolator),
            delay, duration, repeatCount, static_cast<RepeatMode>(repeatMode));
}
namespace {
// Original JNI AnimationListenerBridge GlobalRef. Its one source reference
// survives callOnFinished and the post operation, then is released on this same
// callback/destructor thread. The posted Runnable owns its independent source.
class NativeAnimationListener final : public AnimationListener {
public:
    NativeAnimationListener(NativeHwuiVectorFinishedReference callback, int id)
            : mCallback(callback), mId(id) {}
    ~NativeAnimationListener() override {
        if (mCallback.context) onAnimationFinished(nullptr);
    }
    void onAnimationFinished(BaseRenderNodeAnimator*) override {
        LOG_ALWAYS_FATAL_IF(!mCallback.context, "Finished listener twice?");
        mCallback.invoke(mCallback.context, mId);
        const void* context = mCallback.context;
        mCallback.context = nullptr;
        mCallback.release(context);
    }
private:
    NativeHwuiVectorFinishedReference mCallback;
    int mId;
};
}
void native_hwui_vector_animator_start(void* set, const NativeHwuiVectorFinishedReference* callback, int id) {
    static_cast<PropertyValuesAnimatorSet*>(set)->start(new NativeAnimationListener(*callback, id));
}
void native_hwui_vector_animator_end(void* set) {
    static_cast<PropertyValuesAnimatorSet*>(set)->end();
}
void native_hwui_vector_animator_release_unadded_holder(void* holder) {
    delete static_cast<PropertyValuesHolder*>(holder);
}
