// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! 多态密文存储策略注册表（`Storage` + `STORAGES`）。
//!
use include_dir::{Dir, include_dir};

use lib_unknown::encoding::base64::base64_encode_vec;
use lib_unknown::encoding::e2612181::e2612181_encode_to_vec;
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
        ::obfstr2::__runtime_utils::decode_hex_lines(
            #ident.as_mut_byte_slice(),
            #const_name,
        );
    }
}

/// 整型数组存储策略生成宏（U64/U128 共用）。
macro_rules! int_array_storage {
    ($tag:ident, $ty:ty, $suffixed:ident, $width:expr, $decode:ident) => {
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
                    let mut #ident = unsafe { #family::<#size>::new_zeroed(#size).unwrap_unchecked() };
                    ::obfstr2::__runtime_utils::$decode(
                        #ident.as_mut_byte_slice(),
                        #const_name,
                    );
                }
            },
            support: |size| (128..=4096).contains(&size),
            latency: 7,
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

/// 把密文编码为 E2612181 空白符号串，并随机插入伪特征字符串（约为编码数据的 10%）。
fn e2612181_storage_text(data: &[u8]) -> (String, [u8; 2]) {
    let mut table = if random() { *b"\0\n" } else { *b"\0 " };
    shuffle(&mut table);

    let mut out = e2612181_encode_to_vec(data, &table);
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

    // 因为 E2612181 的基础字符（\0, \n, ' '）和插入的 snippet 均是合法 UTF-8，且在字符边界插入，安全无损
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
        leaf_defs.push(quote! {
            #[inline(never)]
            #[allow(clippy::all)]
            fn #fname(out: &mut [u8; #len]) {
                let v: u64 = ::core::hint::black_box(#val);
                ::obfstr2::__runtime_utils::write_le_const(out, v);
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

/// HTML 隐藏标签背景色隐写支持的最大密文块字节数。
const HTML_STEG_MAX_BYTES: usize = 1024;
/// 隐藏标签上的索引属性标记前缀（始终使用双引号）。
const HTML_INDEX_MARKER: &str = "data-idx=\"";
/// 诱饵隐藏标签使用的起始索引，保证乘 4 后超过支持的最大容器大小。
const HTML_DECOY_INDEX_MIN: u32 = (HTML_STEG_MAX_BYTES / 4 + 1) as u32;
/// 模板目录为空或缺失时的兜底页面。
const HTML_FALLBACK_TEMPLATE: &str = concat!(
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">",
    "<title>App</title></head><body><div id=\"app\"></div></body></html>"
);
/// 仅使用可出现在 phrasing content 中的行内标签，便于插入模板的任意合法内联位置。
const HTML_TAG_NAMES: &[&str] = &[
    "span", "i", "b", "em", "small", "code", "s", "u", "mark", "abbr",
];
const HTML_HIDE_STYLES: &[&str] = &[
    "display:none;background-color:{c}",
    "display:none;background:{c}",
    "visibility:hidden;background-color:{c}",
    "position:absolute;left:-9999px;top:-9999px;background:{c}",
    "width:0;height:0;overflow:hidden;background-color:{c}",
    "opacity:0;pointer-events:none;background:{c}",
    "clip-path:inset(50%);background-color:{c}",
    "position:fixed;left:-100vw;top:-100vw;background:{c}",
];

pub(crate) static HTML_TEMPLATES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut templates = Vec::new();
    if let Some(html_dir) = ASSETS.get_dir("html") {
        for entry in html_dir.entries() {
            if let include_dir::DirEntry::File(file) = entry
                && file.path().extension().and_then(|ext| ext.to_str()) == Some("html")
                && let Some(contents) = file.contents_utf8()
            {
                templates.push(contents);
            }
        }
    }
    templates
});

fn html_ascii_lower(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| (*byte as char).to_ascii_lowercase())
        .collect()
}

/// 找到标签结束 `>` 之后的位置，扫描时跳过引号内的 `>`。
fn html_find_tag_end(bytes: &[u8], mut i: usize) -> usize {
    let mut quote = 0u8;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn html_find_comment_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .windows(3)
        .position(|window| window == b"-->")
        .map_or(bytes.len(), |pos| from + pos + 3)
}

/// 跳过 raw-text 元素内部内容，返回结束标签 `>` 之后的位置。
fn html_find_raw_text_end(bytes: &[u8], from: usize, tag: &str) -> usize {
    let needle = format!("</{tag}");
    let needle = needle.as_bytes();
    let mut i = from;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            return html_find_tag_end(bytes, i + needle.len());
        }
        i += 1;
    }
    bytes.len()
}

/// 当前栈顶元素上下文是否允许插入行内 phrasing 元素。
fn html_context_allows_inline(top: Option<&str>) -> bool {
    matches!(
        top,
        Some(
            "body"
                | "div"
                | "main"
                | "section"
                | "article"
                | "header"
                | "footer"
                | "nav"
                | "aside"
                | "form"
                | "fieldset"
                | "p"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "span"
                | "label"
                | "button"
                | "li"
                | "td"
                | "th"
                | "blockquote"
                | "legend"
                | "figcaption"
                | "strong"
                | "em"
                | "small"
                | "code"
                | "a"
                | "summary"
                | "details"
        )
    )
}

/// 轻量解析 HTML 模板，收集可安全插入行内隐藏标签的字节偏移。
///
/// 跳过注释/声明/标签内部、raw-text 元素（script/style/textarea/title）以及
/// 表格/列表/select/head 等不允许行内元素直接作为子节点的上下文；在文本节点
/// 的空白与标点边界、标签边界处收集候选位置，最终排序去重。
pub(crate) fn html_collect_insertion_points(template: &str) -> Vec<usize> {
    let bytes = template.as_bytes();
    let mut points = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &bytes[i..];
            if rest.starts_with(b"<!--") {
                i = html_find_comment_end(bytes, i + 4);
                continue;
            }
            if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
                i = html_find_tag_end(bytes, i + 2);
                continue;
            }
            if rest.len() >= 2 && rest[1] == b'/' {
                let name_start = i + 2;
                let mut name_end = name_start;
                while name_end < bytes.len()
                    && !bytes[name_end].is_ascii_whitespace()
                    && bytes[name_end] != b'>'
                {
                    name_end += 1;
                }
                let name = html_ascii_lower(&bytes[name_start..name_end]);
                if html_context_allows_inline(stack.last().map(String::as_str)) {
                    points.push(i);
                }
                if let Some(pos) = stack.iter().rposition(|open| *open == name) {
                    stack.truncate(pos);
                }
                i = html_find_tag_end(bytes, name_end);
                if html_context_allows_inline(stack.last().map(String::as_str)) {
                    points.push(i);
                }
                continue;
            }
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < bytes.len()
                && (bytes[name_end].is_ascii_alphanumeric()
                    || bytes[name_end] == b'-'
                    || bytes[name_end] == b':')
            {
                name_end += 1;
            }
            if name_end > name_start {
                let name = html_ascii_lower(&bytes[name_start..name_end]);
                if html_context_allows_inline(stack.last().map(String::as_str)) {
                    points.push(i);
                }
                let tag_end = html_find_tag_end(bytes, name_end);
                let self_closing = tag_end >= i + 2 && bytes[tag_end - 2] == b'/';
                let is_void = matches!(
                    name.as_str(),
                    "area"
                        | "base"
                        | "br"
                        | "col"
                        | "embed"
                        | "hr"
                        | "img"
                        | "input"
                        | "link"
                        | "meta"
                        | "param"
                        | "source"
                        | "track"
                        | "wbr"
                );
                if matches!(name.as_str(), "script" | "style" | "textarea" | "title")
                    && !self_closing
                {
                    i = html_find_raw_text_end(bytes, tag_end, &name);
                    continue;
                }
                if !is_void && !self_closing {
                    stack.push(name);
                    if html_context_allows_inline(stack.last().map(String::as_str)) {
                        points.push(tag_end);
                    }
                }
                i = tag_end;
                continue;
            }
            if html_context_allows_inline(stack.last().map(String::as_str)) {
                points.push(i);
            }
            i += 1;
            continue;
        }

        let text_start = i;
        while i < bytes.len() && bytes[i] != b'<' {
            i += 1;
        }
        if html_context_allows_inline(stack.last().map(String::as_str)) {
            points.push(text_start);
            points.push(i);
            let mut in_entity = false;
            for (rel, ch) in template[text_start..i].char_indices() {
                if in_entity {
                    if ch == ';' {
                        in_entity = false;
                    }
                    continue;
                }
                if ch == '&' {
                    in_entity = true;
                    continue;
                }
                let is_boundary = ch.is_whitespace()
                    || matches!(
                        ch,
                        ',' | '.'
                            | ':'
                            | ';'
                            | '!'
                            | '?'
                            | ')'
                            | ']'
                            | '}'
                            | '、'
                            | '，'
                            | '。'
                            | '；'
                            | '：'
                            | '！'
                            | '？'
                    );
                if is_boundary {
                    points.push(text_start + rel + ch.len_utf8());
                }
            }
        }
    }

    points.sort_unstable();
    points.dedup();
    points
}

/// 将颜色字节编码为随机大小写风格的十六进制字符串（不带 `#`）。
fn html_encode_color(bytes: &[u8]) -> String {
    let mode = random_range(0..3u8); // 0: lower, 1: upper, 2: mixed
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        for nibble in [byte >> 4, byte & 0x0F] {
            let ch = if nibble < 10 {
                b'0' + nibble
            } else if mode == 1 || (mode == 2 && random::<bool>()) {
                b'A' + (nibble - 10)
            } else {
                b'a' + (nibble - 10)
            };
            out.push(ch as char);
        }
    }
    out
}

/// 生成一个带索引标记（位于 style 前）的随机隐藏元素，其背景色承载一个 8 位 hex 颜色。
fn html_make_hidden_tag(index: u32, color: &str) -> String {
    let tag = HTML_TAG_NAMES[random_range(0..HTML_TAG_NAMES.len())];
    let style_tpl = HTML_HIDE_STYLES[random_range(0..HTML_HIDE_STYLES.len())];
    let color_css = format!("#{color}");
    let style = style_tpl.replace("{c}", &color_css);
    let quote = if random::<bool>() { '"' } else { '\'' };
    let extra = match random_range(0..4u8) {
        0 => String::new(),
        1 => " hidden".to_string(),
        2 => " aria-hidden=\"true\"".to_string(),
        _ => format!(" data-v=\"{}\"", random::<u16>()),
    };
    if random::<bool>() {
        format!("<{tag} {HTML_INDEX_MARKER}{index}\"{extra} style={quote}{style}{quote}></{tag}>")
    } else {
        format!("<{tag} {HTML_INDEX_MARKER}{index}\" style={quote}{style}{quote}{extra}></{tag}>")
    }
}

/// 为密文生成带顺序索引的隐藏标签集合（每个标签 4 字节 / 8 位 hex 颜色）。
fn html_payload_tags(data: &[u8]) -> Vec<String> {
    let mut tags = Vec::with_capacity(data.len().div_ceil(4));
    for (idx, chunk) in data.chunks(4).enumerate() {
        let mut buf = [0u8; 4];
        fill_bytes(&mut buf);
        buf[..chunk.len()].copy_from_slice(chunk);
        let color = html_encode_color(&buf);
        tags.push(html_make_hidden_tag(idx as u32, &color));
    }
    tags
}

/// 生成 0~2 个纯诱饵隐藏标签，索引超出容器范围因此会被运行期解码器忽略。
fn html_decoy_tags() -> Vec<String> {
    let count = random_range(0..=2u8);
    let mut tags = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let mut buf = [0u8; 4];
        fill_bytes(&mut buf);
        let color = html_encode_color(&buf);
        let idx = HTML_DECOY_INDEX_MIN + (random::<u16>() as u32 % 9000);
        tags.push(html_make_hidden_tag(idx, &color));
    }
    tags
}

/// 生成完整 HTML 载体文本：把载荷与诱饵标签随机洗牌并均匀分散插入模板合法位置。
pub(crate) fn html_stego_document(data: &[u8]) -> String {
    let template = match choose(&HTML_TEMPLATES) {
        Some(&tpl) => tpl,
        None => HTML_FALLBACK_TEMPLATE,
    };
    let mut points = html_collect_insertion_points(template);
    if points.is_empty() {
        let pos = match template.rfind("</body>") {
            Some(pos) => pos,
            None => template.len(),
        };
        points.push(pos);
    }

    let mut tags = html_payload_tags(data);
    tags.extend(html_decoy_tags());
    shuffle(&mut tags);

    let mut placements: Vec<Vec<String>> = vec![Vec::new(); points.len()];
    let mut point_order: Vec<usize> = (0..points.len()).collect();
    shuffle(&mut point_order);
    let mut cursor = 0usize;
    for tag in tags {
        if cursor == point_order.len() {
            shuffle(&mut point_order);
            cursor = 0;
        }
        let slot = point_order[cursor];
        placements[slot].push(tag);
        cursor += 1;
    }

    let mut out = String::with_capacity(template.len() + data.len() * 32);
    let mut last = 0usize;
    for (slot, pos) in points.iter().enumerate() {
        out.push_str(&template[last..*pos]);
        for tag in &placements[slot] {
            out.push_str(tag);
        }
        last = *pos;
    }
    out.push_str(&template[last..]);
    out
}

/// HTML 隐藏标签背景色隐写存储策略。
///
/// 将密文按 4 字节分组编码为 8 位 CSS 十六进制背景色，每个隐藏标签带
/// `data-idx` 索引标记并随机嵌入模板的合法内联位置（标签顺序也随机打乱）；
/// 运行期扫描 `data-idx` 标记标签，按索引直接写回预置零容器的对应偏移。
fn html_stego_ast(ident: &Ident2, family: &TokenStream2, data: &[u8]) -> TokenStream2 {
    let size = data.len();
    let html = html_stego_document(data);
    let enc_literal = Literal2::string(&html);
    let const_name = format_ident!("__STATIC_HTML_{}", random::<u32>());

    quote! {
        static #const_name: &str = #enc_literal;
        let mut #ident = unsafe { #family::<#size>::new_zeroed(#size).unwrap_unchecked() };
        ::obfstr2::__runtime_utils::decode_html_stego(
            #ident.as_mut_byte_slice(),
            #const_name.as_bytes(),
        );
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
            latency: 2,
        },
        int_array_storage!(U64, u64, u64_suffixed, 8, decode_u64_words),
        int_array_storage!(U128, u128, u128_suffixed, 16, decode_u128_words),
        // E2612181 空白字符隐写：每个密文字节展开为 8 个 \0/\n 符号，随机夹入伪特征字符串（熵稀释专用）
        Storage {
            name: "e2612181",
            ast: |ident, family, data| {
                let size = data.len();

                let (text, table) = e2612181_storage_text(data);

                let encoded_literal = Literal2::string(&text);
                let table_literal = Literal2::byte_string(&table);
                let const_name = format_ident!("__STATIC_HB2_{}", random::<u32>());

                quote! {
                    static #const_name: &str = #encoded_literal;
                    let mut #ident = unsafe { #family::<#size>::new_zeroed(#size).unwrap_unchecked() };
                    let (_, _hb2_written) = ::obfstr2::encoding::e2612181::e2612181_decode(
                        ::core::hint::black_box(#const_name.as_bytes()),
                        #ident.as_mut_byte_slice(),
                        #table_literal,
                    );
                    ::core::hint::black_box(_hb2_written);
                }
            },
            support: |size| (8..=8192).contains(&size),
            latency: 51,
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
            latency: 33,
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
            latency: 29,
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
            latency: 30,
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
                    ::obfstr2::__runtime_utils::decode_pem(
                        #ident.as_mut_byte_slice(),
                        #const_name.as_bytes(),
                    );
                }
            },
            support: |size| (128..=8192).contains(&size),
            latency: 20,
        },
        // 立即数函数存储：密文拆分为 u8~u64 立即数函数，仅以指令立即数形式存在于 .text
        Storage {
            name: "text_imm",
            ast: text_imm_ast,
            support: |size| (1..=TEXT_IMM_MAX_BYTES).contains(&size),
            latency: 59,
        },
        // HTML 隐藏标签背景色隐写：密文编码为 6/8 位 CSS 十六进制颜色嵌入手写 HTML 模板
        Storage {
            name: "html",
            ast: html_stego_ast,
            support: |size| (8..=HTML_STEG_MAX_BYTES).contains(&size),
            latency: 72,
        },
    ]
});
