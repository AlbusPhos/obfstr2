// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `obfstr2::__runtime_utils` 各辅助函数与编译期加密/编码原语的确定性 roundtrip 测试。

use obfstr2::__runtime_utils::*;
use obfstr2::crypto::core::{boxs, mix::mix64, padding::pkcs7_pad, rotate, shuffle_with, xor};
use obfstr2::encoding::{base64, e2612181};
use obfstr2::types::buffer::StackBytes;

fn sample_data() -> Vec<u8> {
    (0..64u8)
        .map(|i| i.wrapping_mul(37).wrapping_add(11))
        .collect()
}

#[test]
fn in_place_crypto_helpers_roundtrip() {
    let data = sample_data();
    let key = 0x0123_4567_89AB_CDEFu64;
    let iv = 0xA5u8;

    // cbc_xor
    let mut buf = data.clone();
    let mut l = iv;
    for c in buf.iter_mut() {
        *c ^= key.rotate_left(l as u32) as u8;
        l = *c;
    }
    cbc_xor_dec(&mut buf, key, iv);
    assert_eq!(buf, data, "cbc_xor");

    // xor_diff
    let mut buf = data.clone();
    let mut prev = iv;
    for (i, c) in buf.iter_mut().enumerate() {
        let k = mix64(key ^ i as u64) as u8;
        let ct = (*c ^ k).wrapping_sub(prev);
        *c = ct;
        prev = ct;
    }
    xor_diff_dec(&mut buf, key, iv);
    assert_eq!(buf, data, "xor_diff");

    // rot_xor
    let mut buf = data.clone();
    for (i, c) in buf.iter_mut().enumerate() {
        let m = mix64(key ^ i as u64);
        let rot = (m % 8) as u32;
        let x = (m >> 8) as u8;
        *c = (*c).rotate_left(rot) ^ x;
    }
    rot_xor_dec(&mut buf, key);
    assert_eq!(buf, data, "rot_xor");

    // sbox_static
    let mut buf = data.clone();
    for c in buf.iter_mut() {
        *c = boxs::s8(*c, &boxs::S1);
    }
    sbox_static_dec(&mut buf);
    assert_eq!(buf, data, "sbox_static");

    // pbox_dynamic
    let mut buf = data.clone();
    let p = boxs::gen_p(key);
    for c in buf.iter_mut() {
        *c = boxs::p8(*c, &p);
    }
    pbox_dynamic_dec(&mut buf, key);
    assert_eq!(buf, data, "pbox_dynamic");

    // sbox_dynamic
    let mut buf = data.clone();
    let s = boxs::gen_s(key);
    for c in buf.iter_mut() {
        *c = boxs::s8(*c, &s);
    }
    sbox_dynamic_dec(&mut buf, key);
    assert_eq!(buf, data, "sbox_dynamic");

    // rot_xor_f
    let mut buf = data.clone();
    for (i, c) in buf.iter_mut().enumerate() {
        let m = mix64(key ^ i as u64);
        let rot = (m % 8) as u32;
        let x = (m >> 8) as u8;
        *c = xor::f_xor_u8(rotate::f_rotate_left_u8(*c, rot), x);
    }
    rot_xor_f_dec(&mut buf, key);
    assert_eq!(buf, data, "rot_xor_f");

    // xor_diff_f
    let mut buf = data.clone();
    let mut prev = iv;
    for (i, c) in buf.iter_mut().enumerate() {
        let k = mix64(key ^ i as u64) as u8;
        let ct = xor::f_xor_u8(*c, k).wrapping_sub(prev);
        *c = ct;
        prev = ct;
    }
    xor_diff_f_dec(&mut buf, key, iv);
    assert_eq!(buf, data, "xor_diff_f");

    // fisher_yates
    let seed = ((iv as u128) << 64) | key as u128;
    let mut buf = shuffle_with(data.clone(), seed);
    fisher_yates_dec(&mut buf, key, iv);
    assert_eq!(buf, data, "fisher_yates");

    // chacha20（对称流密码）
    let mut buf = data.clone();
    let key_b = std::hint::black_box(key);
    let iv_b = std::hint::black_box(iv);
    let _ = obfstr2::crypto::chacha20::chacha20_1(&mut buf, key_b, iv_b);
    assert_ne!(buf, data, "chacha20 should alter data");
    let _ = obfstr2::crypto::chacha20::chacha20_1(&mut buf, key_b, iv_b);
    assert_eq!(buf, data, "chacha20");

    // spn_2r
    let mut buf = data.clone();
    for round in 0..2u64 {
        let s_raw = key ^ round ^ 0xA5A5_A5A5_A5A5_A5A5u64;
        let p_raw = key ^ round ^ 0x5A5A_5A5A_5A5A_5A5Au64;
        let rk_raw = key ^ round ^ 0xDEAD_BEEF_DEAD_BEEFu64;
        let s = boxs::gen_s(mix64(s_raw));
        let p = boxs::gen_p(mix64(p_raw));
        let rk = mix64(rk_raw) as u8;
        for c in buf.iter_mut() {
            *c = boxs::s8(*c, &s);
        }
        for c in buf.iter_mut() {
            *c = boxs::p8(*c, &p);
        }
        for c in buf.iter_mut() {
            *c ^= rk;
        }
    }
    spn_2r_dec(&mut buf, key);
    assert_eq!(buf, data, "spn_2r");
}

#[test]
fn container_crypto_helpers_roundtrip() {
    let key = 0xDEAD_BEEF_CAFE_BABEu64;
    let iv = 0x5Au8;
    let plain = b"hello, runtime!";

    // pkcs7_16
    let mut padded = [0u8; 32];
    let padded_len = pkcs7_pad(plain, &mut padded, 16).expect("pkcs7_pad");
    let enc = StackBytes::<16>::try_from(&padded[..padded_len]).expect("enc container");
    let out: StackBytes<15> = pkcs7_16_unpad(enc, plain.len());
    assert_eq!(out.as_slice(), plain, "pkcs7_16");

    // aac2612182
    let mut ct_buf = vec![0u8; plain.len() + 64];
    let ct_len = obfstr2::crypto::aac2612182::aac2612182(plain, &mut ct_buf, key, iv as u64)
        .expect("aac2612182 encrypt");
    let enc = StackBytes::<64>::try_from(&ct_buf[..ct_len]).expect("aac2612182 enc container");
    let out: StackBytes<15> = aac2612182_decrypt(enc, plain.len(), key, iv);
    assert_eq!(out.as_slice(), plain, "aac2612182");
}

#[test]
fn storage_decoders_roundtrip() {
    let data = sample_data();

    // hex lines（MAC/UUID/IPv6 共用）
    let mut lines: Vec<String> = Vec::new();
    for chunk in data.chunks(6) {
        let mut buf = [0u8; 6];
        buf[..chunk.len()].copy_from_slice(chunk);
        lines.push(format!(
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\0",
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5]
        ));
    }
    let line_refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut out = vec![0u8; data.len()];
    decode_hex_lines(&mut out, &line_refs);
    assert_eq!(out, data, "hex_lines");

    // u64 / u128 小端字数组（含尾部截断）
    let words64: Vec<u64> = data
        .chunks(8)
        .map(|chunk| {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            u64::from_le_bytes(buf)
        })
        .collect();
    let mut out = vec![0u8; data.len()];
    decode_u64_words(&mut out, &words64);
    assert_eq!(out, data, "u64 words");

    let words128: Vec<u128> = data
        .chunks(16)
        .map(|chunk| {
            let mut buf = [0u8; 16];
            buf[..chunk.len()].copy_from_slice(chunk);
            u128::from_le_bytes(buf)
        })
        .collect();
    let mut out = vec![0u8; data.len()];
    decode_u128_words(&mut out, &words128);
    assert_eq!(out, data, "u128 words");

    // e2612181
    let table = *b"\0\n";
    let mut hb2_encoded = vec![0u8; data.len() * 8];
    let (_, written) = e2612181::e2612181_encode(&data, &mut hb2_encoded, &table);
    assert_eq!(written, data.len() * 8);
    let mut out = vec![0u8; data.len()];
    let (_, written) = e2612181::e2612181_decode(&hb2_encoded, &mut out, &table);
    let _ = std::hint::black_box(written);
    assert_eq!(out, data, "e2612181");

    // pem
    let mut b64 = vec![0u8; base64::base64_encode_len(data.len(), false)];
    let (_, b64_len) = base64::base64_encode(&data, &mut b64, false);
    b64.truncate(b64_len);
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    for chunk in b64.chunks(64) {
        pem.push_str(std::str::from_utf8(chunk).expect("base64 ascii"));
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    let mut out = vec![0u8; data.len()];
    decode_pem(&mut out, pem.as_bytes());
    assert_eq!(out, data, "pem");

    // html 隐藏标签背景色扫描（乱序索引、诱饵索引、尾部不足 4 字节）
    let html = concat!(
        r#"<html><body>"#,
        r#"<span data-idx="1" style="display:none;background-color:#0fed9999"></span>"#,
        r#"<!-- <span data-idx="2" style="background:#00000000"></span> -->"#,
        r#"<span data-idx="999" style="display:none;background-color:#deadbeef"></span>"#,
        r#"<span data-idx="0" style="display:none;background-color:#1234ABCD"></span>"#,
        r#"</body></html>"#
    );
    let mut out = vec![0u8; 6];
    decode_html_stego(&mut out, html.as_bytes());
    assert_eq!(out, [0x12, 0x34, 0xAB, 0xCD, 0x0F, 0xED], "html stego");
}

#[test]
fn zeroed_container_and_slot() {
    let mut buf: StackBytes<10> = StackBytes::<10>::new_zeroed(10).expect("new_zeroed");
    assert_eq!(buf.len(), 10);
    assert!(buf.as_slice().iter().all(|&b| b == 0));
    // SAFETY: `2 + 4 <= 10`，且 `u8` 数组对齐要求为 1。
    let slot = unsafe { &mut *(buf.as_mut_byte_slice().as_mut_ptr().add(2) as *mut [u8; 4]) };
    write_le_const(slot, 0x0403_0201u64);
    assert_eq!(&buf.as_slice()[2..6], &[1, 2, 3, 4]);
}
