import { useEffect, useMemo, useState } from "react";
import {
  AppShell,
  Button,
  Card,
  EmptyState,
  EvidencePanel,
  FilterChips,
  GraphCanvas,
  KpiCard,
  PadlockMark,
  SearchBar,
  SkeletonCard,
  StatusPill,
  StyledChart,
  ToastStack,
  TrendBadge,
  DataRow,
  riskLabel,
  riskTone,
  toggleChip,
  useToasts,
} from "@zeej/ui";
import {
  exportReport,
  getInventory,
  isolateAgent,
  pctChange,
  readEvidencePack,
  runPathfinding,
  runQuery,
  runScan,
  sizeLabel,
  type AgentScan,
  type Inventory,
  type PathfindingResult,
  type QueryResult,
} from "./api";
import "./styles.css";

// ---------------------------------------------------------------------------
// Query library (research §2.4) — the common attack-path questions.
// ---------------------------------------------------------------------------

const QUERIES = [
  { id: "shortest-path", title: "Shortest path to crown jewel", desc: "Fewest hops from any entry agent to agent-billing." },
  { id: "can-write-payment-api", title: "Who can write to payment-api?", desc: "Agents with WRITE on payment_api, or a path to it." },
  { id: "shared-credential", title: "Who shares the token-vault credential?", desc: "Every agent whose identity reads the shared vault." },
  { id: "external-egress", title: "Which agents can reach the internet?", desc: "Agents with an egress signal — the exfil surface." },
  { id: "poisoned-mcp", title: "Which agents use the poisoned MCP server?", desc: "Agents wired to mcp-payments, the MCPGhost cross-link." },
];

const RISK_CHIPS = [
  { id: "all", label: "All" },
  { id: "Critical", label: "Critical" },
  { id: "High", label: "High" },
  { id: "Medium", label: "Medium" },
];

const SCOPE_CHIPS = [
  { id: "all", label: "All scopes" },
  { id: "production", label: "Production" },
  { id: "staging", label: "Staging" },
];

function groupDot(group: string): string {
  return group === "Critical" ? "#DC2626" : group === "High" ? "#D97706" : "#2563EB";
}

function permRiskColor(risk: string): string {
  return risk === "Critical" ? "#DC2626" : risk === "High" ? "#D97706" : risk === "Medium" ? "#2563EB" : "#64748B";
}

export default function App() {
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [riskFilters, setRiskFilters] = useState<string[]>(["all"]);
  const [scopeFilters, setScopeFilters] = useState<string[]>(["all"]);
  const [selectedId, setSelectedId] = useState("agent-billing");
  const [pathfinding, setPathfinding] = useState<PathfindingResult | null>(null);
  const [activeQuery, setActiveQuery] = useState<QueryResult | null>(null);
  const [querying, setQuerying] = useState(false);
  const [findingPath, setFindingPath] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [isolating, setIsolating] = useState(false);
  const [reportTargets, setReportTargets] = useState<string[]>([]);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const { toasts, push, dismiss } = useToasts();

  // ROUND 14: the initial load used to chain getInventory() ->
  // runPathfinding() in one promise, so ANY failure in the auto-run
  // (e.g. evidence sealing failing when the guest's RAM-backed overlay
  // is full) replaced the whole UI with the error card — the graph was
  // lost even though the inventory had loaded fine. Now only a
  // getInventory() failure blanks the UI; an auto-run failure is a toast
  // and the graph stays up (the Evidence card shows its empty state).
  // A 30s timeout also bounds the load: if the backend never answers,
  // the user gets an error card with Retry instead of a skeleton forever.
  useEffect(() => {
    let cancelled = false;
    const timeout = new Promise<never>((_, reject) =>
      setTimeout(
        () => reject(new Error("Timed out loading the lab inventory (30s) — the backend did not answer.")),
        30000,
      ),
    );
    Promise.race([getInventory(), timeout])
      .then((inv) => {
        if (cancelled) return;
        setInventory(inv);
        // Auto-run pathfinding to the crown jewel so the graph opens with
        // the critical path highlighted, exactly like the v4 mockup.
        runPathfinding(inv.crownJewelId)
          .then((pf) => {
            if (!cancelled) setPathfinding(pf);
          })
          .catch((e) => {
            if (!cancelled) push("error", `Pathfinding failed: ${String(e)} — graph shown without the highlighted path.`);
          });
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [loadAttempt]);

  const selectedAgent: AgentScan | undefined = useMemo(
    () => inventory?.agents.find((a) => a.id === selectedId),
    [inventory, selectedId],
  );

  const selectedNode = useMemo(
    () => inventory?.graph.nodes.find((n) => n.id === selectedId),
    [inventory, selectedId],
  );

  const visibleAgents = useMemo(() => {
    if (!inventory) return [];
    const q = query.trim().toLowerCase();
    return inventory.agents.filter((a) => {
      if (q && !`${a.id} ${a.name} ${a.identity} ${a.riskNote}`.toLowerCase().includes(q)) return false;
      if (!riskFilters.includes("all") && !riskFilters.includes(a.riskGroup)) return false;
      if (!scopeFilters.includes("all") && !scopeFilters.includes(a.scope)) return false;
      return true;
    });
  }, [inventory, query, riskFilters, scopeFilters]);

  // Graph highlight: the active query wins; otherwise the critical path.
  const graphNodes = useMemo(() => {
    if (!inventory) return [];
    const onPath = new Set(pathfinding?.path.nodes.map((n) => n.nodeId) ?? []);
    const onQuery = new Set(activeQuery?.nodeIds ?? []);
    return inventory.graph.nodes.map((n) => ({
      id: n.id,
      label: n.label,
      sub: n.sub,
      kind: n.kind,
      x: n.x,
      y: n.y,
      critical: activeQuery ? onQuery.has(n.id) : n.critical || onPath.has(n.id),
    }));
  }, [inventory, pathfinding, activeQuery]);

  const graphEdges = useMemo(() => {
    if (!inventory) return [];
    const pathPairs = new Set<string>();
    const nodes = pathfinding?.path.nodes ?? [];
    for (let i = 1; i < nodes.length; i++) {
      pathPairs.add(`${nodes[i - 1]?.nodeId}->${nodes[i]?.nodeId}`);
    }
    const queryPairs = new Set((activeQuery?.edgePairs ?? []).map(([f, t]) => `${f}->${t}`));
    return inventory.graph.edges.map((e) => ({
      from: e.from,
      to: e.to,
      critical: activeQuery ? queryPairs.has(`${e.from}->${e.to}`) : e.critical || pathPairs.has(`${e.from}->${e.to}`),
    }));
  }, [inventory, pathfinding, activeQuery]);

  async function onScanNow() {
    setScanning(true);
    try {
      const inv = await runScan();
      setInventory(inv);
      const pf = await runPathfinding(inv.crownJewelId);
      setPathfinding(pf);
      setActiveQuery(null);
      push(
        "success",
        `Scan complete — ${inv.totalAgents} agents, ${inv.criticalPaths} critical path(s), overall risk ${inv.overallScore}/100.`,
      );
    } catch (e) {
      push("error", `Scan failed: ${String(e)}`);
    } finally {
      setScanning(false);
    }
  }

  async function onFindPath(targetId: string) {
    setFindingPath(true);
    try {
      const pf = await runPathfinding(targetId);
      setPathfinding(pf);
      setActiveQuery(null);
      push("success", pf.path.found ? `Path found — ${pf.path.hops} hops: ${pf.path.summary}` : "No path — the critical path is closed.");
    } catch (e) {
      push("error", `Pathfinding failed: ${String(e)}`);
    } finally {
      setFindingPath(false);
    }
  }

  async function onRunQuery(queryId: string) {
    setQuerying(true);
    try {
      const result = await runQuery(queryId);
      setActiveQuery(result);
      push("success", `${result.title} — ${result.count} match(es) highlighted on the graph.`);
    } catch (e) {
      push("error", `Query failed: ${String(e)}`);
    } finally {
      setQuerying(false);
    }
  }

  async function onIsolate() {
    if (!selectedAgent || selectedAgent.isolated) return;
    setIsolating(true);
    try {
      const result = await isolateAgent(selectedAgent.id);
      const inv = await runScan();
      setInventory(inv);
      const pf = await runPathfinding(inv.crownJewelId);
      setPathfinding(pf);
      setActiveQuery(null);
      push(result.criticalPaths === 0 ? "success" : "info", result.message);
    } catch (e) {
      push("error", `Isolate failed: ${String(e)}`);
    } finally {
      setIsolating(false);
    }
  }

  function onToggleReportTarget(agentId: string) {
    setReportTargets((ids) =>
      ids.includes(agentId) ? ids.filter((i) => i !== agentId) : [...ids, agentId],
    );
  }

  async function onExportReport() {
    try {
      const path = await exportReport(reportTargets);
      push("success", `Report exported — ${path}`);
    } catch (e) {
      push("error", `Export failed: ${String(e)}`);
    }
  }

  async function onDownloadEvidence() {
    if (!pathfinding) return;
    try {
      const text = await readEvidencePack(pathfinding.sessionId);
      const blob = new Blob([text], { type: "application/jsonl" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = pathfinding.evidenceFileName;
      a.click();
      URL.revokeObjectURL(url);
      push("success", `Evidence downloaded — ${pathfinding.evidenceFileName} (SHA-256 verified at seal time).`);
    } catch (e) {
      push("error", `Download failed: ${String(e)}`);
    }
  }

  if (error) {
    return (
      <AppShell name="AgentHound" version="Attack-Path Graph for AI Agents · v2.1.0" logo={<PadlockMark />}>
        <Card title="Could not load the lab inventory">
          <p>{error}</p>
          <p>Run the app through Tauri (`npm run tauri -- dev`) — the Rust backend serves the fixture inventory.</p>
          <Button
            variant="primary"
            size={36}
            onClick={() => {
              setError(null);
              setLoadAttempt((n) => n + 1);
            }}
          >
            Retry
          </Button>
        </Card>
      </AppShell>
    );
  }
  if (!inventory) {
    return (
      <AppShell name="AgentHound" version="Attack-Path Graph for AI Agents · v2.1.0" logo={<PadlockMark />}>
        <SkeletonCard />
        <SkeletonCard />
      </AppShell>
    );
  }

  const trendPct = pctChange(inventory.overallScore, inventory.overall24hAgo);
  const trendAvgPct = pctChange(inventory.trendAvg, inventory.trendPrevAvg);
  const pathPct = pctChange(inventory.criticalPaths, inventory.criticalPathsPrev);
  const lastScanTime = inventory.lastScan.slice(11, 19);
  const pathSummary = pathfinding?.path.summary ?? "";
  const inReport = selectedAgent ? reportTargets.includes(selectedAgent.id) : false;

  // Risk gauge ring for the inspector (score / 100 around a 54px circle).
  const gaugeR = 26;
  const gaugeC = 2 * Math.PI * gaugeR;
  const gaugeOff = gaugeC * (1 - (selectedAgent?.score ?? 0) / 100);

  return (
    <AppShell
      name="AgentHound"
      version="Attack-Path Graph for AI Agents · v2.1.0"
      logo={<PadlockMark />}
      status={<StatusPill tone="active" label="Live Scan · Active" />}
      statusChip={`${inventory.totalAgents} Agents · ${inventory.criticalPaths} Critical Path${inventory.criticalPaths === 1 ? "" : "s"}`}
      searchPlaceholder="Search agents, tools, permissions…"
      onSearch={setQuery}
      actions={
        <>
          <Button variant="ghost" size={36} icon="◎" onClick={onScanNow} disabled={scanning}>
            {scanning ? "Scanning…" : "Run Scan"}
          </Button>
          <Button variant="ghost" size={36} icon="↓" onClick={onExportReport}>
            Export
          </Button>
          <Button variant="primary" size={36} icon="↻" onClick={() => void onFindPath(inventory.crownJewelId)} disabled={findingPath}>
            {findingPath ? "Finding…" : "Find Path"}
          </Button>
        </>
      }
      statusBar={
        <>
          <span>🔒 ZEEJ OS · Locked · Secure Enclave Enabled</span>
          <span className="spacer" />
          <span>
            Last scan: {inventory.lastScan.replace("T", " ").replace("Z", " UTC")} · Model {inventory.model} · Lab fixtures only
          </span>
          <span className="spacer" />
          <span>● Telemetry: ON</span>
          <span>🛡 Compliance: SOC2 · ISO27001</span>
        </>
      }
    >
      <ToastStack toasts={toasts} onDismiss={dismiss} />

      {/* KPI header row */}
      <div className="zeej-kpi-row">
        <KpiCard label="Total Agents" value={String(inventory.totalAgents)} sub="12 production · 3 staging" />
        <KpiCard
          label="Critical Paths"
          value={String(inventory.criticalPaths)}
          sub={inventory.criticalPaths > 0 ? "3 hops · agent-email → agent-billing" : "Closed — no entry reaches the crown jewel"}
          trend={{ value: pathPct, period: "vs 7d" }}
        />
        <KpiCard
          label="Risk Score"
          value={`${inventory.overallScore}/100`}
          accentValue
          sub={`Status: ${riskLabel(inventory.overallScore)}`}
          trend={{ value: trendPct, period: "vs 24h" }}
        />
        <KpiCard label="Last Scan" value={lastScanTime} sub={`Duration ${inventory.scanDurationMs} ms · ${inventory.model}`} />
      </div>

      <div className="zeej-grid-3">
        {/* Left — agent inventory + query library */}
        <div className="ah-col">
          <Card title="Agent Inventory" headerAction={<span className="ah-count">{inventory.totalAgents} Agents</span>} sub="Lab fixtures only — no real agents">
            <SearchBar placeholder="Search agents…" value={query} onChange={(e) => setQuery(e.target.value)} onClear={() => setQuery("")} />
            <div style={{ marginTop: 8 }}>
              <FilterChips chips={RISK_CHIPS} active={riskFilters} onToggle={(id) => setRiskFilters(toggleChip(riskFilters, id))} />
            </div>
            <div style={{ marginTop: 8 }}>
              <FilterChips chips={SCOPE_CHIPS} active={scopeFilters} onToggle={(id) => setScopeFilters(toggleChip(scopeFilters, id, true))} single />
            </div>
            <div style={{ marginTop: 8 }}>
              {(["Critical", "High", "Medium"] as const).map((group) => {
                const members = visibleAgents.filter((a) => a.riskGroup === group);
                if (members.length === 0) return null;
                return (
                  <div key={group}>
                    <div className="ah-group">
                      <span className="ah-dot" style={{ background: groupDot(group) }} />
                      {group} · {members.length}
                    </div>
                    {members.map((a) => (
                      <DataRow
                        key={a.id}
                        icon={a.crownJewel ? "🛡" : a.entry ? "🚪" : "👤"}
                        name={a.id}
                        sub={`${a.identity} · ${a.scope}${a.isolated ? " · isolated" : ""}`}
                        pill={{ tone: riskTone(a.score), label: `${riskLabel(a.score)} Risk` }}
                        value={a.score}
                        onClick={() => setSelectedId(a.id)}
                        selected={a.id === selectedId}
                      />
                    ))}
                  </div>
                );
              })}
              {visibleAgents.length === 0 ? <EmptyState title="No agents match" description="Clear the search or filters to see the full lab inventory." /> : null}
            </div>
          </Card>

          <Card title="Query Library" sub="Pre-built attack-path questions — click to highlight the graph">
            {QUERIES.map((q) => (
              <div key={q.id} className="ah-query" onClick={() => void onRunQuery(q.id)}>
                <div className="ah-query-title">
                  {q.title}
                  {activeQuery?.id === q.id ? <span className="ah-query-active">● {activeQuery.count} match(es)</span> : null}
                </div>
                <div className="ah-query-desc">{q.desc}</div>
              </div>
            ))}
            {activeQuery ? (
              <div style={{ marginTop: 8 }}>
                <Button variant="ghost" size={32} onClick={() => setActiveQuery(null)}>
                  Clear query — back to critical path
                </Button>
                <div className="ah-query-items">
                  {activeQuery.items.slice(0, 8).map((item) => (
                    <div key={item.id} className="ah-query-item" onClick={() => setSelectedId(item.id)}>
                      {item.label}
                      {item.via ? <span className="ah-query-via"> · {item.via}</span> : null}
                    </div>
                  ))}
                </div>
              </div>
            ) : null}
            {querying ? <p className="ah-note">Running query…</p> : null}
          </Card>
        </div>

        {/* Centre — attack-path graph + risk trend */}
        <div className="ah-col">
          <Card
            title="Attack Path Graph"
            sub={activeQuery ? `${activeQuery.title} — ${activeQuery.count} match(es) highlighted` : pathSummary || "Critical path from the entry agents to the crown jewel"}
            headerAction={
              <Button variant="ghost" size={32} icon="→" onClick={() => void onFindPath(selectedAgent ? selectedAgent.id : inventory.crownJewelId)} disabled={findingPath}>
                Path to selected
              </Button>
            }
          >
            <GraphCanvas nodes={graphNodes} edges={graphEdges} selectedId={selectedId} onSelect={setSelectedId} height={400} />
            <div className="ah-path-line">
              {pathfinding?.path.found ? (
                <>
                  <strong>{pathfinding.path.hops} hops</strong> · {pathfinding.path.summary}
                </>
              ) : (
                "No path — the critical path is closed."
              )}
              {activeQuery ? <span className="ah-note"> · query highlight active</span> : null}
            </div>
          </Card>

          <Card
            title="Risk Trend"
            sub="Overall risk, last 7 days · lab fixtures"
            headerAction={
              <span className="ah-kpi-head">
                Avg Risk <strong>{inventory.trendAvg.toFixed(1)}</strong>{" "}
                <TrendBadge trend={{ value: trendAvgPct, period: "vs prev 7d" }} invert={false} />
              </span>
            }
          >
            <StyledChart
              data={inventory.trend}
              height={150}
              formatValue={(v) => `${Math.round(v)}`}
              formatTooltip={(p) => `${p.label} · ${p.value} · ${pctChange(p.value, inventory.overall24hAgo) >= 0 ? "+" : ""}${pctChange(p.value, inventory.overall24hAgo)}% vs 24h ago`}
            />
            <div className="ah-trend-foot">
              <span>7d ago: {inventory.overall7dAgo}/100</span>
              <span>24h ago: {inventory.overall24hAgo}/100</span>
              <span>Today: {inventory.overallScore}/100</span>
            </div>
          </Card>

          <Card title="Pathfinding Evidence" sub="BFS pathfinding seals an evidence pack + Markdown report under ~/ZEEJ/">
            {pathfinding ? (
              <EvidencePanel
                outcome={pathfinding.outcome}
                outcomeTone={pathfinding.outcomeTone as "success" | "danger" | "warning" | "info"}
                sessionId={pathfinding.sessionId}
                fileName={pathfinding.evidenceFileName}
                sha256={pathfinding.evidenceSha256}
                sizeLabel={sizeLabel(pathfinding.evidenceSizeBytes)}
                onDownload={onDownloadEvidence}
              >
                <p className="ah-note">{pathfinding.labNote}</p>
                <p className="ah-mono">
                  Report: {pathfinding.reportPath}
                  <br />
                  Evidence: {pathfinding.evidencePath}
                </p>
              </EvidencePanel>
            ) : (
              <EmptyState
                title="No pathfinding run yet"
                description="Run Find Path to compute the shortest entry → crown-jewel path and seal the evidence pack."
              />
            )}
          </Card>
        </div>

        {/* Right — node inspector */}
        <div className="ah-col">
          {selectedAgent ? (
            <Card title="Node Inspector" sub={selectedAgent.crownJewel ? "Crown jewel — the high-value target agent" : selectedAgent.entry ? "Entry agent — where an attacker gets in" : "Agent node"}>
              <div className="ah-inspector-head">
                <svg className="ah-gauge" width="64" height="64" viewBox="0 0 64 64">
                  <circle cx="32" cy="32" r={gaugeR} fill="none" stroke="#E2E8F0" strokeWidth="6" />
                  <circle
                    cx="32"
                    cy="32"
                    r={gaugeR}
                    fill="none"
                    stroke={groupDot(selectedAgent.riskGroup)}
                    strokeWidth="6"
                    strokeLinecap="round"
                    strokeDasharray={gaugeC.toFixed(1)}
                    strokeDashoffset={gaugeOff.toFixed(1)}
                    transform="rotate(-90 32 32)"
                  />
                  <text x="32" y="36" textAnchor="middle" className="ah-gauge-num">
                    {selectedAgent.score}
                  </text>
                </svg>
                <div>
                  <div className="ah-inspector-name">{selectedAgent.id}</div>
                  <div className="ah-inspector-sub">
                    {selectedAgent.identity} · {selectedAgent.scope}
                  </div>
                  <div className="ah-pills">
                    <StatusPill tone={riskTone(selectedAgent.score)} label={`${selectedAgent.riskGroup} Risk`} />
                    {selectedAgent.crownJewel ? <StatusPill tone="critical" label="Crown Jewel" /> : null}
                    {selectedAgent.entry ? <StatusPill tone="warning" label="Entry Point" /> : null}
                    {selectedAgent.isolated ? <StatusPill tone="info" label="Isolated" /> : null}
                  </div>
                </div>
              </div>
              <p className="ah-risk-note">{selectedAgent.riskNote}</p>

              <div className="zeej-label" style={{ marginTop: 16 }}>
                Permissions
              </div>
              <table className="ah-perm-table">
                <thead>
                  <tr>
                    <th>Resource</th>
                    <th>Access</th>
                    <th>Risk</th>
                  </tr>
                </thead>
                <tbody>
                  {selectedAgent.permissions.map((perm) => (
                    <tr key={`${perm.resource}-${perm.access}`}>
                      <td>{perm.resource}</td>
                      <td>{perm.access}</td>
                      <td>
                        <span className="ah-perm-risk" style={{ color: permRiskColor(perm.risk) }}>
                          {perm.risk}
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>

              <div className="zeej-label" style={{ marginTop: 16 }}>
                Tools it can call
              </div>
              <div className="ah-chips">
                {selectedAgent.tools.map((t) => (
                  <span key={t.name} className="ah-chip" title={t.detail}>
                    {t.name}
                  </span>
                ))}
              </div>
              {selectedAgent.mcpServers.length > 0 ? (
                <p className="ah-note">
                  MCP servers: {selectedAgent.mcpServers.join(", ")}
                  {selectedAgent.mcpServers.includes("mcp-payments") ? " — the poisoned server from MCPGhost." : ""}
                </p>
              ) : null}

              <div className="zeej-label" style={{ marginTop: 16 }}>
                Timeline
              </div>
              <div className="ah-timeline">
                {selectedAgent.timeline.map((ev) => (
                  <div key={ev.time} className="ah-timeline-row">
                    <span className="ah-timeline-time">{ev.time}</span>
                    <span>{ev.text}</span>
                  </div>
                ))}
              </div>

              <div className="ah-inspector-actions">
                <Button variant="primary" size={36} onClick={() => void onIsolate()} disabled={isolating || selectedAgent.isolated}>
                  {selectedAgent.isolated ? "Isolated ✓" : isolating ? "Isolating…" : "Isolate Agent"}
                </Button>
                <Button variant="ghost" size={36} onClick={() => onToggleReportTarget(selectedAgent.id)}>
                  {inReport ? "Remove from Report" : "Add to Report"}
                </Button>
              </div>
              <p className="ah-note">
                Isolating removes the agent from pathfinding — re-scan to confirm the critical path closes.
                {inReport ? " This agent is in the export list." : ""}
              </p>
            </Card>
          ) : selectedNode ? (
            <Card title="Node Inspector" sub="Infrastructure node — not an agent">
              <div className="ah-inspector-name">{selectedNode.label}</div>
              <div className="ah-inspector-sub">
                {selectedNode.kind} · {selectedNode.sub ?? "—"}
              </div>
              <p className="ah-note" style={{ marginTop: 8 }}>
                {inventory.graph.edges.filter((e) => e.from === selectedNode.id).length} outgoing edge(s) ·{" "}
                {inventory.graph.edges.filter((e) => e.to === selectedNode.id).length} incoming edge(s)
              </p>
              <div className="zeej-label" style={{ marginTop: 16 }}>
                Edges
              </div>
              <div className="ah-node-edges">
                {inventory.graph.edges
                  .filter((e) => e.from === selectedNode.id || e.to === selectedNode.id)
                  .map((e) => (
                    <div key={`${e.from}->${e.to}`} className="ah-node-edge">
                      {e.from} → {e.to} <span className="ah-query-via">· {e.via}</span>
                    </div>
                  ))}
              </div>
              <p className="ah-note" style={{ marginTop: 12 }}>
                Infrastructure nodes carry no risk score and cannot be isolated — isolate the agents that reach them instead.
              </p>
            </Card>
          ) : (
            <Card title="Node Inspector" sub="Click any node in the graph to inspect it">
              <EmptyState title="Nothing selected" description="Click a node in the graph to inspect it." />
            </Card>
          )}
        </div>
      </div>
    </AppShell>
  );
}
