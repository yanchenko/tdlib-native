# Design decisions

## Existing wrappers and prior art

This is a separate library, not a new MTProto implementation. TDLib owns the
Telegram protocol and native lifecycle. Its official examples list multiple
third-party Rust bindings:
<https://github.com/tdlib/td/blob/master/example/README.md>.

| Candidate | Useful pattern | Why not adopt unchanged |
| --- | --- | --- |
| [Paper Plane tdlib 0.10](https://github.com/paper-plane-developers/tdlib-rs) (MIT/Apache-2.0) | TL-generated types and async request receipts | Upstream schema 1.8.19, default bots-only filter; last release 2023 |
| [FedericoBruzzone tdlib-rs 1.4](https://github.com/FedericoBruzzone/tdlib-rs) (MIT/Apache-2.0) | TL generator, local/pkg-config/static linkage modes | Declares 1.8.61; global 32-bit request IDs, unbounded reply await and unknown-response content logging in [current source](https://github.com/FedericoBruzzone/tdlib-rs/blob/33c56cd1a525e80911987ac2fae99067879bb1a0/tdlib-rs/src/lib.rs) |
| [fewensa rtdlib/telegram-client 1.8.70](https://docs.rs/crate/telegram-client/latest) (MIT) | Types-only build, explicit schema pin and async client | Actual TDLib schema 1.8.69; [native sys wrapper](https://github.com/fewensa/rtdlib-sys/blob/master/src/lib.rs) uses legacy per-client pointers, unconditional Send/Sync and a documented but unenforced single receiver |
| [tdjson 0.2.2](https://docs.rs/crate/tdjson/latest) (MIT) | Thin JSON FFI | 2019 release, obsolete interface; documentation build failed |

These are useful architecture comparisons, not copied implementations. The
generated schema and its comments are official BSL-1.0 material. The new
generator and Rust implementation are independently authored. No wrapper source
is vendored.

## Wire representation

One enum per TL result class, serde internally tagged by the exact constructor
name, named fields in schema order; request structs use serde's tagged struct
serialization and associate the generated response enum. Rust reserved fields
are escaped and retain original wire names. Recursive nested objects use Box;
nullable object fields and object-valued vector elements are Option (e.g. getMessages can return null at a result index), and vectors preserve order. Primitive JSON
encoding follows official
[TDLib JSON interface](https://core.telegram.org/tdlib/docs/td__json__client_8h.html):
int53 bounded integer, int64 decimal string, byte strings base64, booleans and
numbers native JSON. Generated objects intentionally do not derive Debug to
avoid accidental account-data logging. Unknown constructor types fail closed.
Schema upgrade requires regeneration/review: this initial pre-1.0 API does not
promise semver stability across new TL versions.

## Runtime ownership

Use the modern client-ID JSON API, not legacy td_json_client pointers. Native
loading is explicit and unsafe (native artifact trust), with no build-time
downloads, version and commit check, single process-wide one-shot owner,
non-Send/non-Sync owner, bounded borrowed UTF-8 processing before next ABI use, bounded client
and request registries. The receipt identifies the exact client and checked
monotonic serial, encoded as opaque @extra. Correlation is a local facility,
not delivery or cancellation proof. A response with a different client or
unknown receipt cannot be decoded as that request. Native errors expose a
numeric code, no message (406 must not be processed). Users drive deadlines and
graceful shutdown (Close then AuthorizationStateClosed); Drop does not assert
native shutdown. The library remains mapped until process exit.

This library provides mechanism, not authorization policy: consumers must
control account access, allowed operations, private data, and persistence.
No actual account, network, authentication, or call behavior is exercised by
ordinary tests. Official tgcalls media is a separate project.

## Selective application decoding

`Native::receive_projected` runs a synchronous higher-ranked callback with an
opaque borrowed `ProjectedEvent`. The update offers its discriminator and a
caller-defined owned serde projection, then an optional explicit generated
update decode. Reply projection consumes the one-shot reply and borrows the
exact matching typed receipt. A caller using an incorrect receipt still owns
that unrelated pending key and can retire it or use its own later matching
reply; the actual correlated reply is terminal. Unknown/retired receipts
expose no payload, and the map retires the exact matching serial before
application code executes. The Closed update changes native client
bookkeeping independently of the caller's projection, including callback
error/panic. The existing `Native::receive` remains the full decoding entry
point and shares the routing path. Malformed wire metadata now fails earlier
(e.g. a malformed matched error response is rejected by receive rather than
its later decode); valid generated responses remain supported. Generic
projections must check the appropriate wire discriminator and field shapes.

The validator borrows the native NUL-terminated UTF-8 buffer (less than 16 MiB),
checks JSON structure and recursively rejects duplicate decoded object keys.
It bounds nesting (64), encoded key size (1024 bytes), discriminator size (256
bytes), node count (250,000), and cumulative nested-validation input (128 MiB).
The preflight rejects unpaired UTF-16 escapes even in ignored strings. The
serde_json borrowed `RawValue` validator does not construct a complete Value,
clone the wire or deserialize ignored string values. It does scan all raw bytes
and allocate decoded object keys; the budgets are not a guarantee of total
process memory consumption. Invalid wire/projections return redacted errors.
An outer receive error can occur before the callback observes an
authorization-changing update; it can also be a callback error. An
authority-sensitive native owner must fail closed (invalidate the relevant
authority, or all affected authority if the client is not known), rather
than treating it as an ordinary application denial. An intentional policy
decision can be returned as a nested result, `Ok(Err(decision))`, so the outer
receive result remains distinguishable. The wrapper does not own that policy.
An application may intentionally deserialize all fields via its own serde type;
selective decoding is not an authorization boundary or content-isolation claim.
TDLib itself necessarily receives the entire raw response in process and can
maintain local native state. The application must enforce account authority,
receive-time consent, safe field selection and timely disposal of decoded data.

## Upgrade automation

The weekly or manual upstream check pins official master by commit, reads the
version in CMakeLists.txt and compares the exact TL schema digest, even when
there is no GitHub release. A candidate with a changed schema bumps the
pre-1.0 crate minor version (potential API break); a version-only upgrade bumps
the patch. License changes require manual review. Candidate generation,
diff, Rust tests and cargo publish dry-run run with read-only repository
permissions. A separate write-scoped job applies only an expected file patch
and opens a draft review PR; it never executes generated code with write credentials.
A failed run opens a deduplicated actionable issue, not a release. GitHub must
allow Actions to create pull requests; if GitHub-token-created PRs do not
trigger CI automatically, run CI manually before merging. Native build and
review remain release gates.

Crates.io trusted publishing is opted into on the crate settings after a
verified first publication and repo/workflow/environment configuration. The
manual workflow defaults to dry-run, is disabled for publication until separately configured, verifies formal exact-head independent approval and complete CI on the reviewed and merged heads before publication, and performs tokenless OIDC publication
only when explicitly enabled. No fallback API token is embedded or requested.

The generated request trait is sealed and generated methods carry their exact
TL name. Request envelopes are serialized through a capped writer, adding
the local opaque receipt without constructing an unbounded intermediate JSON
object. The modern native adapter disables the global TDLib log stream before
allocating clients; fatal native/loader diagnostics remain outside its control.
When Close is submitted no new request for that client is admitted. Closed
retires all ordinary outstanding receipts; an already-submitted Close receipt
can still resolve after the Closed update. A retired/unknown reply is ignored
without exposing its payload. A failed Close is terminal for the local client:
callers must not infer rollback or retry automatically.

## Native binary artifacts and clean consumers

The source-built macOS CI job targets ARM64 with a declared macOS 15.0 deployment
target and links the runner's OpenSSL static libraries. The packager refuses any
non-system dynamic dependency, verifies Mach-O architecture and deployment
target and checks the ad-hoc signature. It records the exact TDLib pin, actual
compiler/OS/OpenSSL/CMake versions, static archive digests, GitHub wrapper commit/run identity, SHA-256 and size, and includes the official
TDLib and OpenSSL license text. This is source-pinned with recorded build
provenance, not a claim of bit-identical rebuilds or a publisher signature.

A separate clean macOS runner downloads the exact workflow artifact, validates
its checksums/manifest and runs the Rust wrapper's actual pre-parameter
lifecycle under a network-denying sandbox. It does not fetch TDLib source,
install native build dependencies, or compile TDLib. The checksum and ad-hoc signature do not authenticate the publisher independently of the trusted GitHub workflow. The check refuses to
proceed if local network socket bind succeeds. The Linux smoke checks its own
process network namespace. Neither starts an authenticated account.

The Linux source-built artifact is limited to the tested Ubuntu 24.04 x86_64
runtime and recorded system dynamic dependencies (OpenSSL, zlib, C++/glibc
where linked). Its ELF architecture, dependency set, symbol version requirements,
absence of native RPATH and SHA are checked. A separate clean Linux runner
consumes the archive and runs the exact native lifecycle without rebuilding
TDLib. This is not a universal Linux binary or Windows native distribution.

Each build prints exact shared-library bytes and deterministic gzip-9 size
before any packaging or consumer failures, explicitly labeled CMake Release
with no post-build stripping. A deterministic compressed tar archive separately
records compressed archive bytes and total extracted file bytes including
licenses/manifest. Compression size is not the uncompressed library size.

The producer uploads only a `-trial` artifact. After the corresponding clean
consumer succeeds, only a trusted main-branch run retains the same verified
compressed bytes as `tdlib-native-macos-arm64` or `tdlib-native-linux-x86_64`.
Do not install trial/PR or untrusted third-party archives. The bounded extractor is designed for exact trusted CI artifacts, not arbitrary hostile tar metadata. Download the non-trial artifact from the
exact trusted run, then use
`python3 scripts/native-archive.py --extract /absolute/path/to/archive.tar.gz /new/artifact-dir`
(the archive's adjacent `.json` digest metadata is required), the extractor also checks complete internal `SHA256SUMS` coverage without reading external paths. Run the OS-specific verifier with
expected wrapper commit and run ID. For Mac use
`python3 scripts/verify-macos-artifact.py /new/artifact-dir --expected-wrapper-commit <trusted-sha> --expected-run-id <trusted-run-id>`;
for Linux use
`python3 scripts/linux-artifact.py --verify /new/artifact-dir --expected-wrapper-commit <trusted-sha> --expected-run-id <trusted-run-id>`.
Explicitly load the trusted artifact's absolute `libtdjson.dylib` or
`libtdjson.so` path. Artifact retention is 30 days; no binary is claimed usable
unless its clean consumer check passed. Source build remains the fallback.

See [maintainer lifecycle and historical rehearsal](maintenance.md) for the actual trigger, review and release gates.
