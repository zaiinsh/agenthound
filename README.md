# AgentHound: Attack-Path Graph for AI Agents

AgentHound is a BloodHound-style attack-path graph for AI agents: which agent can reach the crown jewel, through which tools, permissions, and shared credentials, and what closes the path.

**Lab fixtures only.** No real agent registry, cloud account, credentials, or network calls anywhere. Every agent, node, and edge is a local fixture under `fixtures/`.

## Features

- **Agent inventory.** 15 lab agents (12 production, 3 staging) with identity, scope, signals, permissions, tools, and timeline. Risk is computed from weighted signals, not pasted: agent-billing 92, agent-admin 88, agent-email 85, down to agent-metrics 28.
- **Attack-path graph.** 15 nodes and 28 edges on the shared `GraphCanvas` (zoom, minimap, hover highlight, click to inspect). The critical path glows blue.
- **BFS pathfinding.** Multi-source BFS from the entry agents (agent-email, agent-slackbot) to the crown jewel (agent-billing). The default path is 3 hops: agent-email to agent-researcher to token-vault to agent-billing. Isolated nodes are excluded, so the path provably closes.
- **Node inspector.** Risk gauge, status pills, permissions table, tools it can call, MCP servers, timeline. Infrastructure nodes (token-vault, payment-api, and others) get their own compact inspector with edges in and out.
- **Query library.** 5 pre-built attack-path questions: shortest path to crown jewel, who can write to payment-api, who shares the token-vault credential, which agents can reach the internet, and which agents use the poisoned MCP server (cross-link to MCPGhost's mcp-payments).
- **Isolate agent.** Records the mitigation in `~/ZEEJ/agenthound/state.json` and re-scans. Isolating agent-email alone closes the critical path, because slackbot's only route runs through it.
- **Evidence and report.** Every pathfinding run seals a JSONL evidence pack (SHA-256 plus session ID) and a Markdown report under `~/ZEEJ/evidence/` and `~/ZEEJ/reports/`. Export Report builds findings from the path hops plus the three Critical agents.
- **Headless smoke mode.** `cargo run -p agenthound -- --self-test` runs scan plus path plus queries plus report with no display and exits 0 on success.

## Requirements

- Node.js 24 and npm 10 (verified with Node v24.22.1 and npm 10.9.4)
- Rust 1.100.0 via rustup, with Cargo on your PATH
- Git
- Linux (Debian/Ubuntu) Tauri 2 system libraries for the desktop shell:

```sh
sudo apt-get update
sudo apt-get install -y build-essential libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libssl-dev
```

- macOS: Xcode Command Line Tools (`xcode-select --install`). Windows: the WebView2 runtime and the MSVC C++ build tools.
- A display for the GUI. On a headless machine use `--self-test` instead.

## Install

1. Clone the repository:

```sh
git clone https://github.com/<owner>/agenthound.git
cd agenthound
```

2. On Linux, install the Tauri system libraries from the Requirements section above.
3. Install the frontend dependencies:

```sh
npm install
```

4. Check the Rust toolchain is on your PATH:

```sh
cargo --version
```

If you installed Rust with rustup and Cargo is not found, add it for the session:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
```

## Run

1. Start the desktop app in dev mode (needs a display):

```sh
npm run tauri dev
```

What you should see: a 1440x900 window titled "AgentHound - Attack-Path Graph for AI Agents" with a KPI row (Total Agents 15, Critical Paths 1, Risk Score 92/100, Last Scan), a grouped agent inventory (Critical 3, High 5, Medium 7), the attack-path graph with the 3-hop critical path highlighted, a node inspector, a 7-day risk trend chart, the query library, and an evidence panel with SHA-256. Click a node to inspect it, run a query from the library, or isolate agent-email and re-scan to watch the critical path close.

2. Frontend only, without the desktop shell:

```sh
npm run dev
```

Then open http://localhost:1420 in a browser. Tauri commands will not work in this mode; it is for UI work only.

3. Production bundle:

```sh
npm run tauri build
```

The bundle is written under `src-tauri/target/release/bundle/`.

## Verify and test

```sh
cargo test -p agenthound        # 15 unit tests: scores, BFS, queries, isolation
cargo build -p agenthound       # debug binary
cargo run -p agenthound -- --self-test   # headless: scan + path + queries + report, exit 0

npm run typecheck               # tsc --noEmit
npm run build                   # tsc --noEmit + vite build into dist/
```

## Project structure

| Path | What it is |
| --- | --- |
| `src/` | React frontend: `App.tsx` (layout), `api.ts` (typed Tauri command wrappers), `main.tsx` (entry), `styles.css` (layout only) |
| `src-tauri/src/graph.rs` | Signal weights, BFS pathfinding, query library |
| `src-tauri/src/model.rs` | Fixture loading (embedded at compile time with `include_str!`), scoring, isolation state |
| `src-tauri/src/main.rs` | Tauri commands (`get_inventory`, `run_scan`, `run_pathfinding`, `run_query`, `isolate_agent`, `read_evidence_pack`, `export_report`) and `--self-test` headless mode |
| `src-tauri/tauri.conf.json` | App config: `com.zeej.agenthound`, 1440x900 window, `../dist` as frontend dist |
| `fixtures/` | Lab data, compiled into the binary: `agents.json` (15 lab agents), `graph.json` (15 nodes, 28 edges), `history.json` (24h and 7d risk history plus 7-day trend) |
| `crates/zeej-ui/` | Vendored shared ZEEJ design system (see below) |
| `Cargo.toml` | Workspace root: members are `src-tauri` and `crates/zeej-ui/rust` |

## Shared design system (vendored)

This repo is self-contained. The shared ZEEJ design system that the app used to import from the monorepo is vendored under `crates/zeej-ui/`:

- `crates/zeej-ui/src/` and `crates/zeej-ui/theme/` are the `@zeej/ui` React component library (21 components plus locked design tokens, light blue frosted-glass theme). The app depends on it by local path (`"@zeej/ui": "file:./crates/zeej-ui"` in `package.json`).
- `crates/zeej-ui/dist/` is the prebuilt library bundle (`zeej-ui.es.js`, `ui.css`, type declarations). It is committed on purpose: the app imports the built bundle, so no separate design-system build step is needed to build this repo.
- `crates/zeej-ui/rust/` is the `zeej-ui` Rust crate (shared project, evidence-pack, and report logic). The app depends on it by local path in `src-tauri/Cargo.toml`.

If you change a component or a token, rebuild the library bundle:

```sh
cd crates/zeej-ui
npm install
npm run build:lib
```

## Contributing

1. Fork the repository and create a branch for your change.
2. Keep the lab-only scope: no real agent registries, cloud accounts, or credentials. New fixtures go under `fixtures/` and must stay fictional.
3. Run `cargo test -p agenthound` and `npm run build` before opening a pull request.
4. Describe what you changed and what the tests cover.

## License

MIT. See [LICENSE](LICENSE).
