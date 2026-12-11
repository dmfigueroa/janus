# V1 removal verification

Goal: remove V1 and make Rust the only Janus application.

Checks ran on this checkout with Node 24.18.0 in its Podman devcontainer.

| Check                                             | Result                                                                      |
| ------------------------------------------------- | --------------------------------------------------------------------------- |
| `pnpm install --frozen-lockfile`                  | Passed after pruning the lockfile.                                          |
| `pnpm run lint`                                   | Passed, including V2 module, frontend, CSS token and Rust invariant checks. |
| `pnpm run format:check`                           | Passed.                                                                     |
| `pnpm run test:tooling`                           | 41 tests passed across eight files.                                         |
| `pnpm run test:v2:dom`                            | 51 tests passed.                                                            |
| Standalone demo fixture                           | Four watchlists, 27 items, no foreign key violations.                       |
| `hadolint Dockerfile .devcontainer/Dockerfile`    | Passed through the commit hook.                                             |
| `cargo fmt --manifest-path v2/Cargo.toml --check` | Passed.                                                                     |
| `pnpm test`                                       | Full Rust test suite passed after installing the shutdown-test dependency.  |
| Chromium dialog, home layout and PWA smoke tests  | Nine tests passed.                                                          |
| Full local container build                        | Stopped after host memory pressure. Not verified.                           |

The initial Rust test compiler was killed with SIGKILL while an image build ran
in parallel. The retry uses `CARGO_BUILD_JOBS=1`, `CARGO_PROFILE_DEV_DEBUG=0` and
`CARGO_PROFILE_TEST_DEBUG=0`. These affect local compilation only.

The first complete test run reached the shutdown suite and failed because the
devcontainer lacked the external `kill` executable. The development image now
installs `procps`; the full suite passed after installing it.

Independent review found stale V1 text in the setup page and agent documentation.
Both were corrected. Review used GPT-6.1-sol; model diversity was limited after
the Claude provider rejected the delegated run for insufficient credits. Comment review found no MUST KILL flags. Narration comments
were removed from the promoted Dockerfile.

The repository scan found no surviving imports of removed `src/` files or
references to the removed `v2/Dockerfile` build entry point. Compatibility fixture
names and historical ADRs still refer to V1. Existing schema adoption remains in
SeaORM and `v2/src/database/baseline.sql`.

No production deployment, external provider validation or production database
mutation was performed. Existing deployments using the removed Dockerfile path
or retired `next` image channel need configuration updates.
