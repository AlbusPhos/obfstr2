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
obfstr2 = "0.6"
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
Under a **white-box threat model** where the attacker has full control over the binary, once standard cryptographic constants (e.g., AES / ChaCha20 magic numbers) or fixed inlining patterns are identified, secrets can be batch-extracted in seconds via scripts or emulators. `obfstr2` is a polymorphic cryptographic obfuscation pipeline deeply tailored to counter **specialized deobfuscators, decompilers (IDA / Ghidra F5), and symbolic execution engines (angr / Z3)**.

### Adversarial Validation: Full Immunity Against Specialized Deobfuscators (`rust-deobf`)
Thanks to its non-standard polymorphic primitive pipeline, cross-chunk ghost state coupling, and call-graph shattering mechanisms, `obfstr2` completely blocks both static extraction and Unicorn emulation analysis by the Rust-tailored deobfuscator [**`rust-deobf`**](https://github.com/VAHPEM/rust-deobf) in real-world tests:

| Obfuscation Scheme / Tool                                              |    `strings`    |     `FLOSS`     | [`rust-deobf`](https://github.com/VAHPEM/rust-deobf) | Anti-Analysis & Deobfuscation Assessment                                                                                 |
|:-----------------------------------------------------------------------|:---------------:|:---------------:|:----------------------------------------------------:|:-------------------------------------------------------------------------------------------------------------------------|
| `litcrypt` / `litcrypt2`                                               |      0 / 5      |      0 / 5      |                  **5 / 5 (Broken)**                  | ❌ Obvious static byte-XOR signatures                                                                                    |
| `obfstr` (Inline XOR+ADD)                                              |      0 / 5      |      0 / 5      |                  **5 / 5 (Broken)**                  | ❌ Fixed inline expansion patterns, easily recovered via instruction emulation                                           |
| `cryptify` (Default Key)                                               |      0 / 5      |      0 / 5      |                  **5 / 5 (Broken)**                  | ❌ Fixed decryption routines and key layouts                                                                             |
| `muddy` (ChaCha20-Poly1305)                                            |      0 / 5      |      0 / 5      |                  **5 / 5 (Broken)**                  | ❌ Standard cryptographic constants and AEAD call structures are accurately fingerprinted                                |
| Hand-rolled compact stack strings / XOR / ADD                          |      0 / 5      |      0 / 5      |                  **5 / 5 (Broken)**                  | ❌ Lacks control-flow barriers and cross-chunk state coupling                                                            |
| **`obfstr2` (Tested in [`tests/rust_deobf.rs`](tests/rust_deobf.rs))** | **0 Extracted** | **0 Extracted** |               **0 Extracted (Immune)**               | ✅ **Non-standard polymorphic primitives + cross-chunk avalanche ratchet + vtable trampolines block automated recovery** |

*Note: The first 5 baseline rows are cited from the [official `rust-deobf` evaluation benchmark](https://github.com/VAHPEM/rust-deobf).*

> **Commitment to Continuous Adversarial Evolution:**
> Backed by a static registry architecture that cleanly decouples encryption primitives from steganographic strategies, **the maintainer commits to regularly updating and rotating built-in cryptographic algorithms and steganographic pseudo-signatures**, continuously refreshing code expansion patterns and data signatures to render targeted extraction rules obsolete.

### 1. Cryptographic Primitives Resistant to Symbolic Execution & Decompilation
Built-in library of 16 polymorphic encryption/decryption primitives (spanning stream ciphers, SPNs, dynamic S/P-box transformations, and block ciphers), randomly sampled and stacked according to latency caps and target security levels:
- **Proprietary MSE / MSE2 Algorithm Family**: Fuses CFB ciphertext feedback, dynamic S-Boxes / P-Boxes that mutate byte-by-byte with historical state, 128-bit non-linear key derivation based on fixed-point approximations of transcendental numbers ( $\pi$, $1/e$ ), and 64B-block 4-round ARX diffusion—eliminating all standard cryptographic magic numbers.
- **Cross-Domain Floating-Point Algebraic Obfuscation**: Equivalently expands integer rotations and XORs into IEEE-754 floating-point divisions, truncations, and exponent constructions, drastically increasing F5 pseudocode cognitive load and inducing path explosion and timeouts in SMT solvers under non-linear floating-point constraints.
- **Dynamic Box Inversion & Modular Multiplicative Inverse**: Encrypts at compile time using $\pmod{2^8}$ odd multiplicative inverses and decrypts at runtime with a single multiplication; shuffles and inverts S-Boxes / P-Boxes on the fly from keys at runtime, eliminating static lookup tables in the binary.
- **Global Positional Diffusion**: Introduces Fisher-Yates permutations driven by 128-bit unbiased multiplicative interval mapping to break byte-boundary alignment.

### 2. Reverse Key Ratchet & Full-Chain Avalanche Coupling
Refuses to expose independent per-layer keys in the binary, constructing a bidirectional state-coupling chain spanning compile-time forward encryption and runtime reverse decryption:
- **Zero Extra Key Storage ( $\pmod{2^{64}}$ Multiplicative Inverse Ratchet)**: Each chunk stores only a single root key (masked by the entry `ghost_state`). At compile time, outer layer keys are derived backward using 64-bit odd multiplicative inverses combined with the current layer's last byte; at runtime, the next layer's key is recovered forward via the last byte:
  $$K _ {\text{next}} = (K _ {\text{cur}} + \text{ghost\\_state}) \times (\text{last\\_byte} \mid 1) \pmod{2^{64}}$$
- **Cross-Chunk Ghost State (`ghost_state`)**: After a chunk is decrypted and appended to the main container, a sliding window of up to the last 16B of the main container is hashed via `LightHasher` and XORed into the global `ghost_state` (mixing in the key hash in dynamic-key mode). Skipping preceding chunks, patching a single byte in memory, or ripping a single function for isolated emulation triggers a total avalanche across the subsequent key chain.

### 3. Super-Linear Chunking, High-Fidelity Junk Chunks & Polymorphic Algebraic Opaque Predicates
- **Super-Linear Chunking & Short-Chunk Padding**: Randomly slices payloads with base $\text{base} = \lceil i^{2.4} \times 0.3 \rceil$ and range $\text{base} \ldots \text{base} \times \max(1,\ (\text{remaining} \bmod 3 + 1) + \lfloor i/5 \rfloor)$ (fine-grained head chunks scatter signatures, while rapidly growing tail chunks amortize overhead); medium- and high-strength tiers enforce prepended `pkcs7_16` padding on short chunks (`< 16B`) to eliminate length side-channels on short strings.
- **100% High-Fidelity Junk Chunks**: Probabilistically interleaves decoy chunks that undergo the exact same multi-layer encryption, storage, and runtime decryption pipeline, making them indistinguishable from real chunks in decompiler views.
- **Polymorphic Algebraic & Number-Theoretic Opaque Predicates**: Randomly injects 4 classes of integrity checks at the end of chunk decryption—**Non-linear MBA identities & $\pmod{2^{64}}$ inverse duality**, **Hamming weight `popcnt` inclusion-exclusion & orthogonal bit splitting**, **2-adic ring Hensel odd-power fixed points ( $v^2 \equiv 1 \pmod 8$, $v^4 \equiv 1 \pmod{16}$ )**, and **De Morgan symmetric difference two-sided MBA**. Checks are bound to the buffer address and `ghost_state`; junk chunks and tampered chunks deterministically trigger `wipe_data()` self-scrubbing.

### 4. Call-Graph Shattering, Anti-Disassembly Injection & Compiler Barriers
- **Adaptive Outlining & Vtable Trampolines**: At both per-layer and per-chunk granularities, outlining probability grows exponentially with consecutive inline counts; emits either an `#[inline(never)]` function or a `&mut dyn FnMut` dynamic-dispatch trampoline with 50% probability, converting direct calls into indirect vtable calls and severing static call graphs (Xrefs).
- **O(log M) Multi-Way Folding Tree & Blazing-Fast MB-Scale Compilation**: Recursively wraps 2–6 adjacent chunk nodes into a multi-level call tree, combined with native procedural macro evaluation (requiring no `#![allow(long_running_const_eval)]`). This avoids $O(V^2)$ complexity blowups in LLVM's register allocator caused by monolithic functions, compiling MB-scale payloads in near-linear time.
- **Cold/Hot Section Splitting & Anti-Interprocedural Optimization (Anti-IPO)**: Probabilistically attaches `#[cold]` to evict decryption logic into the `.text.unlikely` section; casts function pointers to `usize` through `black_box` to fake address escape, preventing LLVM interprocedural constant propagation.
- **Anti-Disassembly Rogue-Byte Injection**: Randomly injects zero-data-dependency, architecture-gated (`x86`/`x86_64`) inline assembly (rogue bytes / junk instructions) at the prologues and epilogues of functions and decryption blocks, disrupting linear sweep disassembly and instruction pattern matching.

### 5. Polymorphic Steganographic Storage & Managed Memory Lifecycle
- **Polymorphic Ciphertext & Key Camouflage**: Ciphertexts and initial keys are randomly encoded as raw byte streams, `u64`/`u128` arrays, MAC addresses, UUIDs, IPv6 addresses, PEM certificates, or HB2 whitespace steganography (embedded within realistic decoy code/log corpora with dynamic whitespace alphabets) to evade high-entropy scanning.
- **Full-Chain Volatile Scrubbing**: Both the final container on `Drop` and intermediate temporary containers in variable-length decryption layers immediately execute full-capacity volatile zeroing upon handoff, leaving no plaintext or intermediate state residue.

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
| `anti-disassembly`        |   ✅    | Enables `x86` / `x86_64` anti-disassembly inline assembly injection and Red-Zone protection.                                                        |
| `force_heap`              |   ❌    | Forces the main container of all container macros onto the heap (implicitly enables `alloc`); mutually exclusive with `force_stack`.                |
| `force_stack`             |   ❌    | Forces the main container of all container macros onto the stack (compile error if exceeding `STACK_BUDGET`); mutually exclusive with `force_heap`. |
| `budget-1k` ~ `budget-8m` |   ❌    | Stack budget ceiling control: `1k`, `4k` (default), `16k`, `64k`, `256k`, `512k`, `1m`, `4m`, `8m` (takes the maximum if multiple are selected).    |

> **Pure-Stack Bare-Metal Mode (no `alloc`, no inline asm):** `obfstr2 = { version = "0.6", default-features = false }`
>
> *Note: `force_heap` and `force_stack` are mutually exclusive; do not run tests with `--all-features` directly (see [Contributing & Development](#contributing--development)).*

---

## Benchmarks
- **Small Payloads (8 B ~ 1 KB)**: `b1!` incurs near-zero runtime overhead at 8B and ~100 µs at 1KB, making it ideal for hot paths when paired with `LazyLock`; `b2!` and `b3!` scale runtime and compile time proportionally with anti-analysis strength.
- **Large Payloads (256 KB ~ 10 MB)**: Control-flow overhead is rapidly amortized via super-linear chunking as payload size grows. `obfstr2` **comprehensively outperforms traditional `const`-eval schemes in compile speed, binary size, and macro expansion volume**—at 10 MB, build times for `b1!` / `b2!` / `b3!` are just **1/33, 1/16, and 1/7** of `CasualX obfbytes!` (230.25s), while binary size overhead converges to **9% ~ 41%** (far below the latter's 96%).

|      Payload | Case               | Deobfuscation Time / Op | Cached Build Time | Binary Size (Unstripped) | Macro Expand Chars |
|-------------:|:-------------------|------------------------:|------------------:|-------------------------:|-------------------:|
|      **8 B** | Plaintext Baseline |                       — |         245.04 ms |                 475.8 KB |                698 |
|           〃 | CasualX obfbytes!  |                 0.08 µs |   232.13 ms (-5%) |            476.4 KB (0%) |        3192 (357%) |
|           〃 | obfstr2 b1!        |                 0.00 µs |   343.12 ms (40%) |           523.9 KB (10%) |      20800 (2880%) |
|           〃 | obfstr2 b2!        |                39.38 µs |   383.59 ms (57%) |           548.8 KB (15%) |      49105 (6935%) |
|           〃 | obfstr2 b3!        |               157.72 µs |  977.21 ms (299%) |           635.9 KB (34%) |     82500 (11719%) |
|     **32 B** | Plaintext Baseline |                       — |         212.28 ms |                 475.8 KB |                723 |
|           〃 | CasualX obfbytes!  |                 0.03 µs |   242.04 ms (14%) |            476.7 KB (0%) |        3524 (387%) |
|           〃 | obfstr2 b1!        |                 0.10 µs |   413.66 ms (95%) |           534.4 KB (12%) |      57262 (7820%) |
|           〃 | obfstr2 b2!        |               137.82 µs |  787.11 ms (271%) |           602.1 KB (27%) |    156729 (21578%) |
|           〃 | obfstr2 b3!        |               216.11 µs |     1.13 s (432%) |           676.4 KB (42%) |    227905 (31422%) |
|    **256 B** | Plaintext Baseline |                       — |         212.25 ms |                 475.8 KB |                948 |
|           〃 | CasualX obfbytes!  |                 0.01 µs |   252.63 ms (19%) |            477.9 KB (0%) |        4644 (390%) |
|           〃 | obfstr2 b1!        |                19.82 µs |  515.39 ms (143%) |           571.0 KB (20%) |      68721 (7149%) |
|           〃 | obfstr2 b2!        |                99.06 µs |  878.01 ms (314%) |           622.4 KB (31%) |    213288 (22399%) |
|           〃 | obfstr2 b3!        |               453.77 µs |     1.52 s (618%) |           761.2 KB (60%) |    458211 (48234%) |
|   **1.0 KB** | Plaintext Baseline |                       — |         221.99 ms |                 475.8 KB |               1717 |
|           〃 | CasualX obfbytes!  |                 0.00 µs |   262.32 ms (18%) |            478.7 KB (1%) |        8484 (394%) |
|           〃 | obfstr2 b1!        |               118.14 µs |  605.60 ms (173%) |           591.6 KB (24%) |     161442 (9303%) |
|           〃 | obfstr2 b2!        |               374.51 µs |     1.28 s (478%) |           682.2 KB (43%) |    312530 (18102%) |
|           〃 | obfstr2 b3!        |               826.93 µs |     1.90 s (754%) |           810.1 KB (70%) |    657826 (38213%) |
| **256.0 KB** | Plaintext Baseline |                       — |         214.49 ms |                 731.9 KB |             262838 |
|           〃 | CasualX obfbytes!  |                 0.00 µs |    5.08 s (2267%) |           988.8 KB (35%) |     1314083 (400%) |
|           〃 | obfstr2 b1!        |                28.42 ms |     1.91 s (790%) |            1.09 MB (53%) |     1373076 (422%) |
|           〃 | obfstr2 b2!        |                44.56 ms |    3.84 s (1689%) |            1.35 MB (90%) |     1810578 (589%) |
|           〃 | obfstr2 b3!        |               121.89 ms |    8.19 s (3718%) |           2.08 MB (191%) |    3988707 (1418%) |
|  **1.00 MB** | Plaintext Baseline |                       — |         242.33 ms |                  1.46 MB |            1049271 |
|           〃 | CasualX obfbytes!  |                 7.00 µs |   19.94 s (8130%) |            2.47 MB (68%) |     5246243 (400%) |
|           〃 | obfstr2 b1!        |               116.08 ms |    3.05 s (1157%) |            1.98 MB (35%) |     3987224 (280%) |
|           〃 | obfstr2 b2!        |               211.41 ms |    5.48 s (2162%) |            2.31 MB (58%) |     4596155 (338%) |
|           〃 | obfstr2 b3!        |               501.65 ms |   11.12 s (4487%) |           3.42 MB (134%) |     7137882 (580%) |
| **10.00 MB** | Plaintext Baseline |                       — |         504.14 ms |                 10.46 MB |           10486455 |
|           〃 | CasualX obfbytes!  |                 5.07 ms | 230.25 s (45573%) |           20.47 MB (96%) |    52432162 (400%) |
|           〃 | obfstr2 b1!        |                  1.21 s |    6.84 s (1256%) |            11.39 MB (9%) |    31275657 (198%) |
|           〃 | obfstr2 b2!        |                  1.77 s |   14.33 s (2742%) |           12.33 MB (18%) |    36207718 (245%) |
|           〃 | obfstr2 b3!        |                  4.60 s |   31.55 s (6158%) |           14.75 MB (41%) |    45779509 (337%) |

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