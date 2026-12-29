# tdlib-native

Independent Rust bindings to official [TDLib](https://github.com/tdlib/td), pinned to the exact version and revision in [schema/pin.json](schema/pin.json).

Default builds expose generated serde types and typed requests without linking native libraries or making network calls. The optional `native` feature provides explicit access to the modern JSON ABI. It will not download binaries automatically, authenticate, or start a client implicitly.

Early development; no crate release or real Telegram-account validation yet.

## Provenance and generation

`schema/pin.json` gives the exact upstream commit and SHA-256 of the original official schema and license. Run `python3 scripts/generate.py --check` to verify deterministic generation. Generated API documentation comes from upstream TL comments. Object-valued fields and vector elements may be null in the JSON transport, represented conservatively as `Option<Box<T>>`; application-specific requirements for non-null fields are enforced by the caller. Unknown TDLib constructors fail serde decoding rather than silently changing meaning.

TDLib schema and generated portions retain the Boost Software License 1.0. Rust implementation is MIT/Apache-2.0.

## Local use (no native linking)

```rust
use tdlib_native::api::functions::GetOption;
let request = GetOption { name: "version".into() };
assert_eq!(serde_json::to_value(request)?["@type"], "getOption");
# Ok::<(), serde_json::Error>(())
```

For the optional native interface, explicitly build or install the source-pinned
TDLib artifact, use `--features native`, and call `unsafe Native::load` with a
trusted absolute library path. The unsafe trust boundary is documented in the
API. The wrapper verifies reported version/commit, never downloads native
binaries, and requires one owner-driven receive loop. See [design](docs/design.md)
and `scripts/native-build.sh` for source-build and release verification details.
The CI builds source-pinned Linux x86_64 (Ubuntu 24.04 runtime) and Apple Silicon libraries. Separate clean consumers verify the compressed artifact hash and run the actual offline lifecycle without rebuilding TDLib. See [artifact verification](docs/design.md#native-binary-artifacts-and-clean-consumers).
Windows runs the Rust API and optional loader compile/tests, not a claimed
Windows native build.

For applications that must check metadata before decoding private content, use
`Native::receive_projected` with a narrow caller-defined serde type. The callback
cannot outlive the borrowed native buffer. The library checks recursive duplicate
keys and bounded structural work, routes exact receipts and handles Closed even
when projection is skipped. TDLib itself still receives complete raw JSON; the
application must enforce authorization and choose minimal fields. Reply
decoding consumes a one-shot reply and borrows the exact request receipt:
a mismatch does not lose an unrelated outstanding key. Authority-sensitive
owners must fail closed on outer receive errors. See
[selective decoding](docs/design.md#selective-application-decoding).
