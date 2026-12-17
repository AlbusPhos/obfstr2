// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! 多态密文存储策略注册表（`Storage` + `STORAGES`）。
//!
use include_dir::{Dir, include_dir};

use lib_unknown::encoding::base64::base64_encode_vec;
use lib_unknown::encoding::hb2::hb2_encode_to_vec;
use lib_unknown::rand::core::{choose, fill_bytes, random, random_range, shuffle};
use proc_macro2::{
    Ident as Ident2, Literal as Literal2, Span as Span2, TokenStream as TokenStream2,
};
use quote::{format_ident, quote};
use std::sync::LazyLock;

#[derive(Clone)]
pub(crate) struct Storage {
    #[allow(dead_code)]
    pub(crate) name: &'static str,
    /// 完整的变量声明与数据填充 AST。
    /// - `ident`: 输出变量标识符
    /// - `family`: 裸容器家族路径（如 `StackBytes` / `HeapBytes`，不含泛型参数）
    /// - `data`: 密文原始字节；
    pub(crate) ast: fn(&Ident2, &TokenStream2, &[u8]) -> TokenStream2,
    // 判断当前 chunk 长度是否适合此策略
    pub(crate) support: fn(usize) -> bool,
    // 运行时恢复数据的性能开销 0~100
    pub(crate) latency: u8,
}

/// 十六进制字符串存储（MAC/UUID/IPv6）的运行时解码片段。
fn hex_str_decode(
    ident: &Ident2,
    family: &TokenStream2,
    size: usize,
    const_name: &Ident2,
) -> TokenStream2 {
    quote! {
        let mut #ident = unsafe { #family::<#size>::new_zeroed(#size).unwrap_unchecked() };
        {
            let mut _written = 0usize;
            // 直接解码到目标容器的字节视图：省掉 scratch 容器与其拷贝 / 擦除。
            for &s in ::core::hint::black_box(#const_name) {
                if _written >= #size { break; }
                let _rem = #size - _written;
                let _take = if _rem < 16 { _rem } else { 16 };
                let (_, _n) = ::obfstr2::encoding::hex::hex_decode(
                    ::core::hint::black_box(s.as_bytes()),
                    &mut #ident.as_mut_byte_slice()[_written.._written + _take],
                );
                _written += _n;
            }
        }
    }
}

/// 整型数组存储策略生成宏（U64/U128 共用）。
macro_rules! int_array_storage {
    ($tag:ident, $ty:ty, $suffixed:ident, $width:expr) => {
        Storage {
            name: stringify!($tag),
            ast: |ident, family, data| {
                let size = data.len();
                let mut ints = Vec::new();
                for chunk in data.chunks($width) {
                    let mut buf = [0u8; $width];
                    if chunk.len() < $width {
                        fill_bytes(&mut buf);
                    }
                    buf[..chunk.len()].copy_from_slice(chunk);
                    ints.push(Literal2::$suffixed(<$ty>::from_le_bytes(buf)));
                }
                let const_name = Ident2::new(
                    &format!("__STATIC_{}_{}", stringify!($tag), random::<u32>()),
                    Span2::call_site(),
                );
                quote! {
                    static #const_name: &[$ty] = &[#(#ints),*];
                    let mut #ident = #family::<#size>::new();
                    let mut _current_len = 0usize;
                    for &val in ::core::hint::black_box(#const_name) {
                        if _current_len >= #size { break; }
                        let b = ::core::hint::black_box(val).to_le_bytes();
                        let remaining = #size - _current_len;
                        let copy_len = if remaining > $width { $width } else { remaining };
                        unsafe { #ident.extend_from_slice(&b[..copy_len]).unwrap_unchecked(); }
                        _current_len += copy_len;
                    }
                }
            },
            support: |size| (128..=4096).contains(&size),
            latency: 14,
        }
    };
}

struct PemProfile {
    tag: &'static str,
    min_bytes: usize,
    max_bytes: usize,
}
const PEM_PROFILES: &[PemProfile] = &[
    PemProfile {
        tag: "CERTIFICATE",
        min_bytes: 800,
        max_bytes: 1400,
    },
    PemProfile {
        tag: "X509 CERTIFICATE",
        min_bytes: 800,
        max_bytes: 1400,
    },
    PemProfile {
        tag: "CERTIFICATE REQUEST",
        min_bytes: 600,
        max_bytes: 1000,
    },
    PemProfile {
        tag: "NEW CERTIFICATE REQUEST",
        min_bytes: 600,
        max_bytes: 1000,
    },
    PemProfile {
        tag: "RSA PRIVATE KEY",
        min_bytes: 1100,
        max_bytes: 1700,
    },
    PemProfile {
        tag: "PRIVATE KEY",
        min_bytes: 700,
        max_bytes: 1200,
    },
    PemProfile {
        tag: "EC PRIVATE KEY",
        min_bytes: 180,
        max_bytes: 320,
    },
    PemProfile {
        tag: "PUBLIC KEY",
        min_bytes: 200,
        max_bytes: 400,
    },
    PemProfile {
        tag: "RSA PUBLIC KEY",
        min_bytes: 250,
        max_bytes: 450,
    },
];

static ASSETS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/assets");
static TEXT_FILES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut texts = Vec::new();
    if let Some(text_dir) = ASSETS.get_dir("text") {
        let mut stack = vec![text_dir];
        while let Some(dir) = stack.pop() {
            for entry in dir.entries() {
                match entry {
                    include_dir::DirEntry::File(f) => {
                        if let Some(contents) = f.contents_utf8()
                            && !contents.trim().is_empty()
                        {
                            texts.push(contents);
                        }
                    }
                    include_dir::DirEntry::Dir(sub) => stack.push(sub),
                }
            }
        }
    }
    texts
});

/// 把密文编码为 HB2 空白符号串，并随机插入伪特征字符串（约为编码数据的 10%）。
fn hb2_storage_text(data: &[u8]) -> (String, [u8; 2]) {
    let mut table = if random() { *b"\0\n" } else { *b"\0 " };
    shuffle(&mut table);

    let mut out = hb2_encode_to_vec(data, &table);
    let mut budget = (out.len() / 10).max(3);

    if !TEXT_FILES.is_empty() {
        let is_delimiter = |c: &u8| *c == 0 || (c.is_ascii() && table.contains(c));

        let mut attempts = 0;
        while budget > 0 && attempts < 10 {
            attempts += 1;

            let Some(&contents) = choose(&TEXT_FILES) else {
                break;
            };

            let candidates: Vec<&[u8]> = contents
                .as_bytes()
                .split(is_delimiter)
                .filter(|s| !s.is_empty())
                .collect();

            if candidates.is_empty() {
                continue;
            }

            let mut inner_attempts = 0;
            while budget > 0 && inner_attempts < 32 {
                inner_attempts += 1;
                let Some(&snippet) = choose(&candidates) else {
                    break;
                };

                let take = if snippet.len() <= budget {
                    snippet.len()
                } else {
                    let mut i = budget;
                    while i > 0 && (snippet[i] & 0xC0) == 0x80 {
                        i -= 1;
                    }
                    i
                };

                if take == 0 {
                    break;
                }

                let insert_pos = random_range(0..=out.len());
                out.splice(insert_pos..insert_pos, snippet[..take].iter().copied());
                budget -= take;
            }
        }
    }

    // 因为 HB2 的基础字符（\0, \n, ' '）和插入的 snippet 均是合法 UTF-8，且在字符边界插入，安全无损
    let result_str = String::from_utf8_lossy(&out).into_owned();

    (result_str, table)
}

/// 立即数函数存储支持的最大密文块字节数。
const TEXT_IMM_MAX_BYTES: usize = 4096;

/// 随机选择立即数宽度（字节，对应 u8~u64 位宽）：加权偏向 8/4/2 字节以控制代码膨胀。
fn text_imm_pick_width() -> usize {
    match random_range(0..100u8) {
        0..=39 => 8,
        40..=64 => 4,
        65..=79 => 2,
        _ => random_range(1..=8u8) as usize,
    }
}

/// 把一组立即数调用节点折叠为 2..=6 叉的直接调用树，返回根节点。
///
/// 与 `core.rs::fold_chunk_nodes` 相同，折叠函数参数与根作用域变量同名，
/// 因此叶子节点语句可以同时在根作用域和任意层级折叠函数体中复用。
fn text_imm_fold_nodes(
    mut nodes: Vec<TokenStream2>,
    tag: u32,
    ident: &Ident2,
    family: &TokenStream2,
    size: usize,
    defs: &mut Vec<TokenStream2>,
) -> Vec<TokenStream2> {
    const TEXT_IMM_FOLD_MIN: usize = 2;
    const TEXT_IMM_FOLD_MAX: usize = 6;

    let mut depth = 0usize;
    while nodes.len() > TEXT_IMM_FOLD_MAX {
        let mut next = Vec::with_capacity(nodes.len() / 2 + 1);
        let mut groups = nodes.into_iter();
        let mut idx = 0usize;

        loop {
            let cap = random_range(TEXT_IMM_FOLD_MIN..=TEXT_IMM_FOLD_MAX);
            let group: Vec<TokenStream2> = groups.by_ref().take(cap).collect();
            match group.len() {
                0 => break,
                1 => next.extend(group),
                _ => {
                    let fold_fn = format_ident!("__imm_fold_{tag}_{depth}_{idx}");
                    defs.push(quote! {
                        #[inline(never)]
                        #[allow(unused_mut, clippy::all)]
                        fn #fold_fn(#ident: &mut #family::<#size>) {
                            #(#group)*
                        }
                    });
                    next.push(quote! {
                        #[allow(function_casts_as_integer)]
                        let _ = ::core::hint::black_box(#fold_fn) as usize;
                        #fold_fn(::core::hint::black_box(&mut *#ident));
                    });
                    idx += 1;
                }
            }
        }
        nodes = next;
        depth += 1;
    }
    nodes
}

/// 立即数函数存储策略：
fn text_imm_ast(ident: &Ident2, family: &TokenStream2, data: &[u8]) -> TokenStream2 {
    let size = data.len();
    let tag = random::<u32>();
    let mut leaf_defs: Vec<TokenStream2> = Vec::new();
    let mut nodes: Vec<TokenStream2> = Vec::new();
    let mut off = 0usize;
    let mut idx = 0usize;

    while off < size {
        let remaining = size - off;
        let len = text_imm_pick_width().min(remaining);

        let mut buf = [0u8; 8];
        fill_bytes(&mut buf);
        buf[..len].copy_from_slice(&data[off..off + len]);
        let val = Literal2::u64_suffixed(u64::from_le_bytes(buf));

        let fname = format_ident!("__imm_{tag}_{idx}");
        let writes = (0..len).map(|byte_idx| {
            let shift = (byte_idx * 8) as u32;
            quote! { out[#byte_idx] = (v >> #shift) as u8; }
        });
        leaf_defs.push(quote! {
            #[inline(never)]
            #[allow(clippy::all)]
            fn #fname(out: &mut [u8; #len]) {
                let v: u64 = ::core::hint::black_box(#val);
                #(#writes)*
            }
        });

        nodes.push(quote! {
            {
                #[allow(function_casts_as_integer)]
                let _ = ::core::hint::black_box(#fname) as usize;
                let __imm_base = #ident.as_mut_byte_slice().as_mut_ptr();
                let __imm_slot: &mut [u8; #len] = unsafe {
                    &mut *(__imm_base.add(#off) as *mut [u8; #len])
                };
                #fname(::core::hint::black_box(__imm_slot));
            }
        });

        off += len;
        idx += 1;
    }

    // 固定偏移写入使调用顺序与语义无关，生成期直接打乱叶子节点顺序。
    shuffle(&mut nodes);

    let mut defs = leaf_defs;
    let roots = text_imm_fold_nodes(nodes, tag, ident, family, size, &mut defs);

    quote! {
        #(#defs)*
        let mut #ident = unsafe {
            #family::<#size>::new_zeroed(#size).unwrap_unchecked()
        };
        {
            // 内层作用域把根容器重绑定为 `&mut`，使叶子节点与折叠节点在
            // 根作用域和任意折叠函数体中看到完全相同的 `#ident` 类型。
            let #ident: &mut #family::<#size> = &mut #ident;
            #(#roots)*
        }
    }
}

pub(crate) static STORAGES: LazyLock<Vec<Storage>> = LazyLock::new(|| {
    vec![
        // 原始字节切片策略
        Storage {
            name: "bytes",
            ast: |ident, family, data| {
                let size = data.len();
                let enc_literal = Literal2::byte_string(data);
                let enc_ident = format_ident!("__STATIC_B_{}", random::<u32>());
                quote! {
                    static #enc_ident: &[u8] = #enc_literal;
                    let mut #ident = #family::<#size>::new();
                    unsafe {
                        #ident
                            .extend_from_slice(::core::hint::black_box(#enc_ident))
                            .unwrap_unchecked();
                    }
                }
            },
            support: |_| true,
            latency: 1,
        },
        int_array_storage!(U64, u64, u64_suffixed, 8),
        int_array_storage!(U128, u128, u128_suffixed, 16),
        // HB2 空白字符隐写：每个密文字节展开为 8 个 \0/\n 符号，随机夹入伪特征字符串（熵稀释专用）
        Storage {
            name: "hb2",
            ast: |ident, family, data| {
                let size = data.len();

                let (text, table) = hb2_storage_text(data);

                let encoded_literal = Literal2::string(&text);
                let table_literal = Literal2::byte_string(&table);
                let const_name = format_ident!("__STATIC_HB2_{}", random::<u32>());

                quote! {
                    static #const_name: &str = #encoded_literal;
                    let mut #ident = unsafe { #family::<#size>::new_zeroed(#size).unwrap_unchecked() };
                    let (_, _hb2_written) = ::obfstr2::encoding::hb2::hb2_decode(
                        ::core::hint::black_box(#const_name.as_bytes()),
                        #ident.as_mut_byte_slice(),
                        #table_literal,
                    );
                    ::core::hint::black_box(_hb2_written);
                }
            },
            support: |size| (8..=8192).contains(&size),
            latency: 99,
        },
        // MAC 地址隐写存储策略
        Storage {
            name: "mac",
            ast: |ident, family, data| {
                let size = data.len();
                let mut macs = Vec::new();
                for chunk in data.chunks(6) {
                    let mut buf = [0u8; 6];
                    if chunk.len() < 6 {
                        fill_bytes(&mut buf);
                    }
                    buf[..chunk.len()].copy_from_slice(chunk);
                    let mac_str = format!(
                        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\0",
                        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5]
                    );
                    macs.push(mac_str);
                }
                let const_name = format_ident!("__STATIC_MAC_{}", random::<u32>());
                let decode = hex_str_decode(ident, family, size, &const_name);
                quote! {
                    static #const_name: &[&str] = &[#(#macs),*];
                    #decode
                }
            },
            support: |size| (6..=386).contains(&size),
            latency: 44,
        },
        // UUID 隐写存储策略
        Storage {
            name: "uuid",
            ast: |ident, family, data| {
                let size = data.len();
                let mut uuids = Vec::new();
                for chunk in data.chunks(16) {
                    let mut buf = [0u8; 16];
                    if chunk.len() < 16 {
                        fill_bytes(&mut buf);
                    }
                    buf[..chunk.len()].copy_from_slice(chunk);
                    let uuid_str = format!(
                        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}\0",
                        buf[0],
                        buf[1],
                        buf[2],
                        buf[3],
                        buf[4],
                        buf[5],
                        buf[6],
                        buf[7],
                        buf[8],
                        buf[9],
                        buf[10],
                        buf[11],
                        buf[12],
                        buf[13],
                        buf[14],
                        buf[15]
                    );
                    uuids.push(uuid_str);
                }
                let const_name = format_ident!("__STATIC_UUID_{}", random::<u32>());
                let decode = hex_str_decode(ident, family, size, &const_name);
                quote! {
                    static #const_name: &[&str] = &[#(#uuids),*];
                    #decode
                }
            },
            support: |size| (8..=512).contains(&size),
            latency: 36,
        },
        // IPv6 隐写存储策略
        Storage {
            name: "ipv6",
            ast: |ident, family, data| {
                let size = data.len();
                let mut ipv6s = Vec::new();
                for chunk in data.chunks(16) {
                    let mut buf = [0u8; 16];
                    if chunk.len() < 16 {
                        fill_bytes(&mut buf);
                    }
                    buf[..chunk.len()].copy_from_slice(chunk);
                    let ipv6_str = format!(
                        "{:02x}{:02x}:{:02x}{:02x}:{:02x}{:02x}:{:02x}{:02x}:{:02x}{:02x}:{:02x}{:02x}:{:02x}{:02x}:{:02x}{:02x}\0",
                        buf[0],
                        buf[1],
                        buf[2],
                        buf[3],
                        buf[4],
                        buf[5],
                        buf[6],
                        buf[7],
                        buf[8],
                        buf[9],
                        buf[10],
                        buf[11],
                        buf[12],
                        buf[13],
                        buf[14],
                        buf[15]
                    );
                    ipv6s.push(ipv6_str);
                }
                let const_name = format_ident!("__STATIC_IPV6_{}", random::<u32>());
                let decode = hex_str_decode(ident, family, size, &const_name);
                quote! {
                    static #const_name: &[&str] = &[#(#ipv6s),*];
                    #decode
                }
            },
            support: |size| (8..=512).contains(&size),
            latency: 37,
        },
        // PEM 格式拟真存储策略（单连续字符串 + 抗 LLVM DCE 优化）
        Storage {
            name: "pem",
            ast: |ident, family, data| {
                let size = data.len();

                // 1. 随机选取一个 PEM Profile
                let profile_idx = random_range(0..PEM_PROFILES.len());
                let profile = &PEM_PROFILES[profile_idx];

                // 2. 根据 profile 决定总长度
                let min_target = profile.min_bytes.max(size);
                let max_target = profile.max_bytes.max(min_target + 64);
                let mut target_len = random_range(min_target..=max_target);

                // 3. 保证总长度是对齐 3 的倍数，避免生成 '=' padding 字符
                if target_len % 3 != 0 {
                    target_len += 3 - (target_len % 3);
                }

                // 4. 前半部分真实数据，后半部分随机噪声填充
                let mut padded = Vec::with_capacity(target_len);
                padded.extend_from_slice(data);

                let pad_len = target_len - size;
                if pad_len > 0 {
                    let mut dummy_bytes = vec![0u8; pad_len];
                    fill_bytes(&mut dummy_bytes);
                    padded.extend_from_slice(&dummy_bytes);
                }

                // 5. 进行标准 Base64 编码
                let b64 = base64_encode_vec(&padded, false);

                // 6. 拼接为完整的单字符串 PEM 文本（保证内存中绝对连续）
                let tag = profile.tag;
                let mut pem_str = String::with_capacity(b64.len() + 128);
                pem_str.push_str(&format!("-----BEGIN {}-----\n", tag));
                for chunk in b64.chunks(64) {
                    pem_str.push_str(&String::from_utf8_lossy(chunk));
                    pem_str.push('\n');
                }
                pem_str.push_str(&format!("-----END {}-----\n", tag));

                let const_name = format_ident!("__STATIC_PEM_{}", random::<u32>());

                quote! {
                    // 单一连续字符串常量，强制分配在一段连续的 .rodata 空间内
                    static #const_name: &str = #pem_str;
                    let mut #ident = unsafe { #family::<#size>::new_zeroed(#size).unwrap_unchecked() };
                    {
                        let mut _written = 0usize;

                        // 将整个连续 PEM 切片通过 black_box 保护
                        let _pem_bytes = ::core::hint::black_box(#const_name.as_bytes());
                        let mut _pos = 0usize;

                        'pem_outer: while _pos < _pem_bytes.len() && _written < #size {
                            // 查找下一行行尾 (\n)
                            let mut _end = _pos;
                            while _end < _pem_bytes.len() && _pem_bytes[_end] != b'\n' {
                                _end += 1;
                            }
                            let _line = &_pem_bytes[_pos.._end];
                            _pos = _end + 1;

                            // 如果遇到空行或头尾标识（以 '-' 开头）：
                            // 使用 black_box 标记引用，向 LLVM 表明头尾数据已被实际访问，不可剔除
                            if _line.is_empty() || _line[0] == b'-' {
                                ::core::hint::black_box(_line);
                                continue;
                            }

                            let _rem = #size - _written;
                            let _take = if _rem < 48 { _rem } else { 48 };

                            // 直接解码到目标容器的字节视图：省掉 scratch 容器与其拷贝 / 擦除。
                            let (_, _n) = ::obfstr2::encoding::base64::base64_decode(
                                ::core::hint::black_box(_line),
                                &mut #ident.as_mut_byte_slice()[_written.._written + _take],
                            );
                            _written += _n;
                            if _written >= #size { break 'pem_outer; }
                        }
                    }
                }
            },
            support: |size| (128..=8192).contains(&size),
            latency: 51,
        },
        // 立即数函数存储：密文拆分为 u8~u64 立即数函数，仅以指令立即数形式存在于 .text
        Storage {
            name: "text_imm",
            ast: text_imm_ast,
            support: |size| (1..=TEXT_IMM_MAX_BYTES).contains(&size),
            latency: 55,
        },
    ]
});
