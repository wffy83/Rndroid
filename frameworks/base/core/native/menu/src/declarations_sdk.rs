// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project

//! Finite APP declarations used when MenuInflater reaches a named XML member.
use super::super::{
    item::ClickListener,
    provider::ActionProvider,
    sdk_abi::{ItemInvoke, MenuDeclaration, MenuDeclarationCalls},
};
use super::{
    acquire_view_reference, callback_failure, check_ui_owner, constructor_context, item_reference,
    provider_sdk, CallbackFailure, ConstructorContext, OwnerLocalValue, Reference, Result, Support,
};
use crate::{native_activity::ActivityCallbackBinding, native_view::{ViewBinding, ViewContext}};
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};

struct Calls {
    instance: Reference,
    resolve: MenuDeclarationCalls<ConstructorContext>,
}
#[derive(Clone)]
pub(crate) struct ExplicitDeclarations(OwnerLocalValue<Calls>);

/// An explicit SDK declaration or the inward edge from Activity's cached inflater.
#[derive(Clone)]
pub(crate) enum DeclaredMenuOwner {
    Explicit(ExplicitDeclarations),
    Activity(ActivityCallbackBinding),
}

fn wrong_thread() -> CallbackFailure {
    CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)
}

pub(super) fn bind(
    input: Option<&MenuDeclaration<'_, ConstructorContext>>,
) -> Result<Option<DeclaredMenuOwner>> {
    input
        .map(|input| {
            let source = OwnerLocalValue::bind(
                Calls {
                    instance: input.instance.clone(),
                    resolve: input.calls,
                },
                None,
            )
            .map_err(|_| wrong_thread())?;
            Ok(DeclaredMenuOwner::Explicit(ExplicitDeclarations(source)))
        })
        .transpose()
}

struct Click {
    instance: Reference,
    call: ItemInvoke,
}

enum ActionClass { View, Provider }

fn construct_reference(invoke: impl FnOnce(*mut bool, *mut Reference) -> *mut c_void)
    -> Result<Option<Reference>> {
    let mut present = false;
    let mut reference = MaybeUninit::uninit();
    callback_failure(invoke(&mut present, reference.as_mut_ptr()))
        .map_err(|cause| native_throwable_sdk::invocation_target_exception_cause(Some(&cause)))?;
    Ok(present.then(|| unsafe { reference.assume_init() }))
}

fn click_failure(cause: CallbackFailure) -> CallbackFailure {
    let invocation = native_throwable_sdk::invocation_target_exception_cause(Some(&cause));
    if native_throwable_sdk::is_exception(&invocation) {
        native_throwable_sdk::runtime_exception_declared_cause("java.lang.RuntimeException", &invocation)
    } else {
        invocation
    }
}

fn click_listener(call: impl Fn(&Reference) -> Result<bool> + Send + Sync + 'static) -> Arc<ClickListener> {
    Arc::new(move |item| {
        let menu = item.menu()?;
        let reference = item_reference(item.clone(), Support::for_menu(&menu)?)?;
        call(&reference)
    })
}

impl DeclaredMenuOwner {
    pub(crate) fn activity(&self) -> Option<&ActivityCallbackBinding> {
        match self {
            Self::Activity(activity) => Some(activity),
            Self::Explicit(_) => None,
        }
    }

    fn construct(
        &self,
        name: &[u16],
        context: &Arc<dyn ViewContext>,
        class: ActionClass,
    ) -> Result<Option<Reference>> {
        let context = constructor_context::for_inflation(context.clone(), context.retained_context()?);
        match self {
            Self::Explicit(owner) => owner.0.with(|calls| {
                let factory = match class {
                    ActionClass::View => calls.resolve.view,
                    ActionClass::Provider => calls.resolve.provider,
                };
                construct_reference(|present, output| unsafe {
                    factory(calls.instance.as_ptr(), name.as_ptr(), name.len(), &context, present, output)
                })
            }).map_err(CallbackFailure::new)?,
            Self::Activity(owner) => owner.retain()?.with_menu_factory(|operations| match class {
                ActionClass::View => operations.construct_view,
                ActionClass::Provider => operations.construct_provider,
            }, |factory| construct_reference(|present, output| unsafe {
                factory(name.as_ptr(), name.len(), &context, present, output)
            })),
        }
    }
    pub(crate) fn click_handler(&self, name: &[u16]) -> Result<Option<Arc<ClickListener>>> {
        let owner = match self {
            Self::Activity(owner) => {
                let method = owner.retain()?.lookup_menu_click(name)?;
                return Ok(method.map(|method| click_listener(move |item| method.invoke(item, click_failure))));
            }
            Self::Explicit(owner) => owner,
        };
        let resolved = owner.0.with(|calls| {
                let mut present = false;
                let mut instance = MaybeUninit::uninit();
                let mut call = MaybeUninit::uninit();
                callback_failure(unsafe {
                    (calls.resolve.click)(
                        calls.instance.as_ptr(),
                        name.as_ptr(),
                        name.len(),
                        &mut present,
                        instance.as_mut_ptr(),
                        call.as_mut_ptr(),
                    )
                })?;
                Ok::<_, CallbackFailure>(present.then(|| unsafe {
                    Click {
                        instance: instance.assume_init(),
                        call: call.assume_init(),
                    }
                }))
            }).map_err(CallbackFailure::new)??;
        let Some(resolved) = resolved else {
            return Ok(None);
        };
        let callback = OwnerLocalValue::bind(resolved, None).map_err(|_| wrong_thread())?;
        Ok(Some(click_listener(move |reference| {
            callback
                .with(|callback| {
                    let mut handled = false;
                    callback_failure(unsafe {
                        (callback.call)(callback.instance.as_ptr(), reference, &mut handled)
                    })
                    .map_err(click_failure)?;
                    Ok(handled)
                })
                .map_err(CallbackFailure::new)?
        })))
    }

    pub(crate) fn action_view(&self, name: &[u16], context: &Arc<dyn ViewContext>) -> Result<Option<ViewBinding>> {
        let Some(reference) = self.construct(name, context, ActionClass::View)? else {
            return Ok(None);
        };
        let view = unsafe { acquire_view_reference(&reference)? };
        check_ui_owner(view.view())?;
        Ok(Some(view.inward_binding()))
    }

    pub(crate) fn action_provider(
        &self,
        name: &[u16],
        context: &Arc<dyn ViewContext>,
    ) -> Result<Option<Arc<ActionProvider>>> {
        self.construct(name, context, ActionClass::Provider)?
            .as_ref().map(provider_sdk::acquire).transpose()
    }
}
