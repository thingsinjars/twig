import React, { useState, useRef, useEffect, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import "./App.css";

// ── Types ────────────────────────────────────────────────

interface ConflictHunk {
  index: number;
  ours: string[];
  theirs: string[];
  resolution: string | null;
}

interface FileLine {
  text: string;
  kind: string;
  hunk_index: number | null;
}

interface ConflictFile {
  path: string;
  abs_path: string;
  hunks: ConflictHunk[];
  ours_lines: FileLine[];
  theirs_lines: FileLine[];
}

interface MergeState {
  repo_path: string;
  files: ConflictFile[];
  operation: string;
  ours_name: string;
  theirs_name: string;
}

interface AppMode {
  mode: string;
  base_path: string | null;
  local_path: string | null;
  remote_path: string | null;
  merged_path: string | null;
}

// ── App ──────────────────────────────────────────────────

function App() {
  const [mergeState, setMergeState] = useState<MergeState | null>(null);
  const [activeFileIdx, setActiveFileIdx] = useState(0);
  const [pathInput, setPathInput] = useState("");
  const [toast, setToast] = useState<{ msg: string; type: string } | null>(null);
  const [loading, setLoading] = useState(false);
  const [appMode, setAppMode] = useState<AppMode | null>(null);

  const leftRef = useRef<HTMLDivElement>(null);
  const centerRef = useRef<HTMLDivElement>(null);
  const rightRef = useRef<HTMLDivElement>(null);

  const isMergetool = appMode?.mode === "mergetool";

  // ── Check launch mode on startup ─────────────────────
  useEffect(() => {
    (async () => {
      try {
        const mode = await invoke<AppMode>("get_mode");
        setAppMode(mode);

        if (mode.mode === "mergetool") {
          // Auto-load the file git passed us
          const state = await invoke<MergeState>("load_mergetool");
          setMergeState(state);
        } else if (mode.merged_path) {
          // Single arg = repo path, auto-open in standalone mode
          const state = await invoke<MergeState>("load_repo", {
            path: mode.merged_path,
          });
          setMergeState(state);
          setActiveFileIdx(0);
        }
      } catch (e: any) {
        showToast(String(e), "error");
      }
    })();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // ── Sync scroll across panes ─────────────────────────
  const isSyncing = useRef(false);

  const syncScroll = useCallback(
    (source: HTMLDivElement | null, targets: (HTMLDivElement | null)[]) => {
      if (!source || isSyncing.current) return;
      isSyncing.current = true;
      targets.forEach((t) => {
        if (t) {
          t.scrollTop = source.scrollTop;
          t.scrollLeft = source.scrollLeft;
        }
      });
      requestAnimationFrame(() => {
        isSyncing.current = false;
      });
    },
    []
  );

  useEffect(() => {
    const l = leftRef.current;
    const c = centerRef.current;
    const r = rightRef.current;

    const onLeftScroll = () => syncScroll(l, [c, r]);
    const onCenterScroll = () => syncScroll(c, [l, r]);
    const onRightScroll = () => syncScroll(r, [l, c]);

    l?.addEventListener("scroll", onLeftScroll);
    c?.addEventListener("scroll", onCenterScroll);
    r?.addEventListener("scroll", onRightScroll);

    return () => {
      l?.removeEventListener("scroll", onLeftScroll);
      c?.removeEventListener("scroll", onCenterScroll);
      r?.removeEventListener("scroll", onRightScroll);
    };
  }, [mergeState, activeFileIdx, syncScroll]);

  // ── Toast helper ─────────────────────────────────────
  const showToast = (msg: string, type: string = "success") => {
    setToast({ msg, type });
    setTimeout(() => setToast(null), 3000);
  };

  // ── Load repo (standalone mode) ──────────────────────
  const loadRepo = async (path: string) => {
    if (!path.trim()) return;
    setLoading(true);
    try {
      const state = await invoke<MergeState>("load_repo", { path });
      setMergeState(state);
      setActiveFileIdx(0);
      showToast(
        `Loaded ${state.files.length} conflicting file${state.files.length === 1 ? "" : "s"}`
      );
    } catch (e: any) {
      showToast(String(e), "error");
    } finally {
      setLoading(false);
    }
  };

  const pickFolder = async () => {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (selected) {
        const path = typeof selected === "string" ? selected : selected;
        setPathInput(path as string);
        loadRepo(path as string);
      }
    } catch (e: any) {
      showToast(String(e), "error");
    }
  };

  // ── Resolve hunk ─────────────────────────────────────
  const resolveHunk = async (hunkIndex: number, resolution: string) => {
    try {
      const state = await invoke<MergeState>("resolve_hunk", {
        fileIndex: activeFileIdx,
        hunkIndex,
        resolution,
      });
      setMergeState(state);
    } catch (e: any) {
      showToast(String(e), "error");
    }
  };

  // ── Accept whole file ────────────────────────────────
  const acceptWholeFile = async (side: string) => {
    try {
      const state = await invoke<MergeState>("accept_whole_file", {
        fileIndex: activeFileIdx,
        side,
      });
      setMergeState(state);
      showToast(`Accepted all from ${side === "ours" ? "left" : "right"}`);
    } catch (e: any) {
      showToast(String(e), "error");
    }
  };

  // ── Standalone: write + stage + continue ─────────────
  const handleContinue = async () => {
    if (!mergeState) return;
    setLoading(true);
    try {
      for (let i = 0; i < mergeState.files.length; i++) {
        await invoke("write_resolved_file", { fileIndex: i });
      }
      const result = await invoke<string>("stage_and_continue");
      if (result === "more_conflicts") {
        await loadRepo(mergeState.repo_path);
        showToast("More conflicts to resolve...", "error");
      } else {
        showToast(result);
        setMergeState(null);
      }
    } catch (e: any) {
      showToast(String(e), "error");
    } finally {
      setLoading(false);
    }
  };

  // ── Mergetool: save to $MERGED and exit 0 ────────────
  const handleSaveAndExit = async () => {
    setLoading(true);
    try {
      await invoke("save_and_exit");
    } catch (e: any) {
      showToast(String(e), "error");
      setLoading(false);
    }
  };

  // ── Mergetool: abort and exit 1 ──────────────────────
  const handleAbort = async () => {
    try {
      await invoke("abort_and_exit");
    } catch (e: any) {
      showToast(String(e), "error");
    }
  };

  // ── Computed stats ───────────────────────────────────
  const totalConflicts = mergeState
    ? mergeState.files.reduce((sum, f) => sum + f.hunks.length, 0)
    : 0;
  const resolvedConflicts = mergeState
    ? mergeState.files.reduce(
        (sum, f) => sum + f.hunks.filter((h) => h.resolution).length,
        0
      )
    : 0;
  const allResolved = totalConflicts > 0 && resolvedConflicts === totalConflicts;
  const activeFile = mergeState?.files[activeFileIdx] ?? null;

  const fileResolved = (f: ConflictFile) =>
    f.hunks.length > 0 && f.hunks.every((h) => h.resolution);

  // ── Build center pane lines ──────────────────────────
  const buildCenterLines = (
    file: ConflictFile
  ): { text: string; kind: string; hunkIndex: number | null }[] => {
    const lines: { text: string; kind: string; hunkIndex: number | null }[] = [];
    const hunksSeen = new Set<number>();

    for (const line of file.ours_lines) {
      if (line.kind === "common") {
        lines.push({ text: line.text, kind: "common", hunkIndex: null });
      } else if (
        (line.kind === "conflict" || line.kind === "conflict-pad") &&
        line.hunk_index !== null
      ) {
        if (!hunksSeen.has(line.hunk_index)) {
          hunksSeen.add(line.hunk_index);
          const hunk = file.hunks[line.hunk_index];
          if (hunk?.resolution) {
            let resolvedLines: string[] = [];
            switch (hunk.resolution) {
              case "ours":
                resolvedLines = hunk.ours;
                break;
              case "theirs":
                resolvedLines = hunk.theirs;
                break;
              case "both_ours_first":
                resolvedLines = [...hunk.ours, ...hunk.theirs];
                break;
              case "both_theirs_first":
                resolvedLines = [...hunk.theirs, ...hunk.ours];
                break;
              default:
                resolvedLines = hunk.ours;
            }
            for (const rl of resolvedLines) {
              lines.push({
                text: rl,
                kind: `resolved-${hunk.resolution === "theirs" ? "theirs" : "ours"}`,
                hunkIndex: hunk.index,
              });
            }
          } else {
            const maxLen = Math.max(hunk.ours.length, hunk.theirs.length);
            for (let i = 0; i < maxLen; i++) {
              lines.push({
                text: "",
                kind: "unresolved",
                hunkIndex: hunk.index,
              });
            }
          }
        }
      }
    }
    return lines;
  };

  // ── Render code pane ─────────────────────────────────
  const renderLines = (
    lines: {
      text: string;
      kind: string;
      hunk_index?: number | null;
      hunkIndex?: number | null;
    }[],
    side: "ours" | "theirs" | "center"
  ) => {
    let lineNum = 0;
    const elements: React.ReactElement[] = [];
    const hunkControlsRendered = new Set<number>();

    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      const hIdx = line.hunk_index ?? line.hunkIndex ?? null;
      const kind = line.kind;

      if (side === "center" && hIdx !== null && !hunkControlsRendered.has(hIdx)) {
        hunkControlsRendered.add(hIdx);
        const hunk = activeFile?.hunks[hIdx];
        if (hunk) {
          elements.push(
            <div
              key={`ctrl-${hIdx}`}
              className={`hunk-controls ${hunk.resolution ? "resolved" : ""}`}
            >
              <button
                className="btn-small btn-ours"
                onClick={() => resolveHunk(hIdx, "ours")}
                title="Accept left"
              >
                ← Left
              </button>
              <button
                className="btn-small btn-ours"
                onClick={() => resolveHunk(hIdx, "both_ours_first")}
                title="Accept both (left first)"
              >
                ← Both
              </button>
              <span className="hunk-label">
                {hunk.resolution
                  ? `✓ ${hunk.resolution}`
                  : `Conflict ${hIdx + 1}`}
              </span>
              <button
                className="btn-small btn-theirs"
                onClick={() => resolveHunk(hIdx, "both_theirs_first")}
                title="Accept both (right first)"
              >
                Both →
              </button>
              <button
                className="btn-small btn-theirs"
                onClick={() => resolveHunk(hIdx, "theirs")}
                title="Accept right"
              >
                Right →
              </button>
            </div>
          );
        }
      }

      if (
        (side === "ours" || side === "theirs") &&
        hIdx !== null &&
        (kind === "conflict" || kind === "conflict-pad") &&
        !hunkControlsRendered.has(hIdx)
      ) {
        hunkControlsRendered.add(hIdx);
        const hunk = activeFile?.hunks[hIdx];
        if (hunk) {
          elements.push(
            <div
              key={`ctrl-${hIdx}`}
              className={`hunk-controls ${hunk.resolution ? "resolved" : ""}`}
            >
              <button
                className="btn-small btn-ours"
                onClick={() =>
                  resolveHunk(hIdx, side === "ours" ? "ours" : "theirs")
                }
              >
                Accept {side === "ours" ? "← this" : "this →"}
              </button>
              <span className="hunk-label">
                {hunk.resolution ? "✓" : `#${hIdx + 1}`}
              </span>
            </div>
          );
        }
      }

      const isPad = kind === "conflict-pad" || kind === "unresolved";
      if (!isPad) lineNum++;

      let className = "code-line";
      if (kind === "conflict") {
        className += side === "ours" ? " conflict-ours" : " conflict-theirs";
      } else if (kind === "conflict-pad") {
        className += " conflict-pad";
      } else if (kind.startsWith("resolved-")) {
        className += ` ${kind}`;
      } else if (kind === "unresolved") {
        className += " conflict-pad";
      }

      elements.push(
        <div key={`line-${i}`} className={className}>
          <span className="line-number">{isPad ? "" : lineNum}</span>
          <span className="line-content">{line.text || " "}</span>
        </div>
      );
    }

    return elements;
  };

  // ── Navigate conflicts ────────────────────────────────
  const jumpToConflict = (direction: "prev" | "next") => {
    if (!activeFile) return;
    const pane = centerRef.current;
    if (!pane) return;
    const controls = pane.querySelectorAll(".hunk-controls:not(.resolved)");
    if (controls.length === 0) return;
    const target =
      direction === "next" ? controls[0] : controls[controls.length - 1];
    target.scrollIntoView({ behavior: "smooth", block: "center" });
  };

  // ── Welcome screen (standalone only, no args) ────────
  if (!mergeState) {
    const configSnippet = `git config --global merge.tool twig\ngit config --global mergetool.twig.cmd 'twig "$BASE" "$LOCAL" "$REMOTE" "$MERGED"'\ngit config --global mergetool.twig.trustExitCode true`;

    const copyConfig = () => {
      navigator.clipboard.writeText(configSnippet).then(
        () => showToast("Copied to clipboard"),
        () => showToast("Failed to copy", "error")
      );
    };

    return (
      <div id="root">
        <div className="welcome">
          <h1>Twig</h1>
          <p>
            A three-pane merge conflict resolver. Open a repository that has
            active merge conflicts to get started.
          </p>
          <div className="path-input">
            <input
              value={pathInput}
              onChange={(e) => setPathInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") loadRepo(pathInput);
              }}
              placeholder="Paste repo path or browse..."
            />
            <button className="btn-primary" onClick={() => loadRepo(pathInput)}>
              Open
            </button>
          </div>
          <button className="btn-ghost" onClick={pickFolder}>
            Browse for folder...
          </button>
          <div className="mergetool-config">
            <span className="hint">Use as a git mergetool:</span>
            <pre className="config-snippet">{configSnippet}</pre>
            <button className="btn-ghost btn-small" onClick={copyConfig}>
              Copy
            </button>
          </div>
        </div>
        {toast && <div className={`toast ${toast.type}`}>{toast.msg}</div>}
      </div>
    );
  }

  // ── Main UI ──────────────────────────────────────────
  const centerLines = activeFile ? buildCenterLines(activeFile) : [];

  return (
    <>
      {/* Toolbar */}
      <div className="toolbar">
        <div className="toolbar-left">
          <span className="operation-badge">
            {isMergetool ? "mergetool" : mergeState.operation}
          </span>
          <div
            className={`conflict-badge ${allResolved ? "all-resolved" : ""}`}
          >
            {allResolved ? "✓ " : "⚠ "}
            {resolvedConflicts}/{totalConflicts} conflicts resolved
          </div>
        </div>

        <div className="toolbar-center">
          <div className="nav-arrows">
            <button
              className="btn-ghost"
              onClick={() => jumpToConflict("prev")}
              title="Previous conflict"
            >
              ↑
            </button>
            <button
              className="btn-ghost"
              onClick={() => jumpToConflict("next")}
              title="Next conflict"
            >
              ↓
            </button>
          </div>
        </div>

        <div className="toolbar-right">
          {isMergetool ? (
            <>
              <button className="btn-ghost" onClick={handleAbort}>
                Abort
              </button>
              <button
                className="btn-success"
                onClick={handleSaveAndExit}
                disabled={!allResolved || loading}
              >
                {loading ? "Saving..." : "Save ✓"}
              </button>
            </>
          ) : (
            <button
              className="btn-success"
              onClick={handleContinue}
              disabled={!allResolved || loading}
            >
              {loading ? "Working..." : "Continue ✓"}
            </button>
          )}
        </div>
      </div>

      {/* File tabs (hidden in mergetool mode with single file) */}
      {!(isMergetool && mergeState.files.length === 1) && (
        <div className="file-tabs">
          {mergeState.files.map((f, i) => (
            <button
              key={f.path}
              className={`file-tab ${i === activeFileIdx ? "active" : ""}`}
              onClick={() => setActiveFileIdx(i)}
            >
              <span
                className={`tab-status ${fileResolved(f) ? "resolved" : ""}`}
              />
              {f.path}
            </button>
          ))}
        </div>
      )}

      {/* Pane headers */}
      <div className="pane-headers">
        <div className="pane-header">
          <span className="pane-header-title">
            Ours{" "}
            <span className="branch-name">({mergeState.ours_name})</span>
          </span>
          <button
            className="btn-small btn-ours accept-btn"
            onClick={() => acceptWholeFile("ours")}
          >
            Accept All ←
          </button>
        </div>
        <div className="pane-header">
          <span className="pane-header-title">Resolved</span>
          {activeFile && (
            <span style={{ fontSize: 11, color: "var(--text-dim)" }}>
              {activeFile.hunks.filter((h) => h.resolution).length}/
              {activeFile.hunks.length} hunks
            </span>
          )}
        </div>
        <div className="pane-header">
          <span className="pane-header-title">
            Theirs{" "}
            <span className="branch-name">({mergeState.theirs_name})</span>
          </span>
          <button
            className="btn-small btn-theirs accept-btn"
            onClick={() => acceptWholeFile("theirs")}
          >
            → Accept All
          </button>
        </div>
      </div>

      {/* Three panes */}
      <div className="merge-panes">
        <div className="pane" ref={leftRef}>
          {activeFile && renderLines(activeFile.ours_lines, "ours")}
        </div>
        <div className="pane center" ref={centerRef}>
          {activeFile && renderLines(centerLines, "center")}
        </div>
        <div className="pane" ref={rightRef}>
          {activeFile && renderLines(activeFile.theirs_lines, "theirs")}
        </div>
      </div>

      {/* Status bar */}
      <div className="status-bar">
        <div className="status-left">
          <span>{mergeState.repo_path}</span>
          <span>|</span>
          <span>
            {activeFile?.path} — {activeFile?.hunks.length} conflict
            {activeFile?.hunks.length === 1 ? "" : "s"}
          </span>
        </div>
        <span>
          {isMergetool
            ? "git mergetool mode"
            : `${mergeState.files.length} file${mergeState.files.length === 1 ? "" : "s"}`}
        </span>
      </div>

      {/* Toast */}
      {toast && <div className={`toast ${toast.type}`}>{toast.msg}</div>}
    </>
  );
}

export default App;
