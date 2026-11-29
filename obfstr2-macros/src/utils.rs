// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

/// 把 `bN!` 返回的字节容器还原为目标定宽原语容器（`StackU16` / `HeapU16` 等）。
pub(crate) fn wrap_primitive(
    inner: TokenStream2,
    n: usize,
    main_type_path: TokenStream2,
) -> TokenStream2 {
    wrap_primitive_ty(inner, quote!(#main_type_path::<#n>))
}

/// 与 [`wrap_primitive`] 相同，但 `main_type_path` 已包含完整泛型参数。
///
/// 供没有类型别名的容器使用（如 `StackBuffer<u128, N>` / `HeapBuffer<u128, N>`）。
pub(crate) fn wrap_primitive_ty(inner: TokenStream2, main_type_path: TokenStream2) -> TokenStream2 {
    quote! {
        {
            let mut __wide_bytes = #inner;
            let mut __wide_buf = #main_type_path::new();
            let __wide_res = __wide_buf
                .extend_from_zeroable_primitive_slice_le(&*__wide_bytes);
            // 仅 drop 即可：Buffer 的 Drop 已对整段 capacity 执行 volatile 清零。
            drop(__wide_bytes);
            unsafe { __wide_res.unwrap_unchecked() };
            __wide_buf
        }
    }
}
