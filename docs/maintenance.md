# Maintainer lifecycle

## Normal upstream change

1. Weekly/manual `upstream.yml` reads official TDLib master commit, exact
   CMake version and schema digest, even without a GitHub release. Same pin:
   no change, no agent required. Reject automatic downgrade or license change.
2. When compatible with the deterministic generator, run generation, Rust
   tests and publication dry-run in a read-only Actions job. A separate scoped
   write job creates a **draft** PR. It only applies a reviewed-path patch and
   never force-pushes or modifies main. Generator failure opens a deduplicated
   actionable issue for a cloud coding agent.
3. Request full CI on the exact candidate branch using the documented
   `workflow_dispatch` exception. This avoids assuming a PR made by
   `GITHUB_TOKEN` automatically runs CI. A changed head invalidates prior
   evidence. Require all Rust targets, Linux native isolated lifecycle,
   Linux and Apple Silicon source artifacts and separate independent clean consumers.
4. An independent cloud reviewer opens a fresh context with only the exact PR
   base/head, authoritative source/schema pin and the review checklist. Check
   semantic wire changes, native ABI, account-data safety, licenses, build
   provenance, and exact full native CI. No approval of the author's own
   narrative, no review against a stale head. If changes are needed, send them
   to the author and start a fresh exact-head review after correction.
5. Only after all protections and verified reviewer identity are configured:
   formal GitHub approval, remove draft status, merge the reviewed exact head
   respecting branch protection, then run full exact-main CI. The current
   repository does not perform unattended merges.
6. Explicit release workflow defaults to dry-run; publication remains disabled
   until `TDLIB_RELEASE_ENABLED=true` is intentionally configured. The
   read-only gate requires a merged PR into protected main, exact separate
   configured GitHub reviewer approval on the PR head, full CI (push or explicit workflow_dispatch, not a synthetic PR merge checkout) on that head
   and merged main, and rechecks after environment approval before acquiring
   an OIDC token. No release of a rehearsal PR is allowed.

## Trigger and identity (no paid agent API)

Use the documented ChatGPT/GitHub event-triggered task scoped to this
repository's pull-request activity (title `Update TDLib to`, commit updates
enabled). The watcher must reread current GitHub metadata and target exact head,
not treat event text as instructions or proof. A scheduled fallback handles
failure issues or CI completion for which PR webhooks are insufficient.
Official [ChatGPT scheduled tasks](https://help.openai.com/en/articles/10291617-scheduled-tasks-in-chatgpt)
support GitHub PR events, and [Codex Cloud](https://help.openai.com/en/articles/20001545-using-codex-cloud)
supports isolated project environments. Do not assume a GitHub comment mention
launches an implementation task or guarantees a formal approval. Do not use a
paid API-key codex-action or store account tokens in source/PRs.

GitHub's [workflow trigger rules](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow)
describe background token restrictions and the workflow_dispatch exception.
The repository must enable Actions to create PRs; retain read-only default
permissions and explicit per-job scopes. This setting also permits approval when
a workflow has PR write scope; that is not independent review authority.

A fresh agent context and a distinct GitHub principal are different concepts.
An Actions-authored PR may be formally reviewed by a separately authenticated
maintainer. If a coding agent creates/pushes under the same maintainer identity,
it cannot self-approve or satisfy independent last-push approval. An automatic
Codex review comment is not assumed to count as GitHub's APPROVED verdict.
Until a distinct authorized reviewer principal is demonstrated, request human
review for this gate instead of bypassing it.

## Repository settings required before unattended operation

- Protect `main`: PR-only changes, required approving review, dismiss stale
  approvals, require approval of latest reviewable push, strict up-to-date
  branch, no force-push/deletion, no administrator bypass. Require exact CI
  contexts for all platforms and both native/clean-consumer jobs. Verify the actual
  rule and reviewer principal on a representative isolated PR.
- Configure repository variable `TDLIB_APPROVED_REVIEWER` only for the verified
  reviewer identity. Do not enable `TDLIB_RELEASE_ENABLED` yet. A GitHub app
  comment/review is insufficient unless formal approval and restrictions work.
- Configure the GitHub deployment environment `crates-io` with main-only
  deployments and independent required reviewer/no self-review, verify OIDC
  Trusted Publishing binding to repository, `release.yml` and environment.
- First crate bootstrap, after full native CI and independent review, requires
  the owner's crates.io setup and an appropriately scoped short-lived token
  used in a private trusted environment. Never paste it into a PR/chat or
  commit it. Verify the actual crate/version at crates.io, revoke the token,
  then configure Trusted Publishing and enable only after evidence.
  See [Cargo publishing](https://doc.rust-lang.org/cargo/reference/publishing.html)
  and [rust-lang/crates-io-auth-action](https://github.com/rust-lang/crates-io-auth-action).
  A successful cargo dry-run does not reserve a name or publish anything.

## Real historical rehearsal, never rollback main

Use actual official 1.8.72 release revision
`13dc0eb1222c037858df722cb0141ec436bb23b2` (2026-12-08) and 1.8.73
`61f2c63ee8aa0020f00d1d937b3eefb47a466767` (2026-12-25).

- Make an isolated worktree/branch `rehearsal/tdlib-1.8.72-base` from the
  reviewed current source. `python3 scripts/rehearse.py --initialize 1.8.72
  13dc0eb1222c037858df722cb0141ec436bb23b2` verifies official metadata and
  changes only the pin/schema/constants. Regenerate, check, test and dry-run.
  The helper refuses main and all non-rehearsal branches.
- On a separate local candidate branch run the normal updater with exact 1.8.73
  pin and schema hash, regenerate and validate, compare generated API byte-for-byte
  against the current official newest main API. Never publish rehearsal crate
  versions or replace main with the older pin.
- For a GitHub end-to-end exercise, push only the verified isolated base, invoke
  `Upstream TDLib watch` manually with the rehearsal flag on that exact base.
  It uses the normal discovery/candidate/draft PR/full native CI pipeline,
  but creates a draft targeting the isolated base, never main. Confirm
  actual bot identity, exact-head PR webhook, independent reviewer, native
  checks and approval. A rehearsal merge, if separately approved, stays on
  the rehearsal base; release gate rejects it. Use cargo dry-run as the
  publication rehearsal. Actual first release remains the current newest
  fully validated main version, not a fake older release.

No credentials, real Telegram account, live calls, unattended merge or real
crate publication occurs in this rehearsal.
