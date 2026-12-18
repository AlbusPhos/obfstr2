# obfstr2
> **Polymorphic compile-time string/wide-str/wide-cstr/bytes/int/float/cstr/file obfuscation**

[![Crates.io](https://img.shields.io/crates/v/obfstr2?logo=rust)](https://crates.io/crates/obfstr2)
[![Docs.rs](https://img.shields.io/docsrs/obfstr2?logo=docs.rs)](https://docs.rs/obfstr2)
[![CI](https://img.shields.io/github/actions/workflow/status/AlbusPhos/obfstr2/ci.yml?logo=github&label=CI)](https://github.com/AlbusPhos/obfstr2/actions)
[![MSRV](https://img.shields.io/crates/msrv/obfstr2?logo=rust&label=MSRV)](https://crates.io/crates/obfstr2)
[![Downloads](https://img.shields.io/crates/d/obfstr2?color=blue)](https://crates.io/crates/obfstr2)
[![License](https://img.shields.io/crates/l/obfstr2)](https://mozilla.org/MPL/2.0/)

**Language:** English | [简体中文](README.md)

A drop-in, single-macro compile-time polymorphic security obfuscation framework for Rust. Literal inputs in, secure expressions out—all encryption and control-flow mutations are performed at compile time. Every build generates distinct binary signatures and ciphertext forms, thoroughly defeating static signature scanning, Mandiant `FLOSS`, and Rust-specific deobfuscators (such as [`rust-deobf`](https://github.com/VAHPEM/rust-deobf)).

Comprehensive support for **strings, C-strings, UTF-16 wide strings, byte arrays, u32 / u64 / u128 fixed-width arrays, external files, integers, floats, and formatted strings**. Supports dereferencing directly to raw values or storing in managed containers; all containers automatically perform volatile memory zeroing on `Drop` to prevent sensitive plaintext from lingering on the stack or heap.

## Table of Contents
- [Quick Start](#quick-start)
- [Key Highlights & Adversarial Validation](#key-highlights--adversarial-validation)
- [Use Cases & Design Boundaries](#use-cases--design-boundaries)
- [Macro Overview](#macro-overview)
- [Feature Flags](#feature-flags)
- [Benchmarks](#benchmarks)
- [Security & Safety](#security--safety)
- [Contributing & Development](#contributing--development)
- [License](#license)

## Quick Start
```toml
[dependencies]
obfstr2 = "0.8"
```

All obfuscation macros use numeric suffixes to indicate strength tiers: `1` (low latency), `2` (recommended balanced), and `3` (high-strength anti-reverse-engineering); custom [`*_user!`](#custom-tier-_user) and dynamic-key [`*_key!`](#dynamic-key-tier-_key) tiers are also available.

```rust
use obfstr2::{b2, cs2, cw2, f2, fl2, i2, s2, s_fmt2, w1};

fn main() {
    // String: returns an owned secure container, automatically zeroed on Drop
    let hello = s2!("hello");
    print!("{hello}");

    // C-String: dereferences to &CStr; as_ptr() can be passed directly to FFI syscalls
    let sh = cs2!(c"/bin/sh");
    assert_eq!(&*sh, c"/bin/sh");

    // Wide C-String: UTF-16 code units + trailing 0u16; as_ptr() works directly as Win32 PCWSTR
    let w = cw2!("kernel32.dll");
    assert_eq!(w[w.len() - 1], 0);

    // Wide String: pure UTF-16 code units without trailing NUL; allows interior NULs
    let ws = w1!("a\0b");
    assert_eq!(&*ws, &[0x61u16, 0, 0x62][..]);

    // Byte strings & byte arrays: dereferences to &[u8]
    let b = b2!(b"abc");
    let c = b2!([0x61, 98, 99]);
    assert_eq!(&*b, &*c);

    // Scalar integers & floats: evaluates directly to native primitive values for arithmetic
    let x = i2!(42u32);
    assert_eq!(x + 1, 43u32);
    let y = fl2!(3.15);
    assert_eq!(y.to_bits(), 3.15f64.to_bits());

    // External file: path relative to the current crate's CARGO_MANIFEST_DIR, read & obfuscated at compile time
    let asset = f2!("assets/fixture.bin");

    // Formatted string: obfuscates each literal segment individually before passing to format!, returns String
    let name = "world";
    let greeting = s_fmt2!("hello, {}!", name);
    print!("{greeting}");
}
```
For more practical examples, see [`examples/showcase.rs`](examples/showcase.rs) (run `cargo run --example showcase`).

---

## Key Highlights & Adversarial Validation

Engineered for white-box threat models, `obfstr2` implements a compile-time polymorphic pipeline tailored to defeat dedicated deobfuscators, decompilers (IDA / Ghidra F5), and SMT/symbolic execution engines (angr / Z3). In `showcase` validation, it achieved **0 extracted** against `strings`, `FLOSS`, and `rust-deobf` (where tools like `litcrypt`, `obfstr`, `cryptify`, and `muddy` were completely broken); regression coverage lives in [`tests/rust_deobf.rs`](tests/rust_deobf.rs) and [`tests/angr.rs`](tests/angr.rs). Primitives, control-flow transforms, and steganographic storage strategies are decoupled so algorithms and data signatures can be rotated continuously, preventing rule-based extraction of fixed patterns. Every build reshuffles expansion forms and ciphertext layouts, leaving no stable signature for baseline tools or fingerprinting rules.

- **Anti-Analysis Primitives**: Employs 16 polymorphic cryptographic primitives—including proprietary AAC2612181/AAC2612182 (formerly MSE/MSE2) with dynamic S/P-box generation and key derivation, SPN, Fisher-Yates positional diffusion, and IEEE-754 floating-point algebraic expansions. Primitives are stratified by runtime latency and security score, then randomly composed until the combined security threshold is reached, stripping standard crypto magic numbers and raising F5 cognitive load while inducing SMT path explosions.
- **Key Ratchet & Avalanche Coupling**: Uses a $\pmod{2^{64}}$ multiplicative-inverse ratchet alongside a cross-chunk `ghost_state`, deriving each layer's key from the previous tail byte and global state so every chunk stores only one root key. Skipping chunks, memory patching, or isolated function emulation triggers a total key avalanche and self-erasure.
- **Control-Flow & Integrity Guards**: Combines super-linear chunking, PKCS#7 pre-padding for short chunks, and high-fidelity decoy chunks encrypted through the exact same pipeline as real chunks, protected by MBA and number-theoretic opaque predicates (`fast` / `medium` / `heavy` / `mix` levels). Integrity checks bind to buffer addresses and ghost states; tampering or state mismatch deterministically triggers `wipe_data()` self-scrubbing.
- **Call-Graph Shattering & Fast Compilation**: Breaks static call graphs (Xrefs) via adaptive outlining, vtable dynamic-dispatch trampolines, `#[cold]` section splitting, anti-IPO pointer escapes, and rogue-byte inline assembly for x86 / x86_64 / aarch64. A 2–6-way multi-level folding call tree bounds per-function child nodes and eliminates LLVM $O(V^2)$ register-allocation bottlenecks to compile MB-scale assets in near-linear time.
- **Steganographic Storage & Volatile Lifecycle**: Camouflages payloads and keys as byte streams, integer arrays, MAC addresses, UUIDs, IPv6 addresses, PEM certificates, E2612181 whitespace steganography (formerly HB2), or hidden HTML tags with hex background colors, or splits them into `.text` instruction-immediate functions (`text_imm`). All containers and intermediate buffers execute strict volatile zeroing on `Drop`.

---

## Use Cases & Design Boundaries

| ✅ Recommended Use Cases                                                                                                                                                                                                                                                                                                                                                                                                                            | ❌ Non-Goals & Design Trade-offs                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
|:----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|:-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| • **Core IP & Asset Protection**: Commercial DRM, license verification constants, embedded public keys / API keys<br>• **Anti-Cheat & Security SDKs**: Hiding sensitive syscalls and module names (e.g., `ntdll.dll`)<br>• **Bare-Metal & Embedded Firmware**: Hiding hardcoded credentials and protocol magic numbers in `no_std` environments<br>• **Large Asset Embedding**: Obfuscating MB-scale binary firmware/assets with fast compile times | • **Reproducible Builds**: The polymorphic engine generates different binary signatures on every build; artifact hashes are non-deterministic<br>• **Extremely Size-Constrained & High-Frequency Hot Paths**: Cascaded decryption and junk chunks introduce necessary code size and runtime overhead (use `LazyLock` or Tier `1` on hot paths)<br>• **Transport & Persistent Storage Encryption**: White-box obfuscation raises reverse-engineering costs; it does not replace standard cryptography for network transport or disk storage |

---

## Macro Overview
All macros are available in three strength tiers: `1` (low latency), `2` (balanced), and `3` (high strength). **All container types (`Stack*` / `Heap*`) automatically perform volatile zeroing on `Drop`; scalar types (`i*` / `fl*`) evaluate directly to raw primitive values:**

| Macro Family                 | Example Literal Input                                       | Return Type (`Deref` Target)                                              | Characteristics & Constraints                                                                                                                 |
|:-----------------------------|:------------------------------------------------------------|:--------------------------------------------------------------------------|:----------------------------------------------------------------------------------------------------------------------------------------------|
| `s1!` ~ `s3!`                | `"hello"`                                                   | `StackStr<N>` / `HeapStr<N>` (`Deref<Target = str>`)                      | UTF-8 string container.                                                                                                                       |
| `b1!` ~ `b3!`                | `b"abc"` or `[0x41, 66]`                                    | `StackBytes<N>` / `HeapBytes<N>` (`Deref<Target = [u8]>`)                 | Array elements must be in `0..=255`.                                                                                                          |
| `d1!` ~ `d3!`                | `[0xDEAD_BEEF, 1u32]`                                       | `StackU32<N>` / `HeapU32<N>` (`Deref<Target = [u32]>`)                    | `u32` integer/char/byte literal array or string code points; little-endian, `N` is element count.                                             |
| `q1!` ~ `q3!`                | `[0x0123_4567_89AB_CDEF, 1u64]`                             | `StackU64<N>` / `HeapU64<N>` (`Deref<Target = [u64]>`)                    | `u64` integer/char/byte literal array or string code points; little-endian, `N` is element count.                                             |
| `dq1!` ~ `dq3!`              | `[0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF, 1u128]`        | `StackBuffer<u128, N>` / `HeapBuffer<u128, N>` (`Deref<Target = [u128]>`) | `u128` integer/char/byte literal array or string code points; little-endian, `N` is element count.                                            |
| `cs1!` ~ `cs3!`              | `c"..."` / `"..."` / `b"..."`                               | `StackCStr<N>` / `HeapCStr<N>` (`Deref<Target = CStr>`)                   | Automatically appends trailing `\0`, zero-copy runtime restoration; use `b"..."` for non-UTF-8; **interior NULs are strictly forbidden**.     |
| `w1!` ~ `w3!`                | `"a\0b"`                                                    | `StackU16<N>` / `HeapU16<N>` (`Deref<Target = [u16]>`)                    | Compile-time UTF-16 conversion; **does not** append trailing NUL, **allows** interior NULs (suited for length-prefixed APIs).                 |
| `cw1!` ~ `cw3!`              | `"kernel32.dll"`                                            | `StackU16<N>` / `HeapU16<N>` (`Deref<Target = [u16]>`)                    | Compile-time UTF-16 conversion with **automatic trailing `0u16`**; **interior NULs forbidden**; `as_ptr()` passes directly to Win32 `PCWSTR`. |
| `f1!` ~ `f3!`                | `"assets/data.bin"`                                         | `StackBytes<N>` / `HeapBytes<N>` (`Deref<Target = [u8]>`)                 | Path is relative to the compiled crate's `CARGO_MANIFEST_DIR`.                                                                                |
| `i1!` ~ `i3!`                | `42u32` / `-1` / `0xFFu16`                                  | Native integer primitive (`u8`~`i128` / `usize`)                          | Un-suffixed literals default to `i32`; `usize`/`isize` are encoded with 64-bit semantics.                                                     |
| `fl1!` ~ `fl3!`              | `3.15f32` / `-1.0` / `1e10`                                 | Native float primitive (`f32` / `f64`)                                    | Un-suffixed literals default to `f64`; rejects `inf`/`NaN`; preserves `-0.0` sign bit (use `to_bits()` for assertions).                       |
| `s_fmt1!` ~ `s_fmt3!`        | `"hi, {}!", name`                                           | `alloc::string::String`                                                   | Obfuscates only static literal segments in the format string, then invokes `format!`; requires `alloc` feature.                               |
| `*_user!` (All families)     | `{ max_latency: 50, ... }, payload`                         | Same as corresponding family macro                                        | Custom tier: overrides parameters field-by-field using the balanced tier (`2`) as base.                                                       |
| `*_key!` (All families)      | `{ build_key, run_key }, payload`                           | Same as corresponding family macro                                        | Dynamic key tier: encrypts with `build_key` at compile time, decrypts with `run_key` at runtime.                                              |
| `*_key_user!` (All families) | `{ build_key, run_key }, { max_latency: 50, ... }, payload` | Same as corresponding family macro                                        | Configures both dynamic keys and custom tier parameters simultaneously.                                                                       |

> **Unified Sequence Input Expansion:** The `s` / `b` / `cs` / `w` / `cw` / `d` / `q` / `dq` families share a unified sequence parser supporting `"..."` / `c"..."` / `b"..."` / `[...]` / `[val; count]` / `concat!(...)`.
>
> **Stack/Heap Routing & Type Inference Note:**
> When `alloc` is enabled (default), payloads $\le 16\text{B}$ are always routed to the stack, payloads reaching the budget ceiling (main container `STACK_BUDGET` / intermediate chunk container `STACK_BUDGET / 2`) are always routed to the heap, and sizes in between are routed probabilistically based on tier preference. You can force **main container** routing via features `force_heap` / `force_stack` or the `force_heap` config option (precedence: `*_user!` config > Cargo feature > default heuristic; intermediate chunk containers always follow budget and heuristics). A compile-time error is emitted if the main container or single-chunk peak exceeds the stack budget when heap allocation is unavailable. Because **the concrete return type (`Stack*` or `Heap*`) may vary dynamically across builds**, always rely on type inference (`let val = s2!("...");`) rather than hardcoding type annotations.

### Custom Tier `*_user!`
The first argument is a configuration block `{ key: val, ... }` (accepting `:` or `=`), overriding fields on top of the **balanced tier (`2`) base**. Encryption layer selection follows a complementary probability accumulation model, randomly sampling and stacking layers until the combined security meets the threshold:
$$\text{Security} _ {\text{combined}} = 1 - \prod _ {i=1}^{k} \left(1 - \frac{\text{Security} _ i}{100}\right) \ge \text{min\\_security}$$

```rust
use obfstr2::{cs_user, s_user};

fn main() {
    let greeting = s_user!(
        {
            prefer_stack: true,      // Stack bias in heap/stack coin flip
            max_latency: 60,         // Per-layer latency cap (>= 2)
            min_security: 75,        // Combined security floor (<= 99)
            junk_pct: 12,            // Junk chunk injection probability (0..=100)
            pad_short: true,         // Force PKCS7 pre-padding on short chunks (< 16B)
        },
        "custom-tier",
    );
    assert_eq!(&*greeting, "custom-tier");
    assert_eq!(&*s_user!({}, "hello"), "hello"); // Empty config block is equivalent to s2!
    assert_eq!(cs_user!({ max_latency: 40 }, c"/bin/sh").to_str().ok(), Some("/bin/sh"));
}
```

| Config Key                  | Value Type                     | Preset Tier Defaults (`1` / **`2` Base** / `3`) | Description                                                                                                                        |
|:----------------------------|:-------------------------------|:-----------------------------------------------:|:-----------------------------------------------------------------------------------------------------------------------------------|
| `prefer_stack`              | `bool`                         |         `true` / **`false`** / `false`          | Stack preference in heap/stack coin flip (`true` = 76% stack, `false` = 40% stack)                                                 |
| `force_heap`                | `bool` / `Some(bool)` / `None` |          `None` / **`None`** / `None`           | Main container forced routing: `true` forces heap (requires `alloc`), `false` forces stack, `None` inherits features/heuristics    |
| `max_latency`               | `u8` (≥ 2)                     |             `36` / **`80`** / `100`             | Latency cap for single-layer encryption primitives and storage strategies                                                          |
| `min_security`              | `u8` (≤ 99)                    |             `30` / **`63`** / `93`              | Combined security floor (multiplicative accumulation, stops once reached)                                                          |
| `security_factor`           | `f64` (> 0.0 finite)           |            `1.0` / **`1.0`** / `1.0`            | Per-layer security scaling factor: `< 1.0` discounts per-layer contribution (stacks more layers), `> 1.0` amplifies (fewer layers) |
| `wrap_pct`                  | `0..=100`                      |             `30` / **`60`** / `85`              | Base probability of non-inline outlining per layer and per chunk (grows exponentially with consecutive inlines)                    |
| `junk_pct`                  | `0..=100`                      |              `8` / **`18`** / `35`              | Probability of injecting companion high-fidelity junk chunks                                                                       |
| `cold_pct`                  | `0..=100`                      |             `10` / **`20`** / `50`              | Probability of attaching `#[cold]` (cold/hot section splitting) to outlined functions                                              |
| `pad_short`                 | `bool`                         |          `false` / **`true`** / `true`          | Force prepended `pkcs7_16` pre-padding on short chunks (`< 16B`, excluded from layer count & security budget)                      |
| `opaque_level`              | `fast` / `medium` / `heavy` / `mix` |         `fast` / **`fast`** / `fast`         | Opaque predicate tier used by integrity checks; `mix` weights fast:medium:heavy = 4:2:1 (`heavy` ≈ 1.2–4.5 µs/chunk)               |
| `anti_disasm_pct`           | `0..=100`                      |             `45` / **`60`** / `80`              | Anti-disassembly rogue-byte injection probability (requires `anti-disassembly` feature)                                            |
| `anti_disasm_count_range`   | `lo..=hi` (`u8`)               |         `1..=1` / **`1..=2`** / `2..=3`         | Random range for number of anti-disassembly blocks injected per site                                                               |
| `anti_disasm_garbage_range` | `lo..=hi` (`u8`)               |        `1..=5` / **`4..=10`** / `8..=15`        | Base random range for anti-disassembly garbage byte count                                                                          |

### Dynamic Key Tier `*_key!`
Decouples the compile-time encryption key from the runtime decryption key so that the full key never resides in the binary artifact:

```rust ,no_run
use obfstr2::s_key;

fn main() {
    // Fetch the decryption key from a remote server or environment variable at runtime
    let key = std::env::var("OBFSTR2_TEST_KEY").expect("Please set OBFSTR2_TEST_KEY");
    let s = s_key!(
        { build_key: env!("OBFSTR2_TEST_KEY"), run_key: key.as_bytes() },
        "hello",
    );
    assert_eq!(&*s, "hello");
}
```
- `build_key` accepts `"..."`, `b"..."`, `[0x12, ...]`, and `env!("VAR")` (automatically registering Cargo environment variable dependencies) and is never written into the binary;
- `run_key` must be a runtime `&[u8]` expression (constant forms such as literals, `as_bytes()`, or `env!` are rejected at compile time); if the runtime key mismatches `build_key`, decryption yields garbled output or triggers integrity self-scrubbing (poisoning emulation and symbolic execution states).

### Lightweight Helper Primitives
Lightweight utilities re-exported from `lib-unknown` (performing simple XOR masking and `black_box` restoration, suited for **non-sensitive constants** or hot-path caching with `LazyLock`):

| Primitive                          | Description                                                                                                                     |
|:-----------------------------------|:--------------------------------------------------------------------------------------------------------------------------------|
| `const_random!`                    | Compile-time pseudo-random integer supporting `()` (`u64`), `(Type)`, and `(Type, "salt")`; usable in `const`/`static` contexts |
| `hide_array!` / `hide_array_lazy!` | Compile-time XOR-masked array hiding (restored on evaluation / restored on first access via `LazyLock`)                         |
| `lazy::LazyLock` / `OnceLock`      | `no_std`-compatible lazy initialization containers                                                                              |
| `opaque`                           | Opaque predicate tokens, `mask` / `verify` token validation, and `cfg_if!` / `cfg_match!` anti-optimization dispatch             |

```rust
use obfstr2::{const_random, hide_array, hide_array_lazy, s_user, lazy::LazyLock, types::str::StackStr};

const SALT: u64 = const_random!(u64, "demo");
static TABLE: LazyLock<[u32; 4]> = hide_array_lazy!(u32, [1, 2, 3, 4]);
// Hot-path caching example: pin to StackStr via force_heap: false for storage in static LazyLock
static HOT_STR: LazyLock<StackStr<16>> = LazyLock::new(|| s_user!({ force_heap: false }, "hot_path_secret!"));

fn main() {
    assert_eq!(&**HOT_STR, "hot_path_secret!");
    assert_eq!(hide_array!(u8, [1, 2, 3]), [1, 2, 3]);
    assert_eq!(TABLE[0], 1);
    let _ = SALT;
}
```

---

## Feature Flags

| Feature                   | Default | Description                                                                                                                                         |
|:--------------------------|:-------:|:----------------------------------------------------------------------------------------------------------------------------------------------------|
| `default`                 |   ✅    | Enables `alloc` and `anti-disassembly` by default.                                                                                                  |
| `alloc`                   |   ✅    | Enables heap containers (`Heap*`) and `s_fmt*!` macros (supports `no_std + alloc`). When disabled, all tiers always use `Stack*`.                   |
| `anti-disassembly`        |   ✅    | Enables `x86` / `x86_64` / `aarch64` anti-disassembly inline assembly injection and Red-Zone protection.                                             |
| `force_heap`              |   ❌    | Forces the main container of all container macros onto the heap (implicitly enables `alloc`); mutually exclusive with `force_stack`.                |
| `force_stack`             |   ❌    | Forces the main container of all container macros onto the stack (compile error if exceeding `STACK_BUDGET`); mutually exclusive with `force_heap`. |
| `budget-1k` ~ `budget-8m` |   ❌    | Stack budget ceiling control: `1k`, `4k` (default), `16k`, `64k`, `256k`, `512k`, `1m`, `4m`, `8m` (takes the maximum if multiple are selected).    |

> **Pure-Stack Bare-Metal Mode (no `alloc`, no inline asm):** `obfstr2 = { version = "0.8", default-features = false }`
>
> *Note: `force_heap` and `force_stack` are mutually exclusive; do not run tests with `--all-features` directly (see [Contributing & Development](#contributing--development)).*

---

## Benchmarks
- **Small Payloads (8 B ~ 1 KB)**: `b1!` incurs only ~14 µs runtime overhead at 8B and ~200 µs at 1KB, making it ideal for hot paths when paired with `LazyLock`; `b2!` and `b3!` scale runtime and compile time proportionally with anti-analysis strength.
- **Large Payloads (256 KB ~ 10 MB)**: Control-flow overhead is rapidly amortized via super-linear chunking as payload size grows. `obfstr2` **comprehensively outperforms traditional `const`-eval schemes in compile speed, binary size, and macro expansion volume**—at 10 MB, build times for `b1!` / `b2!` / `b3!` are just **1/22, 1/13, and 1/6** of `CasualX obfbytes!` (247.53s), while binary size overhead converges to **16% ~ 49%** (far below the latter's 96%).

|      Payload | Case               | Deobfuscation Time / Op | Cached Build Time | Binary Size (Unstripped) | Macro Expand Chars |
|-------------:|:-------------------|------------------------:|------------------:|-------------------------:|-------------------:|
| **8 B** | 明文基线              |              — |          187.87 ms |              475.7 KB |               698 |
|          〃 | CasualX obfbytes! |        1.78 µs |     217.94 ms(16%) |          476.3 KB(0%) |        3192(357%) |
|          〃 | obfstr2 b1!       |       13.90 µs |     328.68 ms(75%) |         527.9 KB(11%) |      59949(8489%) |
|          〃 | obfstr2 b2!       |       69.16 µs |    479.94 ms(155%) |         556.0 KB(17%) |    132001(18811%) |
|          〃 | obfstr2 b3!       |      187.61 µs |    765.99 ms(308%) |         648.5 KB(36%) |    181542(25909%) |
| **32 B** | 明文基线              |              — |          197.72 ms |              475.7 KB |               723 |
|          〃 | CasualX obfbytes! |        0.00 µs |      208.19 ms(5%) |          476.6 KB(0%) |        3524(387%) |
|          〃 | obfstr2 b1!       |        4.14 µs |     379.44 ms(92%) |         539.2 KB(13%) |    114134(15686%) |
|          〃 | obfstr2 b2!       |       67.19 µs |    500.52 ms(153%) |         579.8 KB(22%) |    147437(20292%) |
|          〃 | obfstr2 b3!       |      264.34 µs |    899.89 ms(355%) |         688.0 KB(45%) |    306195(42251%) |
| **256 B** | 明文基线              |              — |          197.79 ms |              475.7 KB |               948 |
|          〃 | CasualX obfbytes! |        0.25 µs |     217.71 ms(10%) |          477.9 KB(0%) |        4644(390%) |
|          〃 | obfstr2 b1!       |       49.92 µs |    621.18 ms(214%) |         565.9 KB(19%) |    160558(16836%) |
|          〃 | obfstr2 b2!       |      227.77 µs |       1.01 s(408%) |         629.0 KB(32%) |    292685(30774%) |
|          〃 | obfstr2 b3!       |      803.36 µs |      2.32 s(1073%) |         819.9 KB(72%) |    766265(80730%) |
| **1.0 KB** | 明文基线              |              — |          259.23 ms |              475.7 KB |              1717 |
|          〃 | CasualX obfbytes! |        0.00 µs |     238.15 ms(-8%) |          478.7 KB(1%) |        8484(394%) |
|          〃 | obfstr2 b1!       |      204.72 µs |    925.62 ms(257%) |         588.9 KB(24%) |    255961(14807%) |
|          〃 | obfstr2 b2!       |      421.94 µs |       1.58 s(508%) |         684.9 KB(44%) |    439551(25500%) |
|          〃 | obfstr2 b3!       |        1.03 ms |       2.79 s(977%) |         912.6 KB(92%) |    892318(51870%) |
| **256.0 KB** | 明文基线              |              — |          197.71 ms |              731.8 KB |            262838 |
|          〃 | CasualX obfbytes! |        1.35 µs |      5.44 s(2654%) |         988.8 KB(35%) |     1314083(400%) |
|          〃 | obfstr2 b1!       |       38.55 ms |      2.86 s(1347%) |          1.08 MB(51%) |     1661415(532%) |
|          〃 | obfstr2 b2!       |       47.42 ms |      5.26 s(2563%) |         1.44 MB(101%) |     2335821(789%) |
|          〃 | obfstr2 b3!       |      145.83 ms |     10.83 s(5376%) |         2.44 MB(242%) |    3858936(1368%) |
| **1.00 MB** | 明文基线              |              — |          218.28 ms |               1.46 MB |           1049271 |
|          〃 | CasualX obfbytes! |      814.79 µs |    23.20 s(10528%) |          2.47 MB(68%) |     5246243(400%) |
|          〃 | obfstr2 b1!       |      146.27 ms |      6.01 s(2651%) |          2.03 MB(39%) |     4334540(313%) |
|          〃 | obfstr2 b2!       |      266.18 ms |      6.89 s(3059%) |          2.40 MB(64%) |     5688477(442%) |
|          〃 | obfstr2 b3!       |      597.92 ms |     16.03 s(7242%) |         3.64 MB(148%) |     8371424(698%) |
| **10.00 MB** | 明文基线              |              — |          590.95 ms |              10.46 MB |          10486455 |
|          〃 | CasualX obfbytes! |        9.26 ms |   247.53 s(41787%) |         20.47 MB(96%) |    52432162(400%) |
|          〃 | obfstr2 b1!       |         1.36 s |     11.14 s(1785%) |         12.14 MB(16%) |    32493861(210%) |
|          〃 | obfstr2 b2!       |         2.85 s |     18.71 s(3067%) |         13.12 MB(25%) |    33928040(224%) |
|          〃 | obfstr2 b3!       |         5.30 s |     40.14 s(6692%) |         15.58 MB(49%) |    45817834(337%) |

<details>
<summary>Click to view benchmark parameters & reproduction instructions</summary>

Data is generated from `tests/perf.rs` and can be reproduced via `cargo test --test perf -- --ignored --nocapture` (single polymorphic builds exhibit slight variance; numbers are for order-of-magnitude reference).
- **Test Parameters**: Covers 7 payload tiers from `8 B` to `10.00 MB` under `profile = release`; decrypted return values and checksums are passed through `black_box` to prevent loop-invariant code motion and dead-code elimination, taking the median across repeated runs.
- **Deobfuscation Time / Op**: `(total row time - plaintext baseline time) / iterations`, canceling out process startup and outer-loop fixed overhead.
- **Cached Build Time**: Incremental compile time triggered by rewriting only the target source file with a shared warmed-up dependency cache.
</details>

---

## Security & Safety
> **Disclaimer**: This project is intended strictly for legitimate and compliant use cases such as commercial software IP protection, anti-reverse-engineering research, and firmware security hardening. Use in malware development or unauthorized penetration testing is strictly prohibited.

- **Platform Support**: Pure Rust implementation supporting mainstream desktop OSes and `no_std` bare-metal environments (verified on `x86_64-unknown-none`; Wasm is theoretically supported but not currently in CI).
- **Unsafe Boundaries**: Procedural macros validate all length and alignment invariants at compile time; runtime `unsafe` is restricted to `unwrap_unchecked` at verified sites to eliminate redundant branches, alongside volatile memory overwrites inside container `Drop` implementations.
- **Vulnerability Disclosure**: If you discover a security issue, please report it privately via [GitHub Private Vulnerability Reporting](https://github.com/AlbusPhos/obfstr2/security/advisories/new) or email `owo.zzz@proton.me`. **Do not** open a public Issue.

---

## Contributing & Development
Issues and Pull Requests are welcome! Adding a new obfuscation primitive or storage strategy only requires appending an entry to the static registries in `obfstr2-macros/src/crypto.rs` or `storage.rs`, without touching the core orchestration pipeline.

<details>
<summary>Click to expand local test matrix & PR checklist</summary>

**Standard Test & Calibration Suite:**
```bash
# Dynamic-key tier tests require OBFSTR2_TEST_KEY: build_key is read at compile time,
# and run_key is read at runtime; both must match.
export OBFSTR2_TEST_KEY='obfstr2-test-key-0123456789abcdef'

# Core functionality, compile-fail rejections & bare-metal no_std verification (requires x86_64-unknown-none target)
cargo test --test smoke --test s_fmt --test compile_fail --test nostd
cd obfstr2-macros && cargo test --lib

# Performance benchmarks & primitive latency calibration
cargo test --test perf -- --ignored --nocapture
cd obfstr2-macros && cargo test --lib test_storages_latency -- --ignored --nocapture
cd obfstr2-macros && cargo test --lib tests::crypto::test_cryptos_latency -- --ignored --nocapture

# Automated anti-RE regression suite (requires a Python virtualenv with angr and rust-deobf installed)
source /path/to/.venv/bin/activate
cargo test --manifest-path obfstr2-macros/Cargo.toml --lib tests::crypto::test_cryptos_security -- --ignored --nocapture
cargo test --test angr -- main --ignored --nocapture
cargo test --test rust_deobf -- main --ignored --nocapture
```

**CI heavy suites (`.github/workflows/heavy-tests.yml`):** the `#[ignore]`d suites above stay out of PR CI.
On push to `main`, a commit-message tag triggers the matching suite (several tags may combine);
suites can also be started manually via `workflow_dispatch`, and all of them run weekly
on Mondays at 03:00 UTC:

| Tag | Suite |
|---|---|
| `[run storages_latency]` | `test_storages_latency` |
| `[run cryptos_latency]` | `test_cryptos_latency` |
| `[run cryptos_security]` | `test_cryptos_security` (needs angr) |
| `[run perf_report_release]` | `perf_report_release` |
| `[run angr_and_rust_deobf]` | angr + rust-deobf regression tests |

**Pre-Commit Linting & Formatting Checks:**
```bash
# clippy --all-targets compiles dynamic-key tests using env!, requiring the same environment variable.
export OBFSTR2_TEST_KEY='obfstr2-test-key-0123456789abcdef'

cargo fmt --all -- --check
cd obfstr2-macros && cargo fmt --all -- --check

cargo clippy --all-targets --features alloc,anti-disassembly -- -D warnings
cargo clippy --all-targets --features force_heap,anti-disassembly -- -D warnings
cargo clippy --all-targets --features alloc,force_stack,anti-disassembly -- -D warnings
cd obfstr2-macros && cargo clippy --all-targets --features alloc,anti-disassembly -- -D warnings

# Optional: run feature-powerset smoke tests with cargo-hack installed
cargo hack test --feature-powerset \
  --include-features alloc,force_heap,force_stack,budget-4m \
  --mutually-exclusive-features force_heap,force_stack \
  --test smoke
```
</details>

---

## License
This project is licensed under the [MPL-2.0](./LICENSE) License. See [CHANGELOG.md](CHANGELOG.md) for release history.
