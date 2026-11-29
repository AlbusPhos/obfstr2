// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `crate::types::words` 单测：`u32` / `u64` / `u128` 数组解析、范围校验、
//! 档位与自定义档展开。

#![allow(clippy::expect_used)]

use crate::core::{TIER_BALANCED, TierParams};
use crate::parse::{
    ParsedDQWords, ParsedDWords, ParsedQWords, parse_dqwords, parse_dwords, parse_qwords,
};
use crate::types::{d_user, d1, d2, d3, dq_user, dq1, dq2, dq3, q_user, q1, q2, q3};
use proc_macro2::TokenStream as TokenStream2;

fn token(s: &str) -> TokenStream2 {
    match s.parse() {
        Ok(t) => t,
        Err(e) => panic!("测试输入 {s:?} 不是合法 TokenStream: {e}"),
    }
}

fn parse_d(s: &str) -> ParsedDWords {
    match parse_dwords(token(s)) {
        Ok(p) => p,
        Err(e) => panic!("解析 {s:?} 失败: {e}"),
    }
}

fn parse_q(s: &str) -> ParsedQWords {
    match parse_qwords(token(s)) {
        Ok(p) => p,
        Err(e) => panic!("解析 {s:?} 失败: {e}"),
    }
}

fn parse_dq(s: &str) -> ParsedDQWords {
    match parse_dqwords(token(s)) {
        Ok(p) => p,
        Err(e) => panic!("解析 {s:?} 失败: {e}"),
    }
}

#[test]
fn d_parse_values() {
    assert_eq!(
        parse_d("[0, 1u32, 0xDEAD_BEEFu32]").units,
        vec![0, 1, 0xDEAD_BEEF]
    );
    assert!(parse_d("[]").units.is_empty());
    // 允许任意整数后缀，只要值落在 u32 范围内。
    assert_eq!(parse_d("[1u8, 2i16, 3usize]").units, vec![1, 2, 3]);
}

#[test]
fn q_parse_values() {
    assert_eq!(
        parse_q("[0, 1u64, 0x0123_4567_89AB_CDEFu64]").units,
        vec![0, 1, 0x0123_4567_89AB_CDEF]
    );
    assert!(parse_q("[]").units.is_empty());
    assert_eq!(parse_q("[1u8, 2i16, 3u32]").units, vec![1, 2, 3]);
}

#[test]
fn dq_parse_values() {
    assert_eq!(
        parse_dq("[0, 1u128, 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEFu128]").units,
        vec![0, 1, 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF]
    );
    assert!(parse_dq("[]").units.is_empty());
    assert_eq!(parse_dq("[1u8, 2i16, 3u64]").units, vec![1, 2, 3]);
    assert_eq!(parse_dq("[0x41u128; 3]").units, vec![0x41u128, 0x41, 0x41]);
}

#[test]
fn reject_invalid_elements() {
    for (input, needle) in [
        ("[1, 2.0]", "只接受 u32 整数字面量"),
        ("[-1]", "负数不能用于无符号整数类型 u32"),
        ("[value]", "只接受 u32 整数字面量"),
        ("[1f32]", "不支持的整数后缀"),
    ] {
        let e = match parse_dwords(token(input)) {
            Ok(_) => panic!("{input:?} 应当解析失败"),
            Err(e) => e.to_string(),
        };
        assert!(e.contains(needle), "实际: {e}");
    }

    let e = match parse_qwords(token("[18446744073709551616u128]")) {
        Ok(_) => panic!("超出 u64 范围的字面量应当解析失败"),
        Err(e) => e.to_string(),
    };
    assert!(e.contains("超出 u64 范围"), "实际: {e}");

    let e = match parse_dqwords(token("[340282366920938463463374607431768211456u128]")) {
        Ok(_) => panic!("超出 u128 范围的字面量应当解析失败"),
        Err(e) => e.to_string(),
    };
    assert!(e.contains("超出 u128 范围"), "实际: {e}");
}

#[test]
fn scalar_sequence_literal_forms() {
    // 字符串按字符码点、C 字符串含结尾 0、字节串按字节值展开。
    assert_eq!(parse_d(r#""AB""#).units, vec![65, 66]);
    assert_eq!(parse_d(r#"c"AB""#).units, vec![65, 66, 0]);
    assert_eq!(parse_d(r#"b"AB""#).units, vec![65, 66]);
    assert_eq!(parse_d("[b'A', 'B']").units, vec![65, 66]);

    assert_eq!(parse_q(r#""AB""#).units, vec![65, 66]);
    assert_eq!(parse_q(r#"c"AB""#).units, vec![65, 66, 0]);
    assert_eq!(parse_q(r#"b"AB""#).units, vec![65, 66]);

    assert_eq!(parse_dq(r#""AB""#).units, vec![65, 66]);
    assert_eq!(parse_dq(r#"c"AB""#).units, vec![65, 66, 0]);
    assert_eq!(parse_dq(r#"b"AB""#).units, vec![65, 66]);
}

#[test]
fn reject_non_array() {
    for (input, needle) in [("42u32", "只接受"), ("some_expr", "只接受")] {
        let e = match parse_dwords(token(input)) {
            Ok(_) => panic!("{input:?} 应当解析失败"),
            Err(e) => e.to_string(),
        };
        assert!(e.contains(needle), "实际: {e}");
    }
}

#[test]
fn polymorphic_two_expansions_differ() {
    let a = d2(parse_d("[1u32, 2, 3]")).expect("d2").to_string();
    let b = d2(parse_d("[1u32, 2, 3]")).expect("d2").to_string();
    assert_ne!(a, b, "两次展开应多态不同");

    let a = q2(parse_q("[1u64, 2, 3]")).expect("q2").to_string();
    let b = q2(parse_q("[1u64, 2, 3]")).expect("q2").to_string();
    assert_ne!(a, b, "两次展开应多态不同");

    let a = dq2(parse_dq("[1u128, 2, 3]")).expect("dq2").to_string();
    let b = dq2(parse_dq("[1u128, 2, 3]")).expect("dq2").to_string();
    assert_ne!(a, b, "两次展开应多态不同");
}

#[test]
fn tiers_accept_empty_and_edge_values() {
    for f in [d1, d2, d3] {
        assert!(!f(parse_d("[]")).expect("empty").is_empty());
        assert!(!f(parse_d("[0, 0xFFFF_FFFFu32]")).expect("edge").is_empty());
    }
    for f in [q1, q2, q3] {
        assert!(!f(parse_q("[]")).expect("empty").is_empty());
        assert!(
            !f(parse_q("[0, 0xFFFF_FFFF_FFFF_FFFFu64]"))
                .expect("edge")
                .is_empty()
        );
    }
    for f in [dq1, dq2, dq3] {
        assert!(!f(parse_dq("[]")).expect("empty").is_empty());
        assert!(
            !f(parse_dq(
                "[0, 0xFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFFu128]"
            ))
            .expect("edge")
            .is_empty()
        );
    }
}

#[test]
fn user_tier_accepts_custom_params() {
    let tier = TierParams {
        prefer_stack: true,
        ..TIER_BALANCED.clone()
    };
    assert!(
        !d_user(parse_d("[1u32, 2, 3]"), tier.clone())
            .expect("d_user")
            .is_empty()
    );
    assert!(
        !q_user(parse_q("[1u64, 2, 3]"), tier.clone())
            .expect("q_user")
            .is_empty()
    );
    assert!(
        !dq_user(parse_dq("[1u128, 2, 3]"), tier)
            .expect("dq_user")
            .is_empty()
    );
}
