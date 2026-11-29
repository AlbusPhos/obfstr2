// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! C 字符串档位入口：`cs1` / `cs2` / `cs3`（低延迟 / 均衡 / 高强度）与 `cs_user`（自定义档）。

use super::b_full_keyed;
use crate::core::{TIER_BALANCED, TIER_HIGH, TIER_LOW, TierParams};
use crate::parse::{KeyPair, ParsedSeq};
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

fn cs_impl(
    payload: ParsedSeq<u8>,
    tier: TierParams,
    keys: Option<KeyPair>,
) -> Result<TokenStream2, String> {
    // 解析层已执行内部 NUL 校验并追加唯一结尾 `\0`，这里直接按含 NUL 的载荷处理。
    let size = payload.len();
    let obf = b_full_keyed(payload.into_vec(), tier, keys)?;
    let ts = obf.tokens;
    let main_type_path = if obf.main_is_heap {
        quote!(::obfstr2::types::cstr::HeapCStr)
    } else {
        quote!(::obfstr2::types::cstr::StackCStr)
    };

    Ok(quote! {
        {
            let bytes = #ts;
            unsafe { #main_type_path::<#size>::from_inner_with_nul(bytes).unwrap_unchecked() }
        }
    })
}

pub fn cs1(payload: ParsedSeq<u8>) -> Result<TokenStream2, String> {
    cs_impl(payload, TIER_LOW, None)
}

pub fn cs2(payload: ParsedSeq<u8>) -> Result<TokenStream2, String> {
    cs_impl(payload, TIER_BALANCED, None)
}

pub fn cs3(payload: ParsedSeq<u8>) -> Result<TokenStream2, String> {
    cs_impl(payload, TIER_HIGH, None)
}

/// 自定义档：以调用方给定的 `TierParams` 混淆 C 字符串载荷。
pub fn cs_user(payload: ParsedSeq<u8>, tier: TierParams) -> Result<TokenStream2, String> {
    cs_impl(payload, tier, None)
}

/// 动态密钥档（均衡档基底）：编译期 `build_key` 加密，运行期 `run_key` 解密。
pub fn cs_key(payload: ParsedSeq<u8>, keys: KeyPair) -> Result<TokenStream2, String> {
    cs_impl(payload, TIER_BALANCED, Some(keys))
}

/// 动态密钥 + 自定义档：以调用方给定的 `TierParams` 混淆 C 字符串载荷。
pub fn cs_key_user(
    payload: ParsedSeq<u8>,
    keys: KeyPair,
    tier: TierParams,
) -> Result<TokenStream2, String> {
    cs_impl(payload, tier, Some(keys))
}
