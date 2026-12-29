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
non-Send/non-Sync owner, bounded JSON copy before next ABI use, bounded client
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

## Upgrade automation

The weekly or manual upstream check pins official master by commit, reads the
version in CMakeLists.txt and compares the exact TL schema digest, even when
there is no GitHub release. A candidate with a changed schema bumps the
pre-1.0 crate minor version (potential API break); a version-only upgrade bumps
the patch. License changes require manual review. Candidate generation,
diff, Rust tests and cargo publish dry-run run with read-only repository
permissions. A separate write-scoped job applies only an expected file patch
and opens a review PR; it never executes generated code with write credentials.
A failed run opens a deduplicated actionable issue, not a release. GitHub must
allow Actions to create pull requests; if GitHub-token-created PRs do not
trigger CI automatically, run CI manually before merging. Native build and
review remain release gates.

Crates.io trusted publishing is opted into on the crate settings after a
verified first publication and repo/workflow/environment configuration. The
manual workflow defaults to dry-run, verifies exact-head full CI success before publication, and performs tokenless OIDC publication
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
