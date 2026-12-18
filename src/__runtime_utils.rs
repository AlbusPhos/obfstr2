// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! 宏展开代码使用的运行期工具函数。
//!
//! 本模块仅供 `obfstr2-macros` 生成的代码调用，属于内部实现细节，
//! 不保证 API 稳定性；签名或行为可能随版本变化。

use crate::crypto::core::{boxs, mix::mix64, rotate, xor};
use crate::encoding::{base64, hex};
use crate::types::buffer::Buffer;
use core::hint::black_box;

/// CBC 模式异或链逆变换。
pub fn cbc_xor_dec(buf: &mut [u8], key: u64, iv: u8) {
    let mut l = iv;
    for c in buf.iter_mut() {
        let next_l = *c;
        let v = *c ^ key.rotate_left(l as u32) as u8;
        *c = v;
        l = next_l;
    }
}

/// 位置密钥流 + 前向差分异或逆变换。
pub fn xor_diff_dec(buf: &mut [u8], key: u64, iv: u8) {
    let mut prev = black_box(iv);
    for (i, c) in buf.iter_mut().enumerate() {
        let next_prev = *c;
        let k = black_box(mix64(key ^ i as u64) as u8);
        let v = (*c).wrapping_add(prev) ^ k;
        *c = black_box(v);
        prev = black_box(next_prev);
    }
}

/// 动态位移 + 位置流异或逆变换。
pub fn rot_xor_dec(buf: &mut [u8], key: u64) {
    for (i, c) in buf.iter_mut().enumerate() {
        let m = black_box(mix64(key ^ i as u64));
        let rot = black_box((m % 8) as u32);
        let x = black_box((m >> 8) as u8);
        *c ^= x;
        let v = c.rotate_right(rot);
        *c = black_box(v);
    }
}

/// 静态 S-Box 逆替换。
pub fn sbox_static_dec(buf: &mut [u8]) {
    for c in buf.iter_mut() {
        let v = boxs::s8(*c, &boxs::S2);
        *c = black_box(v);
    }
}

/// 动态 P-Box 逆置换。
pub fn pbox_dynamic_dec(buf: &mut [u8], key: u64) {
    let p = black_box(boxs::gen_p(key));
    // SAFETY: `gen_p` 按构造生成合法比特置换表，求逆必定成功。
    let p_inv = black_box(unsafe { boxs::inv_p(&p).unwrap_unchecked() });
    for c in buf.iter_mut() {
        let v = boxs::p8(*c, &p_inv);
        *c = black_box(v);
    }
}

/// 动态 S-Box 逆替换。
pub fn sbox_dynamic_dec(buf: &mut [u8], key: u64) {
    let s = black_box(boxs::gen_s(key));
    // SAFETY: `gen_s` 按构造生成合法字节置换表，求逆必定成功。
    let s_inv = black_box(unsafe { boxs::inv_s(&s).unwrap_unchecked() });
    for c in buf.iter_mut() {
        let v = boxs::s8(*c, &s_inv);
        *c = black_box(v);
    }
}

/// 浮点化旋转 + 异或逆变换。
pub fn rot_xor_f_dec(buf: &mut [u8], key: u64) {
    let key = black_box(key);
    for (i, c) in buf.iter_mut().enumerate() {
        let m = black_box(mix64(key ^ i as u64));
        let rot = black_box((m % 8) as u32);
        let x = black_box((m >> 8) as u8);
        let v = xor::f_xor_u8(*c, x);
        let w = rotate::f_rotate_right_u8(v, rot);
        *c = black_box(w);
    }
}

/// 浮点化 XOR 差分链逆变换。
pub fn xor_diff_f_dec(buf: &mut [u8], key: u64, iv: u8) {
    let key = black_box(key);
    let mut prev = black_box(iv);
    for (i, c) in buf.iter_mut().enumerate() {
        let next_prev = *c;
        let k = black_box(mix64(key ^ i as u64) as u8);
        let xored = (*c).wrapping_add(prev);
        let v = xor::f_xor_u8(xored, k);
        *c = black_box(v);
        prev = black_box(next_prev);
    }
}

/// 密钥相关 Fisher-Yates 逆置换。
pub fn fisher_yates_dec(buf: &mut [u8], key: u64, iv: u8) {
    let key = black_box(key);
    let iv = black_box(iv);
    let s = black_box(((iv as u128) << 64) | (key as u128));
    let _ = crate::crypto::core::unshuffle_with(buf, s);
}

/// 两轮 SPN 逆变换。
pub fn spn_2r_dec(buf: &mut [u8], key: u64) {
    let key = black_box(key);
    for round in black_box((0..2u64).rev()) {
        let s_raw = key ^ round ^ 0xA5A5_A5A5_A5A5_A5A5u64;
        let p_raw = key ^ round ^ 0x5A5A_5A5A_5A5A_5A5Au64;
        let rk_raw = key ^ round ^ 0xDEAD_BEEF_DEAD_BEEFu64;
        let s = boxs::gen_s(mix64(s_raw));
        let p = boxs::gen_p(mix64(p_raw));
        let rk = black_box(mix64(rk_raw) as u8);
        // SAFETY: `gen_s` / `gen_p` 按构造生成合法置换表，求逆必定成功。
        let s_inv = black_box(unsafe { boxs::inv_s(&s).unwrap_unchecked() });
        let p_inv = black_box(unsafe { boxs::inv_p(&p).unwrap_unchecked() });
        for c in buf.iter_mut() {
            *c ^= rk;
        }
        for c in buf.iter_mut() {
            let v = boxs::p8(*c, &p_inv);
            *c = black_box(v);
        }
        for c in buf.iter_mut() {
            let v = boxs::s8(*c, &s_inv);
            *c = black_box(v);
        }
    }
}

/// AAC2612182 解密并返回容量为 `out_len` 的新容器；输入容器在函数返回前被消费并触发清零。
pub fn aac2612182_decrypt<BOut: Buffer<u8>, BIn: Buffer<u8>>(
    enc: BIn,
    out_len: usize,
    key: u64,
    iv: u8,
) -> BOut {
    // SAFETY: 生成代码以 `BOut = 目标容器::<out_len>` 调用。
    let mut out = unsafe { BOut::new_zeroed(out_len).unwrap_unchecked() };
    let _ = crate::crypto::aac2612182::iaac2612182(
        enc.as_byte_slice(),
        out.as_mut_byte_slice(),
        key,
        iv as u64,
    );
    drop(enc);
    out
}

/// PKCS#7 去填充并返回容量为 `out_len` 的新容器；输入容器在函数返回前被消费并触发清零。
pub fn pkcs7_16_unpad<BOut: Buffer<u8>, BIn: Buffer<u8>>(enc: BIn, out_len: usize) -> BOut {
    // SAFETY: 生成代码以 `BOut = 目标容器::<out_len>` 调用。
    let mut out = unsafe { BOut::new_zeroed(out_len).unwrap_unchecked() };
    let _ = black_box(
        crate::crypto::core::padding::pkcs7_unpad(
            enc.as_byte_slice(),
            out.as_mut_byte_slice(),
            16usize,
        )
        .ok(),
    );
    drop(enc);
    out
}

/// 十六进制字符串数组（MAC/UUID/IPv6）解码到目标字节切片。
pub fn decode_hex_lines(dest: &mut [u8], lines: &[&str]) {
    let mut written = 0usize;
    for &s in black_box(lines) {
        if written >= dest.len() {
            break;
        }
        let rem = dest.len() - written;
        let take = if rem < 16 { rem } else { 16 };
        let (_, n) = hex::hex_decode(black_box(s.as_bytes()), &mut dest[written..written + take]);
        written += n;
    }
}

macro_rules! impl_decode_le_words {
    ($name:ident, $ty:ty, $width:expr) => {
        /// 将小端定宽字数组按字节序列解码到目标字节切片。
        #[inline(always)]
        pub fn $name(dest: &mut [u8], words: &[$ty]) {
            let mut current_len = 0usize;
            for &val in black_box(words) {
                if current_len >= dest.len() {
                    break;
                }
                let b = black_box(val).to_le_bytes();
                let remaining = dest.len() - current_len;
                let copy_len = if remaining > $width {
                    $width
                } else {
                    remaining
                };
                dest[current_len..current_len + copy_len].copy_from_slice(&b[..copy_len]);
                current_len += copy_len;
            }
        }
    };
}

impl_decode_le_words!(decode_u64_words, u64, 8);
impl_decode_le_words!(decode_u128_words, u128, 16);

/// PEM 文本逐行 Base64 解码到目标字节切片。
pub fn decode_pem(dest: &mut [u8], pem: &[u8]) {
    let pem = black_box(pem);
    let mut written = 0usize;
    let mut pos = 0usize;
    'pem_outer: while pos < pem.len() && written < dest.len() {
        let mut end = pos;
        while end < pem.len() && pem[end] != b'\n' {
            end += 1;
        }
        let line = &pem[pos..end];
        pos = end.saturating_add(1);

        if line.is_empty() || line[0] == b'-' {
            let _ = black_box(line);
            continue;
        }

        let rem = dest.len() - written;
        let take = if rem < 48 { rem } else { 48 };
        let (_, n) = base64::base64_decode(black_box(line), &mut dest[written..written + take]);
        written += n;
        if written >= dest.len() {
            break 'pem_outer;
        }
    }
}

/// HTML 隐藏标签背景色隐写扫描解码到目标字节切片。
pub fn decode_html_stego(dest: &mut [u8], html: &[u8]) {
    const MARKER: &[u8] = b"data-idx=\"";
    let html = black_box(html);
    let marker_len = MARKER.len();
    let mut decoded = 0usize;
    let mut i = 0usize;

    while i + marker_len <= html.len() {
        if html[i] != MARKER[0] {
            i += 1;
            continue;
        }
        let mut matched = true;
        let mut k = 0usize;
        while k < marker_len {
            if html[i + k] != MARKER[k] {
                matched = false;
                break;
            }
            k += 1;
        }
        if !matched {
            i += 1;
            continue;
        }

        let mut p = i + marker_len;
        let mut idx = 0usize;
        let mut digits = 0usize;
        while p < html.len() {
            let c = html[p];
            if c.is_ascii_digit() {
                idx = idx.wrapping_mul(10).wrapping_add((c - b'0') as usize);
                digits += 1;
                p += 1;
            } else {
                break;
            }
        }
        if digits == 0 || p >= html.len() || html[p] != b'"' {
            i += marker_len;
            continue;
        }

        let mut q = p + 1;
        while q < html.len() {
            let c = html[q];
            if c == b'#' || c == b'>' || c == b'<' {
                break;
            }
            q += 1;
        }
        if q >= html.len() || html[q] != b'#' {
            i += marker_len;
            continue;
        }

        let hex_start = q + 1;
        let mut hex_end = hex_start;
        while hex_end < html.len() && html[hex_end].is_ascii_hexdigit() {
            hex_end += 1;
        }
        if hex_end - hex_start == 8 {
            let off = idx.saturating_mul(4);
            if off < dest.len() {
                let rem = dest.len() - off;
                let take = if rem < 4 { rem } else { 4 };
                let (_, n) = hex::hex_decode(&html[hex_start..hex_end], &mut dest[off..off + take]);
                decoded += n;
            }
            i = hex_end;
            continue;
        }
        i += 1;
    }
    let _ = black_box(decoded);
}

/// 将 `u64` 的低 `N` 字节按小端写入定长数组；`N <= 8`。
pub fn write_le_const<const N: usize>(out: &mut [u8; N], v: u64) {
    debug_assert!(N <= 8);
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = (v >> (i * 8)) as u8;
    }
}
