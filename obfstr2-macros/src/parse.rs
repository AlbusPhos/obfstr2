// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! 输入解析层：各宏字面量 / 无符号序列输入 → 统一载荷序列 / 编码结构。
//!
//! 档位适配见 `crate::types`，混淆编排见 `crate::core`。
//! 本文件只保留输入校验（字面量形态、后缀、范围、NUL、UTF-8、文件存在性、密钥合法性），
//! 不做加密与发射。文末为 `*_user!`、`*_key!` 与 `*_key_user!` 的花括号前缀统一解析。

use crate::core::{OpaqueLevel, TIER_BALANCED, TierParams};
use proc_macro2::{Delimiter, Span, TokenStream as TokenStream2, TokenTree};
use std::collections::HashSet;
use std::ops::RangeInclusive;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;

/// 重复数组 `[val; count]` 的编译期最大元素数量上限，防止误写超大长度导致宏宿主进程 OOM。
const MAX_REPEAT_UNITS: usize = 1 << 20;

// ── 隐式分组拆包与一元负号拆分 ────────────────────────────────────────────────

/// 解开 `macro_rules!` 元变量（`:literal` / `:expr`）转发产生的不可见 `None` 分组（所有权版）。
fn unwrap_group(mut expr: syn::Expr) -> syn::Expr {
    loop {
        match expr {
            syn::Expr::Group(group) => expr = *group.expr,
            other => return other,
        }
    }
}

/// `unwrap_group` 的引用版，供数组元素等只需借用、不宜 clone 的场景使用。
fn unwrap_group_ref(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        match expr {
            syn::Expr::Group(group) => expr = &*group.expr,
            other => return other,
        }
    }
}

/// 负号拆分（所有权版）：`42u8` → `(字面量, false)`，`-42u8` → `(字面量, true)`。
pub(crate) fn split_neg(expr: syn::Expr, what: &str) -> syn::Result<(syn::Lit, bool)> {
    match unwrap_group(expr) {
        syn::Expr::Lit(syn::ExprLit { lit, .. }) => Ok((lit, false)),
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => match unwrap_group(*u.expr) {
            syn::Expr::Lit(syn::ExprLit { lit, .. }) => Ok((lit, true)),
            other => Err(syn::Error::new_spanned(
                &other,
                format!("{what}，不支持表达式"),
            )),
        },
        other => Err(syn::Error::new_spanned(
            &other,
            format!("{what}，不支持表达式"),
        )),
    }
}

/// 负号拆分（引用版），供无符号序列元素解析检测非法负号。
fn split_neg_ref<'a>(expr: &'a syn::Expr, what: &str) -> syn::Result<(&'a syn::Lit, bool)> {
    match unwrap_group_ref(expr) {
        syn::Expr::Lit(syn::ExprLit { lit, .. }) => Ok((lit, false)),
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => {
            match unwrap_group_ref(&u.expr) {
                syn::Expr::Lit(syn::ExprLit { lit, .. }) => Ok((lit, true)),
                other => Err(syn::Error::new_spanned(
                    other,
                    format!("{what}，不支持表达式"),
                )),
            }
        }
        other => Err(syn::Error::new_spanned(
            other,
            format!("{what}，不支持表达式"),
        )),
    }
}

// ── 统一序列载荷抽象：`SeqUnit` / `SeqPolicy` / `ParsedSeq<U>` ──────────────────

/// 统一序列载荷的逻辑码元抽象（支持 `u8` / `u16` / `u32` / `u64` / `u128`）。
///
/// 每种目标码元类型自身决定其支持的字面量与数组元素形态：
/// 1. 单元素表达式解析（数组 `[e1, e2, ...]` 与重复数组 `[val; count]`）；
/// 2. 字符串/C 字符串/字节串字面量的码元展开（不支持的形态通过默认方法精准报错）；
/// 3. 统一小端序字节编码（`push_le_bytes`）。
pub(crate) trait SeqUnit: Copy + PartialEq + Sized {
    /// 逻辑零值（用于 NUL 检测与结尾终止符追加，如 `0u8`、`0u16`）。
    const ZERO: Self;
    /// 该码元类型支持的输入形式说明（用于拒绝表达式时的统一错误提示）。
    const EXPECTED_DESC: &'static str;

    /// 从数组元素表达式解析单个码元（自动穿透隐式分组，支持字节/字符字面量）。
    fn from_elem_expr(expr: &syn::Expr, macro_name: &str) -> syn::Result<Self>;

    /// 从 UTF-8 字符串字面量 `"..."` 展开为码元序列。
    fn from_str_lit(lit: &syn::LitStr, macro_name: &str) -> syn::Result<Vec<Self>> {
        Err(syn::Error::new_spanned(
            lit,
            format!("{macro_name} 不支持字符串字面量 `\"...\"`"),
        ))
    }

    /// 从 C 字符串字面量 `c"..."` 展开为码元序列（包含末尾 NUL 终止符 `Self::ZERO`）。
    fn from_cstr_lit(lit: &syn::LitCStr, macro_name: &str) -> syn::Result<Vec<Self>> {
        Err(syn::Error::new_spanned(
            lit,
            format!("{macro_name} 不支持 C 字符串字面量 `c\"...\"`"),
        ))
    }

    /// 从字节串字面量 `b"..."` 展开为码元序列。
    fn from_byte_str_lit(lit: &syn::LitByteStr, macro_name: &str) -> syn::Result<Vec<Self>> {
        Err(syn::Error::new_spanned(
            lit,
            format!("{macro_name} 不支持字节串字面量 `b\"...\"`"),
        ))
    }

    /// 若策略要求 UTF-8（如 `sN!`），校验最终码元序列是否为合法 UTF-8。
    fn validate_utf8(_units: &[Self], _span: Span, _macro_name: &str) -> syn::Result<()> {
        Ok(())
    }

    /// 统一小端序编码追加到字节缓冲区。
    fn push_le_bytes(self, out: &mut Vec<u8>);
}

/// 零值（NUL）校验与终止符策略。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NulPolicy {
    /// 不限制内部零值，也不追加结尾零值（用于 `s!`、`b!`、`w!`、`d!`、`q!` 等）。
    None,
    /// 禁止任何内部零值（发现即报逻辑码元下标）；若序列尚未以 `U::ZERO` 结尾则自动在末尾追加唯一 `U::ZERO`（用于 `cs!`、`cw!`）。
    CStyle,
}

/// 序列解析语义策略配置（输入 AST 形态由 `U: SeqUnit` 自动决定）。
pub(crate) struct SeqPolicy {
    pub(crate) macro_name: &'static str,
    pub(crate) nul: NulPolicy,
    pub(crate) allow_empty: bool,
    /// 仅对 `u8` 生效：强制校验最终序列为合法 UTF-8。
    pub(crate) require_utf8: bool,
}

/// 统一解析后的序列载荷，替代原先分散的 `ParsedWide` / `ParsedCWide` / `ParsedDWords` / `ParsedQWords`。
pub(crate) struct ParsedSeq<U: SeqUnit> {
    pub(crate) units: Vec<U>,
}

#[allow(dead_code)]
impl<U: SeqUnit> ParsedSeq<U> {
    /// 逻辑码元个数（如 UTF-16 码元数、DWORD 个数、含结尾 NUL 的字节数）。
    pub(crate) fn len(&self) -> usize {
        self.units.len()
    }

    /// 序列是否为空。
    pub(crate) fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// 统一序列化为小端字节序列，直接送入 `crate::core` 加密管线。
    pub(crate) fn to_le_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.units.len() * size_of::<U>());
        for &u in &self.units {
            u.push_le_bytes(&mut out);
        }
        out
    }

    /// 取出内部码元向量。
    pub(crate) fn into_vec(self) -> Vec<U> {
        self.units
    }
}

impl<U: SeqUnit> From<Vec<U>> for ParsedSeq<U> {
    fn from(units: Vec<U>) -> Self {
        Self { units }
    }
}

impl From<String> for ParsedSeq<u8> {
    fn from(value: String) -> Self {
        Self {
            units: value.into_bytes(),
        }
    }
}

impl From<&str> for ParsedSeq<u8> {
    fn from(value: &str) -> Self {
        Self {
            units: value.as_bytes().to_vec(),
        }
    }
}

/// 兼容旧命名的类型别名。
pub(crate) type ParsedWide = ParsedSeq<u16>;
pub(crate) type ParsedCWide = ParsedSeq<u16>;
pub(crate) type ParsedDWords = ParsedSeq<u32>;
pub(crate) type ParsedQWords = ParsedSeq<u64>;
pub(crate) type ParsedDQWords = ParsedSeq<u128>;

/// 统一序列解析核心入口（从 `TokenStream2` 解析）。
pub(crate) fn parse_seq<U: SeqUnit>(
    input: TokenStream2,
    policy: &SeqPolicy,
) -> syn::Result<ParsedSeq<U>> {
    let expr: syn::Expr = syn::parse2(input)?;
    parse_seq_from_expr(&expr, policy)
}

/// 统一序列解析核心入口（从已解析的 `syn::Expr` 解析，供 `build_key` 等复用）。
fn parse_seq_from_expr<U: SeqUnit>(
    expr: &syn::Expr,
    policy: &SeqPolicy,
) -> syn::Result<ParsedSeq<U>> {
    let span = expr.span();
    let mut units = Vec::new();

    collect_seq_expr::<U>(expr, policy.macro_name, &mut units)?;

    if !policy.allow_empty && units.is_empty() {
        return Err(syn::Error::new(
            span,
            format!("{} 输入内容不能为空", policy.macro_name),
        ));
    }

    if policy.require_utf8 {
        U::validate_utf8(&units, span, policy.macro_name)?;
    }

    match policy.nul {
        NulPolicy::None => {}
        NulPolicy::CStyle => {
            let has_trailing_nul = units.last() == Some(&U::ZERO);
            let body = if has_trailing_nul {
                &units[..units.len() - 1]
            } else {
                &units[..]
            };
            if let Some(pos) = body.iter().position(|&u| u == U::ZERO) {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "{} 载荷不能包含内部 NUL（码元下标 {pos}）",
                        policy.macro_name
                    ),
                ));
            }
            if !has_trailing_nul {
                units.push(U::ZERO);
            }
        }
    }

    Ok(ParsedSeq { units })
}

/// 递归收集表达式中的序列码元（统一支持字面量、数组 `[...]`、重复数组 `[val; count]` 与 `concat!(...)`）。
fn collect_seq_expr<U: SeqUnit>(
    expr: &syn::Expr,
    macro_name: &str,
    units: &mut Vec<U>,
) -> syn::Result<()> {
    match unwrap_group_ref(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) => {
            units.extend(U::from_str_lit(s, macro_name)?);
            Ok(())
        }
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::CStr(c),
            ..
        }) => {
            units.extend(U::from_cstr_lit(c, macro_name)?);
            Ok(())
        }
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::ByteStr(b),
            ..
        }) => {
            units.extend(U::from_byte_str_lit(b, macro_name)?);
            Ok(())
        }
        syn::Expr::Array(arr) => {
            units.reserve(arr.elems.len());
            for elem in &arr.elems {
                units.push(U::from_elem_expr(elem, macro_name)?);
            }
            Ok(())
        }
        syn::Expr::Repeat(rep) => {
            let count = parse_repeat_count(&rep.len, macro_name)?;
            let val = U::from_elem_expr(&rep.expr, macro_name)?;
            units.extend(std::iter::repeat_n(val, count));
            Ok(())
        }
        syn::Expr::Macro(syn::ExprMacro { mac, .. }) if is_concat_macro(&mac.path) => {
            let args =
                mac.parse_body_with(Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated)?;
            for arg in &args {
                collect_seq_expr::<U>(arg, macro_name, units)?;
            }
            Ok(())
        }
        other => Err(syn::Error::new_spanned(
            other,
            format!("{macro_name} 只接受 {}，不支持表达式", U::EXPECTED_DESC),
        )),
    }
}

/// 解析 `[val; count]` 的重复次数并校验编译期上限。
fn parse_repeat_count(expr: &syn::Expr, macro_name: &str) -> syn::Result<usize> {
    match unwrap_group_ref(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(n),
            ..
        }) => {
            if !matches!(n.suffix(), "" | "usize") {
                return Err(syn::Error::new_spanned(
                    n,
                    format!("{macro_name} 重复数组长度只接受无后缀或 usize 整数字面量"),
                ));
            }
            let count = n.base10_parse::<usize>().map_err(|_| {
                syn::Error::new_spanned(n, format!("{macro_name} 重复数组长度超出 usize 范围"))
            })?;
            if count > MAX_REPEAT_UNITS {
                return Err(syn::Error::new_spanned(
                    n,
                    format!(
                        "{macro_name} 重复数组长度 ({count}) 超过编译期上限 ({MAX_REPEAT_UNITS})"
                    ),
                ));
            }
            Ok(count)
        }
        other => Err(syn::Error::new_spanned(
            other,
            format!("{macro_name} 重复数组长度必须是编译期整数字面量"),
        )),
    }
}

/// 判断宏路径是否为 `concat!` / `std::concat!` / `core::concat!`。
fn is_concat_macro(path: &syn::Path) -> bool {
    if path.is_ident("concat") {
        return true;
    }
    let mut iter = path.segments.iter();
    if let (Some(first), Some(second), None) = (iter.next(), iter.next(), iter.next()) {
        return (first.ident == "std" || first.ident == "core") && second.ident == "concat";
    }
    false
}

// ── 整数与浮点底层解析内核（标量与序列元素共用） ──────────────────────────────

/// 解析后的整数：小端字节 + 目标类型标记。
pub(crate) struct ParsedInt {
    pub(crate) bytes: Vec<u8>,
    /// 解码表达式的整数类型，如 `u32`；`usize`/`isize` 需经 `u64`/`i64` 中转。
    pub(crate) ty: IntTy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IntTy {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    U128,
    I128,
    Usize,
    Isize,
}

impl IntTy {
    fn from_suffix(suffix: &str) -> Option<Self> {
        match suffix {
            "u8" => Some(Self::U8),
            "i8" => Some(Self::I8),
            "u16" => Some(Self::U16),
            "i16" => Some(Self::I16),
            "u32" => Some(Self::U32),
            "i32" => Some(Self::I32),
            "u64" => Some(Self::U64),
            "i64" => Some(Self::I64),
            "u128" => Some(Self::U128),
            "i128" => Some(Self::I128),
            "usize" => Some(Self::Usize),
            "isize" => Some(Self::Isize),
            "" => Some(Self::I32),
            _ => None,
        }
    }

    fn display(&self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::I8 => "i8",
            Self::U16 => "u16",
            Self::I16 => "i16",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::U64 => "u64",
            Self::I64 => "i64",
            Self::U128 => "u128",
            Self::I128 => "i128",
            Self::Usize => "usize",
            Self::Isize => "isize",
        }
    }

    fn is_signed(&self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::I128 | Self::Isize
        )
    }
}

fn int_suffix_err(n: &syn::LitInt) -> syn::Error {
    syn::Error::new_spanned(
        n,
        format!(
            "不支持的整数后缀 {:?}，可用：u8/i8/u16/i16/u32/i32/u64/i64/u128/i128/usize/isize（空后缀视为 i32）",
            n.suffix()
        ),
    )
}

fn range_err(n: &syn::LitInt, type_name: &str) -> syn::Error {
    syn::Error::new_spanned(n, format!("整数字面量超出 {type_name} 范围"))
}

/// 通用无符号整数字面量解析（标量与无符号序列共用）。
fn parse_unsigned_int_lit<T: std::str::FromStr>(n: &syn::LitInt, type_name: &str) -> syn::Result<T>
where
    T::Err: std::fmt::Display,
{
    if IntTy::from_suffix(n.suffix()).is_none() {
        return Err(int_suffix_err(n));
    }
    n.base10_parse::<T>().map_err(|_| range_err(n, type_name))
}

/// 通用有符号整数字面量解析：先按 `u128` 解析绝对值再补码取负，兼容 `-MIN` 边界（供 `parse_int` 使用）。
fn parse_signed_int_lit<T: std::str::FromStr>(
    n: &syn::LitInt,
    neg: bool,
    max_pos: u128,
    type_name: &str,
    from_u128_neg: impl FnOnce(u128) -> T,
) -> syn::Result<T>
where
    T::Err: std::fmt::Display,
{
    if IntTy::from_suffix(n.suffix()).is_none() {
        return Err(int_suffix_err(n));
    }
    if !neg {
        return n.base10_parse::<T>().map_err(|_| range_err(n, type_name));
    }
    let mag: u128 = n.base10_parse().map_err(|_| range_err(n, type_name))?;
    let limit = max_pos + 1;
    if mag > limit {
        return Err(range_err(n, type_name));
    }
    Ok(from_u128_neg(mag))
}

/// 解析 `iN!` 输入：只接受整数字面量（可选前导 `-`），拒绝表达式/路径/函数调用。
pub(crate) fn parse_int(input: TokenStream2) -> syn::Result<ParsedInt> {
    let expr: syn::Expr = syn::parse2(input)?;
    let (lit, neg) = split_neg(expr, "iN! 只接受整数字面量（如 42u8、-1、0xFFu16)")?;
    let syn::Lit::Int(n) = lit else {
        return Err(syn::Error::new_spanned(
            &lit,
            "iN! 只接受整数字面量（如 42u8、-1、0xFFu16），不支持表达式",
        ));
    };

    let ty = IntTy::from_suffix(n.suffix()).ok_or_else(|| int_suffix_err(&n))?;
    if neg && !ty.is_signed() {
        return Err(syn::Error::new_spanned(
            &n,
            format!("负数不能用于无符号整数类型 {}", ty.display()),
        ));
    }

    let disp = ty.display();
    let bytes = match ty {
        IntTy::U8 => parse_unsigned_int_lit::<u8>(&n, disp)?
            .to_le_bytes()
            .to_vec(),
        IntTy::U16 => parse_unsigned_int_lit::<u16>(&n, disp)?
            .to_le_bytes()
            .to_vec(),
        IntTy::U32 => parse_unsigned_int_lit::<u32>(&n, disp)?
            .to_le_bytes()
            .to_vec(),
        IntTy::U64 | IntTy::Usize => parse_unsigned_int_lit::<u64>(&n, disp)?
            .to_le_bytes()
            .to_vec(),
        IntTy::U128 => parse_unsigned_int_lit::<u128>(&n, disp)?
            .to_le_bytes()
            .to_vec(),
        IntTy::I8 => parse_signed_int_lit::<i8>(&n, neg, i8::MAX as u128, disp, |m| {
            (m as i8).wrapping_neg()
        })?
        .to_le_bytes()
        .to_vec(),
        IntTy::I16 => parse_signed_int_lit::<i16>(&n, neg, i16::MAX as u128, disp, |m| {
            (m as i16).wrapping_neg()
        })?
        .to_le_bytes()
        .to_vec(),
        IntTy::I32 => parse_signed_int_lit::<i32>(&n, neg, i32::MAX as u128, disp, |m| {
            (m as i32).wrapping_neg()
        })?
        .to_le_bytes()
        .to_vec(),
        IntTy::I64 | IntTy::Isize => {
            parse_signed_int_lit::<i64>(&n, neg, i64::MAX as u128, disp, |m| {
                (m as i64).wrapping_neg()
            })?
            .to_le_bytes()
            .to_vec()
        }
        IntTy::I128 => parse_signed_int_lit::<i128>(&n, neg, i128::MAX as u128, disp, |m| {
            (m as i128).wrapping_neg()
        })?
        .to_le_bytes()
        .to_vec(),
    };

    Ok(ParsedInt { bytes, ty })
}

/// 解析后的浮点：小端字节 + 目标类型标记。
pub(crate) struct ParsedFloat {
    pub(crate) bytes: Vec<u8>,
    pub(crate) ty: FloatTy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FloatTy {
    F32,
    F64,
}

impl FloatTy {
    fn from_suffix(suffix: &str) -> Option<Self> {
        match suffix {
            "f32" => Some(Self::F32),
            "f64" => Some(Self::F64),
            "" => Some(Self::F64),
            _ => None,
        }
    }
}

fn float_suffix_err(span: Span, suffix: &str) -> syn::Error {
    syn::Error::new(
        span,
        format!("不支持的浮点后缀 {suffix:?}，可用：f32/f64（空后缀视为 f64）"),
    )
}

fn non_finite_err(span: Span, type_name: &str) -> syn::Error {
    syn::Error::new(
        span,
        format!("浮点字面量已上溢为无穷（{type_name}），请直接使用 INFINITY 常量而非宏"),
    )
}

fn nan_err(span: Span) -> syn::Error {
    syn::Error::new(span, "NaN 不能作为混淆输入（无字面量写法且语义不稳定）")
}

fn check_and_sign_f32(mag: f32, neg: bool, span: Span) -> syn::Result<f32> {
    if mag.is_nan() {
        return Err(nan_err(span));
    }
    if !mag.is_finite() {
        return Err(non_finite_err(span, "f32"));
    }
    Ok(if neg { -mag } else { mag })
}

fn check_and_sign_f64(mag: f64, neg: bool, span: Span) -> syn::Result<f64> {
    if mag.is_nan() {
        return Err(nan_err(span));
    }
    if !mag.is_finite() {
        return Err(non_finite_err(span, "f64"));
    }
    Ok(if neg { -mag } else { mag })
}

/// 解析 `flN!` 输入：只接受浮点字面量（可选前导 `-`），拒绝表达式/路径/常量。
pub(crate) fn parse_float(input: TokenStream2) -> syn::Result<ParsedFloat> {
    let expr: syn::Expr = syn::parse2(input)?;
    match split_neg(
        expr,
        "flN! 只接受浮点字面量（如 3.14f32、-1.0、1e10，空后缀视为 f64)",
    )? {
        (syn::Lit::Float(n), neg) => {
            let ty = FloatTy::from_suffix(n.suffix())
                .ok_or_else(|| float_suffix_err(n.span(), n.suffix()))?;
            let bytes = match ty {
                FloatTy::F32 => {
                    let mag: f32 = n.base10_parse().map_err(|e| {
                        syn::Error::new(n.span(), format!("浮点字面量解析失败：{e}"))
                    })?;
                    check_and_sign_f32(mag, neg, n.span())?
                        .to_bits()
                        .to_le_bytes()
                        .to_vec()
                }
                FloatTy::F64 => {
                    let mag: f64 = n.base10_parse().map_err(|e| {
                        syn::Error::new(n.span(), format!("浮点字面量解析失败：{e}"))
                    })?;
                    check_and_sign_f64(mag, neg, n.span())?
                        .to_bits()
                        .to_le_bytes()
                        .to_vec()
                }
            };
            Ok(ParsedFloat { bytes, ty })
        }
        // `5f32` / `-5f32`：整数 token + 浮点后缀，syn 词法归入 Lit::Int。
        (syn::Lit::Int(n), neg) if n.suffix() == "f32" || n.suffix() == "f64" => {
            let ty = FloatTy::from_suffix(n.suffix())
                .ok_or_else(|| float_suffix_err(n.span(), n.suffix()))?;
            let digits = n.base10_digits();
            let bytes = match ty {
                FloatTy::F32 => {
                    let mag: f32 = digits.parse().map_err(|e| {
                        syn::Error::new(n.span(), format!("浮点字面量解析失败：{e}"))
                    })?;
                    check_and_sign_f32(mag, neg, n.span())?
                        .to_bits()
                        .to_le_bytes()
                        .to_vec()
                }
                FloatTy::F64 => {
                    let mag: f64 = digits.parse().map_err(|e| {
                        syn::Error::new(n.span(), format!("浮点字面量解析失败：{e}"))
                    })?;
                    check_and_sign_f64(mag, neg, n.span())?
                        .to_bits()
                        .to_le_bytes()
                        .to_vec()
                }
            };
            Ok(ParsedFloat { bytes, ty })
        }
        (lit, _) => Err(syn::Error::new_spanned(
            &lit,
            "flN! 只接受浮点字面量（如 3.14f32、-1.0、1e10，空后缀视为 f64），不支持表达式",
        )),
    }
}

// ── 无符号整数类型的 `SeqUnit` 实现 ───────────────────────────────────────────

impl SeqUnit for u8 {
    const ZERO: Self = 0;
    const EXPECTED_DESC: &'static str = "字符串 \"...\"、C 字符串 c\"...\"、字节串 b\"...\"、字节数组 [0x41, b'B', ...]、重复数组 [0x90; 16] 或 concat!(...)";

    fn from_elem_expr(expr: &syn::Expr, macro_name: &str) -> syn::Result<Self> {
        let (lit, neg) = split_neg_ref(
            expr,
            &format!("{macro_name} 数组元素只接受 0..=255 整数字面量或字节字面量（如 b'A'）"),
        )?;
        if neg {
            return Err(syn::Error::new_spanned(
                lit,
                "负数不能用于无符号整数类型 u8",
            ));
        }
        match lit {
            syn::Lit::Int(n) => parse_unsigned_int_lit::<u8>(n, "u8"),
            syn::Lit::Byte(b) => Ok(b.value()),
            other => Err(syn::Error::new_spanned(
                other,
                format!("{macro_name} 数组元素只接受 0..=255 整数字面量或字节字面量（如 b'A'）"),
            )),
        }
    }

    fn from_str_lit(lit: &syn::LitStr, _macro_name: &str) -> syn::Result<Vec<Self>> {
        Ok(lit.value().into_bytes())
    }

    fn from_cstr_lit(lit: &syn::LitCStr, _macro_name: &str) -> syn::Result<Vec<Self>> {
        Ok(lit.value().into_bytes_with_nul())
    }

    fn from_byte_str_lit(lit: &syn::LitByteStr, _macro_name: &str) -> syn::Result<Vec<Self>> {
        Ok(lit.value())
    }

    fn validate_utf8(units: &[Self], span: Span, macro_name: &str) -> syn::Result<()> {
        if let Err(e) = std::str::from_utf8(units) {
            return Err(syn::Error::new(
                span,
                format!(
                    "{macro_name} 字节序列不是合法 UTF-8（错误位置：字节下标 {}）",
                    e.valid_up_to()
                ),
            ));
        }
        Ok(())
    }

    fn push_le_bytes(self, out: &mut Vec<u8>) {
        out.push(self);
    }
}

impl SeqUnit for u16 {
    const ZERO: Self = 0;
    const EXPECTED_DESC: &'static str = "字符串 \"...\"、UTF-8 C 字符串 c\"...\"、字节串 b\"...\"、u16 码元数组 [0x0048, 'A', b'B', ...]、重复数组 [0u16; 16] 或 concat!(...)";

    fn from_elem_expr(expr: &syn::Expr, macro_name: &str) -> syn::Result<Self> {
        let (lit, neg) = split_neg_ref(
            expr,
            &format!(
                "{macro_name} 数组元素只接受 0..=65535 整数字面量、BMP 字符字面量（如 'A'）或字节字面量（如 b'A'）"
            ),
        )?;
        if neg {
            return Err(syn::Error::new_spanned(
                lit,
                "负数不能用于无符号整数类型 u16",
            ));
        }
        match lit {
            syn::Lit::Int(n) => parse_unsigned_int_lit::<u16>(n, "u16"),
            syn::Lit::Byte(b) => Ok(u16::from(b.value())),
            syn::Lit::Char(ch) => u16::try_from(ch.value() as u32).map_err(|_| {
                syn::Error::new_spanned(
                    ch,
                    "字符超出 UTF-16 基本多文种平面（U+FFFF），请改用字符串字面量以自动编码代理对",
                )
            }),
            other => Err(syn::Error::new_spanned(
                other,
                format!(
                    "{macro_name} 数组元素只接受 0..=65535 整数字面量、BMP 字符字面量（如 'A'）或字节字面量（如 b'A'）"
                ),
            )),
        }
    }

    fn from_str_lit(lit: &syn::LitStr, _macro_name: &str) -> syn::Result<Vec<Self>> {
        Ok(lit.value().encode_utf16().collect())
    }

    fn from_cstr_lit(lit: &syn::LitCStr, macro_name: &str) -> syn::Result<Vec<Self>> {
        let cstr = lit.value();
        let s = cstr.to_str().map_err(|_| {
            syn::Error::new_spanned(
                lit,
                format!("{macro_name} 宽字符串模式要求 c\"...\" 必须为合法 UTF-8"),
            )
        })?;
        Ok(s.encode_utf16().chain(std::iter::once(0)).collect())
    }

    fn from_byte_str_lit(lit: &syn::LitByteStr, _macro_name: &str) -> syn::Result<Vec<Self>> {
        Ok(lit.value().into_iter().map(u16::from).collect())
    }

    fn push_le_bytes(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

macro_rules! impl_scalar_seq_unit {
    ($($ty:ty => $name:literal, $char_to_unit:expr),* $(,)?) => {
        $(
            impl SeqUnit for $ty {
                const ZERO: Self = 0;
                const EXPECTED_DESC: &'static str = concat!(
                    "字符串 \"...\"、UTF-8 C 字符串 c\"...\"、字节串 b\"...\"、",
                    $name,
                    " 码元数组 [0x41, 'A', b'B', ...]、重复数组 [0",
                    $name,
                    "; 16] 或 concat!(...)"
                );

                fn from_elem_expr(expr: &syn::Expr, macro_name: &str) -> syn::Result<Self> {
                    let (lit, neg) = split_neg_ref(
                        expr,
                        &format!(
                            "{macro_name} 数组元素只接受 {} 整数字面量、字符字面量（如 'A'）或字节字面量（如 b'A'）",
                            $name
                        ),
                    )?;
                    if neg {
                        return Err(syn::Error::new_spanned(
                            lit,
                            concat!("负数不能用于无符号整数类型 ", $name),
                        ));
                    }
                    match lit {
                        syn::Lit::Int(n) => parse_unsigned_int_lit::<$ty>(n, $name),
                        syn::Lit::Byte(b) => Ok(<$ty>::from(b.value())),
                        syn::Lit::Char(ch) => Ok(($char_to_unit)(ch.value())),
                        other => Err(syn::Error::new_spanned(
                            other,
                            format!(
                                "{macro_name} 数组元素只接受 {} 整数字面量、字符字面量（如 'A'）或字节字面量（如 b'A'）",
                                $name
                            ),
                        )),
                    }
                }

                fn from_str_lit(lit: &syn::LitStr, _macro_name: &str) -> syn::Result<Vec<Self>> {
                    Ok(lit.value().chars().map($char_to_unit).collect())
                }

                fn from_cstr_lit(lit: &syn::LitCStr, macro_name: &str) -> syn::Result<Vec<Self>> {
                    let cstr = lit.value();
                    let s = cstr.to_str().map_err(|_| {
                        syn::Error::new_spanned(
                            lit,
                            format!("{macro_name} 要求 c\"...\" 必须为合法 UTF-8"),
                        )
                    })?;
                    Ok(s.chars()
                        .map($char_to_unit)
                        .chain(std::iter::once(0))
                        .collect())
                }

                fn from_byte_str_lit(
                    lit: &syn::LitByteStr,
                    _macro_name: &str,
                ) -> syn::Result<Vec<Self>> {
                    Ok(lit.value().into_iter().map(<$ty>::from).collect())
                }

                fn push_le_bytes(self, out: &mut Vec<u8>) {
                    out.extend_from_slice(&self.to_le_bytes());
                }
            }
        )*
    };
}

impl_scalar_seq_unit!(
    u32  => "u32",  |ch: char| ch as u32,
    u64  => "u64",  |ch: char| u64::from(ch as u32),
    u128 => "u128", |ch: char| u128::from(ch as u32),
);

// ── 声明式策略定义与各类序列解析入口 ──────────────────────────────────────────

const POLICY_STR: SeqPolicy = SeqPolicy {
    macro_name: "sN!",
    nul: NulPolicy::None,
    allow_empty: true,
    require_utf8: true,
};

const POLICY_CSTR: SeqPolicy = SeqPolicy {
    macro_name: "csN!",
    nul: NulPolicy::CStyle,
    allow_empty: true,
    require_utf8: false,
};

const POLICY_BYTES: SeqPolicy = SeqPolicy {
    macro_name: "bN!",
    nul: NulPolicy::None,
    allow_empty: true,
    require_utf8: false,
};

const POLICY_WORDS: SeqPolicy = SeqPolicy {
    macro_name: "wN!",
    nul: NulPolicy::None,
    allow_empty: true,
    require_utf8: false,
};

const POLICY_CWORDS: SeqPolicy = SeqPolicy {
    macro_name: "cwN!",
    nul: NulPolicy::CStyle,
    allow_empty: true,
    require_utf8: false,
};

const POLICY_BUILD_KEY: SeqPolicy = SeqPolicy {
    macro_name: "build_key",
    nul: NulPolicy::None,
    allow_empty: true,
    require_utf8: false,
};

/// 解析 `sN!` 输入：支持 `"..."`、UTF-8 校验后的 `c"..."`/`b"..."`/`[u8]`/`[val; count]` 及 `concat!(...)`。
pub(crate) fn parse_str(input: TokenStream2) -> syn::Result<ParsedSeq<u8>> {
    parse_seq::<u8>(input, &POLICY_STR)
}

/// 解析 `csN!` 输入：支持 `"..."` / `c"..."` / `b"..."` / `[u8]` / `[val; count]` / `concat!(...)`，禁止内部 NUL 并确保末尾以 `\0` 结尾。
pub(crate) fn parse_cstr(input: TokenStream2) -> syn::Result<ParsedSeq<u8>> {
    parse_seq::<u8>(input, &POLICY_CSTR)
}

/// 解析 `bN!` 输入：支持 `"..."` / `c"..."` / `b"..."` / `[u8]` / `[val; count]` / `concat!(...)`。
pub(crate) fn parse_bytes(input: TokenStream2) -> syn::Result<ParsedSeq<u8>> {
    parse_seq::<u8>(input, &POLICY_BYTES)
}

/// 解析 `wN!` 输入：展开为 UTF-16 码元序列（不限制内部零值，不额外追加结尾 `0u16`；`c"..."` 自带结尾 `0u16`）。
pub(crate) fn parse_words(input: TokenStream2) -> syn::Result<ParsedSeq<u16>> {
    parse_seq::<u16>(input, &POLICY_WORDS)
}

/// 解析 `cwN!` 输入：展开为 UTF-16 码元序列（禁止内部 `0u16`，若尚未以 `0u16` 结尾则末尾追加唯一 `0u16`）。
pub(crate) fn parse_cwords(input: TokenStream2) -> syn::Result<ParsedSeq<u16>> {
    parse_seq::<u16>(input, &POLICY_CWORDS)
}

/// 批量生成指定无符号码元类型的全形态序列解析函数（`"..."` / `c"..."` / `b"..."` / `[...]` / `[val; count]` / `concat!(...)`）。
macro_rules! def_typed_array_parser {
    ($fn_name:ident, $macro_name:literal, $ty:ty) => {
        #[allow(dead_code)]
        pub(crate) fn $fn_name(input: TokenStream2) -> syn::Result<ParsedSeq<$ty>> {
            const POLICY: SeqPolicy = SeqPolicy {
                macro_name: $macro_name,
                nul: NulPolicy::None,
                allow_empty: true,
                require_utf8: false,
            };
            parse_seq::<$ty>(input, &POLICY)
        }
    };
}

def_typed_array_parser!(parse_dwords, "dN!", u32);
def_typed_array_parser!(parse_qwords, "qN!", u64);
def_typed_array_parser!(parse_dqwords, "dqN!", u128);

/// 解析 `fN!` 输入：路径字面量相对被编译 crate 的 `CARGO_MANIFEST_DIR` 读入文件
/// （与 `include_bytes!` 一致）；文件缺失或不可读时报错。
pub(crate) fn parse_file(input: TokenStream2) -> syn::Result<ParsedSeq<u8>> {
    let path_lit: syn::LitStr = syn::parse2(input)?;
    let rel = path_lit.value();
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string());
    let full = std::path::Path::new(&manifest_dir).join(&rel);
    let bytes = std::fs::read(&full).map_err(|e| {
        syn::Error::new(
            path_lit.span(),
            format!("无法读取文件 {}: {e}", full.display()),
        )
    })?;
    Ok(ParsedSeq { units: bytes })
}

// ── `({ ... }, 载荷)` 与 `({ ... }, { ... }, 载荷)` 通用花括号前缀解析骨架 ─────

/// 解开 `macro_rules!` 元变量转发（`:literal` / `:expr`）产生的不可见 `None` 分组（裸 `TokenTree` 版）。
fn unwrap_none_tt(mut tt: TokenTree) -> TokenTree {
    while let TokenTree::Group(g) = &tt {
        if g.delimiter() == Delimiter::None {
            let mut iter = g.stream().into_iter();
            if let (Some(inner), None) = (iter.next(), iter.next()) {
                tt = inner;
                continue;
            }
        }
        break;
    }
    tt
}

/// 校验花括号块之后的逗号 `,` 并收集剩余载荷 TokenStream。
fn split_payload_after_brace(
    mut iter: proc_macro2::token_stream::IntoIter,
    macro_name: &str,
    block_name: &str,
    usage: &str,
) -> syn::Result<TokenStream2> {
    match iter.next() {
        Some(TokenTree::Punct(p)) if p.as_char() == ',' => {}
        Some(other) => {
            return Err(syn::Error::new_spanned(
                other,
                format!("{macro_name} {block_name} `{{ ... }}` 后缺少逗号 `,`"),
            ));
        }
        None => {
            return Err(syn::Error::new(
                Span::call_site(),
                format!("{macro_name} 缺少载荷参数，用法：{usage}"),
            ));
        }
    }

    let rest: TokenStream2 = iter.collect();
    if rest.is_empty() {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("{macro_name} 逗号后缺少字面量载荷参数"),
        ));
    }

    Ok(rest)
}

/// 提取单花括号块前缀 `({ ... }, <rest...>)`，供 `*_user!` 与 `*_key!` 共用。
fn split_braced_prefix<T>(
    input: TokenStream2,
    macro_name: &str,
    block_name: &str,
    block_syntax: &str,
    usage: &str,
    parse_block: impl FnOnce(TokenStream2, Span) -> syn::Result<T>,
) -> syn::Result<(T, TokenStream2)> {
    let mut iter = input.into_iter();
    let Some(first) = iter.next() else {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("{macro_name} 缺少参数，用法：{usage}"),
        ));
    };

    let first = unwrap_none_tt(first);
    let brace_group = match first {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => g,
        other => {
            return Err(syn::Error::new_spanned(
                other,
                format!("{macro_name} 第一个参数必须是花括号{block_name} `{block_syntax}`"),
            ));
        }
    };

    let parsed = parse_block(brace_group.stream(), brace_group.span())?;
    let rest = split_payload_after_brace(iter, macro_name, block_name, usage)?;
    Ok((parsed, rest))
}

/// 剥离单载荷宏末尾可选的尾随逗号（如 `s_user!({ ... }, "hi",)`）。
fn strip_trailing_comma(rest: TokenStream2) -> TokenStream2 {
    let mut tokens: Vec<TokenTree> = rest.into_iter().collect();
    if tokens.len() > 1
        && let Some(TokenTree::Punct(p)) = tokens.last()
        && p.as_char() == ','
    {
        tokens.pop();
    }
    tokens.into_iter().collect()
}

/// 解析花括号内 `key: val` 或 `key = val` 序列的通用骨架：统一处理重复键、分隔符与尾随逗号。
fn parse_kv_fields(
    stream: TokenStream2,
    mut on_field: impl FnMut(&syn::Ident, &str, ParseStream) -> syn::Result<()>,
    on_finish: impl FnOnce(&HashSet<String>, ParseStream) -> syn::Result<()>,
) -> syn::Result<()> {
    (|input: ParseStream| {
        let mut seen = HashSet::new();

        while !input.is_empty() {
            let key: syn::Ident = input.parse()?;
            let key_str = key.to_string();

            if !seen.insert(key_str.clone()) {
                return Err(syn::Error::new_spanned(
                    &key,
                    format!("重复配置字段 `{key_str}`"),
                ));
            }

            if input.peek(syn::Token![:]) {
                input.parse::<syn::Token![:]>()?;
            } else if input.peek(syn::Token![=]) {
                input.parse::<syn::Token![=]>()?;
            } else {
                return Err(input.error("字段名后应为 `:` 或 `=`"));
            }

            on_field(&key, &key_str, input)?;

            if input.peek(syn::Token![,]) {
                input.parse::<syn::Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("配置项之间缺少逗号 `,`"));
            }
        }

        on_finish(&seen, input)
    })
    .parse2(stream)
}

// ── `*_user!` 自定义档：`({ key: val, ... }, 载荷)` 解析 ─────────────────────

/// 提取所有 `*_user!` 宏的公共前缀：`({ key: val, ... }, <rest...>)` → `(TierParams, rest)`。
pub(crate) fn split_user_prefix(
    input: TokenStream2,
    macro_name: &str,
) -> syn::Result<(TierParams, TokenStream2)> {
    let usage = format!("{macro_name}({{ key: val, ... }}, <字面量>)");
    split_braced_prefix(
        input,
        macro_name,
        "配置块",
        "{ key: val, ... }",
        &usage,
        parse_tier_overrides,
    )
}

/// 拆分单载荷宏 `*_user!({ <overrides> }, <payload> $(,)?)` 的顶层输入。
pub(crate) fn split_user_input(
    input: TokenStream2,
    macro_name: &str,
) -> syn::Result<(TokenStream2, TierParams)> {
    let (tier, rest) = split_user_prefix(input, macro_name)?;
    Ok((strip_trailing_comma(rest), tier))
}

/// 解析 `Option<bool>` 字段：同时兼容 `true` / `false` 与 `Some(true)` / `Some(false)` / `None`。
fn parse_opt_bool_field(input: ParseStream, field: &str) -> syn::Result<Option<bool>> {
    if input.peek(syn::LitBool) {
        return Ok(Some(input.parse::<syn::LitBool>()?.value()));
    }
    if input.peek(syn::Ident) {
        let ident: syn::Ident = input.parse()?;
        if ident == "None" {
            return Ok(None);
        }
        if ident == "Some" {
            let content;
            syn::parenthesized!(content in input);
            let b: syn::LitBool = content.parse().map_err(|_| {
                content.error(format!(
                    "`{field}` 的 `Some(...)` 内需要布尔字面量 `true` 或 `false`"
                ))
            })?;
            if !content.is_empty() {
                return Err(content.error("`Some(...)` 内包含多余 token"));
            }
            return Ok(Some(b.value()));
        }
    }
    Err(input.error(format!(
        "`{field}` 需要布尔字面量 `true` / `false`（或 `Some(bool)` / `None`）"
    )))
}

/// 解析花括号内部的 `key: value` 或 `key = value` 序列，以 `TIER_BALANCED` 为底覆盖。
fn parse_tier_overrides(stream: TokenStream2, brace_span: Span) -> syn::Result<TierParams> {
    let mut tier = TIER_BALANCED;
    parse_kv_fields(
        stream,
        |key, key_str, input| {
            match key_str {
                "force_heap" => {
                    let v = parse_opt_bool_field(input, "force_heap")?;
                    if !cfg!(feature = "alloc") && v == Some(true) {
                        return Err(syn::Error::new_spanned(
                            key,
                            "当前构建未启用 alloc 特性，不能配置 `force_heap: true`（请启用 alloc 特性后重试）",
                        ));
                    }
                    tier.force_heap = v;
                }
                "prefer_stack" => {
                    tier.prefer_stack = input.parse::<syn::LitBool>()?.value();
                }
                "pad_short" => {
                    tier.pad_short = input.parse::<syn::LitBool>()?.value();
                }
                "max_latency" => {
                    tier.max_latency = parse_u8_field(input, "max_latency")?;
                }
                "min_security" => {
                    tier.min_security = parse_u8_field(input, "min_security")?;
                }
                "security_factor" => {
                    tier.security_factor = parse_f64_field(input, "security_factor")?;
                }
                "wrap_pct" => {
                    tier.wrap_pct = parse_u8_field(input, "wrap_pct")?;
                }
                "junk_pct" => {
                    tier.junk_pct = parse_u8_field(input, "junk_pct")?;
                }
                "cold_pct" => {
                    tier.cold_pct = parse_u8_field(input, "cold_pct")?;
                }
                "anti_disasm_pct" => {
                    tier.anti_disasm_pct = parse_u8_field(input, "anti_disasm_pct")?;
                }
                "anti_disasm_count_range" => {
                    tier.anti_disasm_count_range =
                        parse_u8_inclusive_range(input, "anti_disasm_count_range")?;
                }
                "anti_disasm_garbage_range" => {
                    tier.anti_disasm_garbage_range =
                        parse_u8_inclusive_range(input, "anti_disasm_garbage_range")?;
                }
                "opaque_level" => {
                    tier.opaque_level = parse_opaque_level(input, "opaque_level")?;
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!(
                            "未知的 TierParams 字段 `{key_str}`，可用字段：\
                             prefer_stack, force_heap, max_latency, min_security, security_factor, \
                             wrap_pct, junk_pct, cold_pct, pad_short, anti_disasm_pct, \
                             anti_disasm_count_range, anti_disasm_garbage_range, opaque_level"
                        ),
                    ));
                }
            }
            Ok(())
        },
        |seen, input| {
            if !cfg!(feature = "anti-disassembly")
                && seen.iter().any(|k| k.starts_with("anti_disasm"))
            {
                return Err(input.error(
                    "当前构建未启用 anti-disassembly 特性，不能配置 anti_disasm_* 字段（请在 obfstr2 上启用anti-disassembly特性后重试）",
                ));
            }
            Ok(())
        },
    )?;
    tier.validate()
        .map_err(|e| syn::Error::new(brace_span, e))?;
    Ok(tier)
}

fn parse_u8_field(input: ParseStream, field: &str) -> syn::Result<u8> {
    let lit: syn::LitInt = input
        .parse()
        .map_err(|_| input.error(format!("`{field}` 需要 0..=255 的无符号整数字面量")))?;
    lit.base10_parse::<u8>()
        .map_err(|_| syn::Error::new_spanned(&lit, format!("`{field}` 超出 u8 (0..=255) 范围")))
}

fn parse_opaque_level(input: ParseStream, field: &str) -> syn::Result<OpaqueLevel> {
    let (value, span) = if input.peek(syn::LitStr) {
        let lit: syn::LitStr = input.parse()?;
        (lit.value(), lit.span())
    } else {
        let ident: syn::Ident = input.parse().map_err(|_| {
            input.error(format!(
                "`{field}` 需要 fast / medium / heavy / mix 标识符或字符串字面量"
            ))
        })?;
        (ident.to_string(), ident.span())
    };

    match value.as_str() {
        "fast" => Ok(OpaqueLevel::Fast),
        "medium" => Ok(OpaqueLevel::Medium),
        "heavy" => Ok(OpaqueLevel::Heavy),
        "mix" => Ok(OpaqueLevel::Mix),
        _ => Err(syn::Error::new(
            span,
            format!("`{field}` 仅支持 fast / medium / heavy / mix，实际 `{value}`"),
        )),
    }
}

fn parse_f64_field(input: ParseStream, field: &str) -> syn::Result<f64> {
    let lit: syn::Lit = input.parse().map_err(|_| {
        input.error(format!(
            "`{field}` 需要正的有限浮点数字面量（如 1.0、0.5、2）"
        ))
    })?;
    let v = match &lit {
        syn::Lit::Float(f) => f
            .base10_parse::<f64>()
            .map_err(|_| syn::Error::new_spanned(&lit, format!("`{field}` 不是合法浮点数")))?,
        syn::Lit::Int(i) => i
            .base10_parse::<f64>()
            .map_err(|_| syn::Error::new_spanned(&lit, format!("`{field}` 不是合法数字")))?,
        _ => {
            return Err(syn::Error::new_spanned(
                &lit,
                format!("`{field}` 需要正的有限浮点数字面量（如 1.0、0.5、2）"),
            ));
        }
    };
    Ok(v)
}

fn parse_u8_inclusive_range(input: ParseStream, field: &str) -> syn::Result<RangeInclusive<u8>> {
    let lo_lit: syn::LitInt = input
        .parse()
        .map_err(|_| input.error(format!("`{field}` 需要闭区间字面量（如 `1..=3`）")))?;
    let dots: syn::Token![..=] = input.parse().map_err(|_| {
        input.error(format!(
            "`{field}` 必须使用闭区间运算符 `..=`（如 `1..=3`）"
        ))
    })?;
    let hi_lit: syn::LitInt = input
        .parse()
        .map_err(|_| input.error(format!("`{field}` 的 `..=` 后缺少上界整数字面量")))?;

    let lo = lo_lit.base10_parse::<u8>().map_err(|_| {
        syn::Error::new_spanned(&lo_lit, format!("`{field}` 下界超出 u8 (0..=255) 范围"))
    })?;
    let hi = hi_lit.base10_parse::<u8>().map_err(|_| {
        syn::Error::new_spanned(&hi_lit, format!("`{field}` 上界超出 u8 (0..=255) 范围"))
    })?;

    if lo > hi {
        return Err(syn::Error::new_spanned(
            dots,
            format!("`{field}` 范围下界 ({lo}) 不能大于上界 ({hi})"),
        ));
    }
    Ok(lo..=hi)
}

// ── 动态密钥档：`*_key!` 与 `*_key_user!` 解析 ──────────────────────────────

/// 解析后的双密钥配置：编译期加密密钥 + 运行期解密密钥表达式。
#[derive(Clone)]
pub(crate) struct KeyPair {
    /// 编译期用于加密载荷的实际密钥字节（非空）。
    pub(crate) build_key: Vec<u8>,
    /// 若 `build_key` 来自 `env!("VAR")`，记录其环境变量名字面量。
    ///
    /// 代码发射层应生成 `const _: usize = ::core::env!(#var).len();` 以注册 Cargo
    /// 环境变量依赖，避免生成 `&str` 常量导致密钥明文残留在 `.rodata` 段中。
    pub(crate) build_key_env: Option<syn::LitStr>,
    /// 运行期用于绑定 `let key: &[u8] = #run_key;` 的表达式（已拒绝字面量及字面量衍生形式）。
    pub(crate) run_key: syn::Expr,
}

/// 提取 `*_key!` 宏的公共前缀：`({ build_key: ..., run_key: ... }, <rest...>)` → `(KeyPair, rest)`。
pub(crate) fn split_key_prefix(
    input: TokenStream2,
    macro_name: &str,
) -> syn::Result<(KeyPair, TokenStream2)> {
    let usage =
        format!("{macro_name}({{ build_key: \"...\", run_key: <运行期表达式> }}, <字面量>)");
    split_braced_prefix(
        input,
        macro_name,
        "密钥块",
        "{ build_key: ..., run_key: ... }",
        &usage,
        |stream, span| parse_key_pair(stream, span, macro_name),
    )
}

/// 拆分单载荷动态密钥宏 `*_key!({ build_key: ..., run_key: ... }, <payload> $(,)?)` 的顶层输入。
pub(crate) fn split_key_input(
    input: TokenStream2,
    macro_name: &str,
) -> syn::Result<(TokenStream2, KeyPair)> {
    let (keys, rest) = split_key_prefix(input, macro_name)?;
    Ok((strip_trailing_comma(rest), keys))
}

/// 提取 `*_key_user!` 宏的双花括号前缀（密钥块在前，用户配置块在后）：
///
/// 同时兼容逗号分隔与紧邻花括号两种写法。
pub(crate) fn split_key_user_prefix(
    input: TokenStream2,
    macro_name: &str,
) -> syn::Result<(KeyPair, TierParams, TokenStream2)> {
    let usage = format!(
        "{macro_name}({{ build_key: \"...\", run_key: <运行期表达式> }}, {{ key: val, ... }}, <字面量>)"
    );
    let mut iter = input.into_iter();

    // 1. 解析第一个花括号块：密钥配置 `{ build_key, run_key }`
    let Some(first) = iter.next() else {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("{macro_name} 缺少参数，用法：{usage}"),
        ));
    };
    let first = unwrap_none_tt(first);
    let key_group = match first {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => g,
        other => {
            return Err(syn::Error::new_spanned(
                other,
                format!(
                    "{macro_name} 第一个参数必须是花括号密钥块 `{{ build_key: ..., run_key: ... }}`"
                ),
            ));
        }
    };
    let keys = parse_key_pair(key_group.stream(), key_group.span(), macro_name)?;

    // 2. 解析第二个花括号块：用户配置 `{ key: val, ... }`（允许两花括号之间带或不带逗号 `,`）
    let Some(next_tt) = iter.next() else {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("{macro_name} 缺少配置块与载荷参数，用法：{usage}"),
        ));
    };
    let second = match next_tt {
        TokenTree::Punct(p) if p.as_char() == ',' => match iter.next() {
            Some(tt) => unwrap_none_tt(tt),
            None => {
                return Err(syn::Error::new(
                    Span::call_site(),
                    format!("{macro_name} 密钥块逗号后缺少配置块与载荷参数，用法：{usage}"),
                ));
            }
        },
        other => unwrap_none_tt(other),
    };
    let tier_group = match second {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => g,
        other => {
            return Err(syn::Error::new_spanned(
                other,
                format!("{macro_name} 第二个参数必须是花括号配置块 `{{ key: val, ... }}`"),
            ));
        }
    };
    let tier = parse_tier_overrides(tier_group.stream(), tier_group.span())?;

    // 3. 校验第二个花括号块后的逗号并提取载荷
    let rest = split_payload_after_brace(iter, macro_name, "配置块", &usage)?;
    Ok((keys, tier, rest))
}

/// 拆分单载荷宏 `*_key_user!({ <keys> } $(,)? { <overrides> }, <payload> $(,)?)` 的顶层输入。
pub(crate) fn split_key_user_input(
    input: TokenStream2,
    macro_name: &str,
) -> syn::Result<(TokenStream2, KeyPair, TierParams)> {
    let (keys, tier, rest) = split_key_user_prefix(input, macro_name)?;
    Ok((strip_trailing_comma(rest), keys, tier))
}

/// 解析花括号内部的 `build_key` 与 `run_key` 键值对。
fn parse_key_pair(
    stream: TokenStream2,
    brace_span: Span,
    macro_name: &str,
) -> syn::Result<KeyPair> {
    let mut build_key = None;
    let mut run_key = None;

    parse_kv_fields(
        stream,
        |key, key_str, input| {
            match key_str {
                "build_key" => {
                    let expr: syn::Expr = input.parse()?;
                    build_key = Some(parse_build_key(expr)?);
                }
                "run_key" => {
                    let expr: syn::Expr = input.parse()?;
                    run_key = Some(validate_run_key(expr)?);
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!("未知的密钥配置字段 `{key_str}`，可用字段：build_key, run_key"),
                    ));
                }
            }
            Ok(())
        },
        |_seen, _input| Ok(()),
    )?;

    let Some((build_key, build_key_env)) = build_key else {
        return Err(syn::Error::new(
            brace_span,
            format!("{macro_name} 缺少必填字段 `build_key`"),
        ));
    };
    let Some(run_key) = run_key else {
        return Err(syn::Error::new(
            brace_span,
            format!("{macro_name} 缺少必填字段 `run_key`"),
        ));
    };

    Ok(KeyPair {
        build_key,
        build_key_env,
        run_key,
    })
}

/// 解析 `build_key`：支持 `env!("VAR")` 或任意 `u8` 序列形态。
fn parse_build_key(expr: syn::Expr) -> syn::Result<(Vec<u8>, Option<syn::LitStr>)> {
    let span = expr.span();
    if let syn::Expr::Macro(syn::ExprMacro { mac, .. }) = unwrap_group_ref(&expr)
        && is_env_macro(&mac.path)
    {
        let (bytes, env_lit) = eval_env_macro(mac)?;
        if bytes.is_empty() {
            return Err(syn::Error::new(span, "`build_key` 密钥内容不能为空"));
        }
        return Ok((bytes, env_lit));
    }

    let seq = parse_seq_from_expr::<u8>(&expr, &POLICY_BUILD_KEY)?;
    if seq.units.is_empty() {
        return Err(syn::Error::new(span, "`build_key` 密钥内容不能为空"));
    }
    Ok((seq.units, None))
}

/// 判断宏路径是否为 `env!` / `std::env!` / `core::env!`。
fn is_env_macro(path: &syn::Path) -> bool {
    if path.is_ident("env") {
        return true;
    }
    let mut iter = path.segments.iter();
    if let (Some(first), Some(second), None) = (iter.next(), iter.next(), iter.next()) {
        return (first.ident == "std" || first.ident == "core") && second.ident == "env";
    }
    false
}

/// 在过程宏阶段求值 `env!("VAR" [, "err_msg"])`。
fn eval_env_macro(mac: &syn::Macro) -> syn::Result<(Vec<u8>, Option<syn::LitStr>)> {
    struct EnvArgs {
        var_lit: syn::LitStr,
        custom_err: Option<syn::LitStr>,
    }

    impl Parse for EnvArgs {
        fn parse(input: ParseStream) -> syn::Result<Self> {
            let var_lit: syn::LitStr = input.parse().map_err(|_| {
                input.error("`env!` 第一个参数必须是环境变量名字符串字面量，如 `env!(\"OBF_KEY\")`")
            })?;
            let mut custom_err = None;
            if input.peek(syn::Token![,]) {
                input.parse::<syn::Token![,]>()?;
                if !input.is_empty() {
                    custom_err = Some(input.parse::<syn::LitStr>().map_err(|_| {
                        input.error("`env!` 第二个参数（自定义错误提示）必须是字符串字面量")
                    })?);
                    if input.peek(syn::Token![,]) {
                        input.parse::<syn::Token![,]>()?;
                    }
                }
            }
            if !input.is_empty() {
                return Err(input.error("`env!` 参数过多，最多接受 2 个参数"));
            }
            Ok(EnvArgs {
                var_lit,
                custom_err,
            })
        }
    }

    let args: EnvArgs = mac.parse_body()?;
    let var_name = args.var_lit.value();

    match std::env::var(&var_name) {
        Ok(val) => Ok((val.into_bytes(), Some(args.var_lit))),
        Err(_) => {
            let msg = match args.custom_err {
                Some(custom) => custom.value(),
                None => format!(
                    "编译期未找到环境变量 `{var_name}`（由 `build_key: env!({var_name:?})` 请求）"
                ),
            };
            Err(syn::Error::new_spanned(mac, msg))
        }
    }
}

/// 校验 `run_key`：必须能绑定至 `let key: &[u8] = #run_key;`，且严禁编译期字面量写法。
fn validate_run_key(expr: syn::Expr) -> syn::Result<syn::Expr> {
    let expr = unwrap_group(expr);
    if is_compile_time_literal_key(&expr) {
        return Err(syn::Error::new_spanned(
            &expr,
            "`run_key` 不能为字面量或编译期常量表达式（否则密钥仍会硬编码进二进制，违背动态密钥威胁模型）；\
             请传入运行期变量或表达式（类型需满足 `&[u8]`，如 `&server_key` 或 `get_key()`）",
        ));
    }
    Ok(expr)
}

/// 递归检测表达式是否在编译期退化为硬编码字面量。
fn is_compile_time_literal_key(expr: &syn::Expr) -> bool {
    match unwrap_group_ref(expr) {
        syn::Expr::Lit(_) => true,

        syn::Expr::Array(arr) => {
            !arr.elems.is_empty() && arr.elems.iter().all(is_compile_time_literal_key)
        }
        syn::Expr::Repeat(rep) => is_compile_time_literal_key(&rep.expr),

        syn::Expr::Reference(r) => is_compile_time_literal_key(&r.expr),
        syn::Expr::Index(idx) => is_compile_time_literal_key(&idx.expr),
        syn::Expr::Paren(p) => is_compile_time_literal_key(&p.expr),
        syn::Expr::Cast(c) => is_compile_time_literal_key(&c.expr),

        syn::Expr::MethodCall(m) => {
            let method = m.method.to_string();
            let is_view_or_conv = matches!(
                method.as_str(),
                "as_bytes"
                    | "as_slice"
                    | "as_ref"
                    | "as_mut_slice"
                    | "into_bytes"
                    | "to_vec"
                    | "to_owned"
                    | "clone"
                    | "trim"
                    | "trim_ascii"
                    | "repeat"
            );
            is_view_or_conv && is_compile_time_literal_key(&m.receiver)
        }

        syn::Expr::Block(b) => matches!(
            b.block.stmts.last(),
            Some(syn::Stmt::Expr(tail, None)) if is_compile_time_literal_key(tail)
        ),

        syn::Expr::If(i) => {
            let then_is_lit = matches!(
                i.then_branch.stmts.last(),
                Some(syn::Stmt::Expr(tail, None)) if is_compile_time_literal_key(tail)
            );
            let else_is_lit = i
                .else_branch
                .as_ref()
                .is_some_and(|(_, e)| is_compile_time_literal_key(e));
            then_is_lit || else_is_lit
        }
        syn::Expr::Match(m) => m
            .arms
            .iter()
            .any(|arm| is_compile_time_literal_key(&arm.body)),

        syn::Expr::Call(c) => match unwrap_group_ref(&c.func) {
            syn::Expr::Closure(cl) => is_compile_time_literal_key(&cl.body),
            syn::Expr::Paren(p) => matches!(
                unwrap_group_ref(&p.expr),
                syn::Expr::Closure(cl) if is_compile_time_literal_key(&cl.body)
            ),
            _ => false,
        },

        syn::Expr::Macro(m) => {
            let last_ident = m.mac.path.segments.last().map(|s| s.ident.to_string());
            matches!(
                last_ident.as_deref(),
                Some("env" | "option_env" | "include_bytes" | "include_str" | "concat")
            )
        }

        _ => false,
    }
}

// ── 批量派生 `*_user` / `*_key` / `*_key_user` 组合入口 ───────────────────────

macro_rules! def_combined_parsers {
    ($(($user_fn:ident, $user_mac:literal, $key_fn:ident, $key_user_fn:ident, $key_user_mac:literal, $parse_fn:ident -> $ret:ty)),* $(,)?) => {
        $(
            #[allow(dead_code)]
            pub(crate) fn $user_fn(input: TokenStream2) -> syn::Result<($ret, TierParams)> {
                let (payload, tier) = split_user_input(input, $user_mac)?;
                Ok(($parse_fn(payload)?, tier))
            }

            #[allow(dead_code)]
            pub(crate) fn $key_fn(input: TokenStream2, macro_name: &str) -> syn::Result<($ret, KeyPair)> {
                let (payload, keys) = split_key_input(input, macro_name)?;
                Ok(($parse_fn(payload)?, keys))
            }

            #[allow(dead_code)]
            pub(crate) fn $key_user_fn(input: TokenStream2) -> syn::Result<($ret, KeyPair, TierParams)> {
                let (payload, keys, tier) = split_key_user_input(input, $key_user_mac)?;
                Ok(($parse_fn(payload)?, keys, tier))
            }
        )*
    };
}

def_combined_parsers! {
    (parse_str_user,      "s_user!",        parse_str_key,      parse_str_key_user,      "s_key_user!",        parse_str      -> ParsedSeq<u8>),
    (parse_cstr_user,     "cs_user!",       parse_cstr_key,     parse_cstr_key_user,     "cs_key_user!",       parse_cstr     -> ParsedSeq<u8>),
    (parse_bytes_user,    "b_user!",        parse_bytes_key,    parse_bytes_key_user,    "b_key_user!",        parse_bytes    -> ParsedSeq<u8>),
    (parse_words_user,     "w_user!",        parse_words_key,     parse_words_key_user,     "w_key_user!",        parse_words    -> ParsedSeq<u16>),
    (parse_cwords_user,    "cw_user!",       parse_cwords_key,    parse_cwords_key_user,    "cw_key_user!",       parse_cwords   -> ParsedSeq<u16>),
    (parse_dwords_user,   "d_user!",        parse_dwords_key,   parse_dwords_key_user,   "d_key_user!",        parse_dwords   -> ParsedSeq<u32>),
    (parse_qwords_user,   "q_user!",        parse_qwords_key,   parse_qwords_key_user,   "q_key_user!",        parse_qwords   -> ParsedSeq<u64>),
    (parse_file_user,     "f_user!",        parse_file_key,     parse_file_key_user,     "f_key_user!",        parse_file     -> ParsedSeq<u8>),
    (parse_int_user,      "i_user!",        parse_int_key,      parse_int_key_user,      "i_key_user!",        parse_int      -> ParsedInt),
    (parse_float_user,    "fl_user!",       parse_float_key,    parse_float_key_user,    "fl_key_user!",       parse_float    -> ParsedFloat),
    (parse_dqwords_user,  "dq_user!",       parse_dqwords_key,  parse_dqwords_key_user,  "dq_key_user!",       parse_dqwords  -> ParsedDQWords),
}
