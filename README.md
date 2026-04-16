<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" height="128" alt="Twig icon">
</p>

<h1 align="center">Twig</h1>

<p align="center">
  A three-pane merge conflict resolver for git. Lightweight and open source.
</p>

<p align="center">
  Built with <a href="https://tauri.app">Tauri</a> + React + Rust
</p>

---

## What it does

Twig shows your merge conflicts in a three-pane layout — ours on the left, theirs on the right, resolved output in the center. Pick a side per hunk, accept a whole file, or take both. When you're done, it stages the changes and continues your rebase/merge/cherry-pick.

It works in two modes:

- **Standalone** — open any repo with active conflicts, resolve everything across all files, hit Continue
- **Mergetool** — register it with git and it gets invoked automatically per-file during `git mergetool`

## Install

You'll need the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your platform (Rust toolchain + system dependencies).

```bash
git clone https://github.com/thingsinjars/twig.git
cd twig
npm install
npm run tauri build
```

The built binary lands in `src-tauri/target/release/twig`.

## Usage

### Standalone

```bash
# Open the app and browse to a repo
twig

# Or pass a repo path directly
twig /path/to/repo
```

### As a git mergetool

Register Twig with git:

```bash
git config --global merge.tool twig
git config --global mergetool.twig.cmd 'twig "$BASE" "$LOCAL" "$REMOTE" "$MERGED"'
git config --global mergetool.twig.trustExitCode true
```

Then during a conflict:

```bash
git mergetool
```

Git invokes Twig per-file. Resolve the conflicts, hit **Save** — Twig writes to `$MERGED` and exits 0. Git stages it and moves on. Hit **Abort** to exit non-zero and skip the file.

## Controls

| Action                              | Where                                                 |
| ----------------------------------- | ----------------------------------------------------- |
| **← Left** / **Right →**            | Accept one side of a conflict hunk                    |
| **← Both** / **Both →**             | Keep both sides (pick ordering)                       |
| **Accept All ←** / **→ Accept All** | Take an entire file from one side                     |
| **↑ ↓**                             | Jump between unresolved conflicts                     |
| **Continue**                        | Standalone: write, stage, and `git rebase --continue` |
| **Save / Abort**                    | Mergetool: write to `$MERGED` and exit 0, or exit 1   |

## Dev

```bash
npm run tauri dev
```

Hot-reloads the React frontend. The Rust backend rebuilds on change.

## Tech

- **Backend**: Rust — parses conflict markers, detects merge/rebase/cherry-pick state, reads branch names from `.git/` internals, shells out to `git add` and `git rebase --continue`
- **Frontend**: React + TypeScript — three-pane synced-scroll code view, per-hunk resolution controls, file tabs with status indicators
- **Framework**: Tauri v2 — small binary, native window, no Electron

## License

MIT
