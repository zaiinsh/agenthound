import { invoke } from "@tauri-apps/api/core";

// Thin typed wrappers over the Rust Tauri commands (src-tauri/src/main.rs).
// Shapes mirror the serde structs in model.rs / graph.rs (camelCase).

export interface PermissionRow {
  resource: string;
  access: string;
  risk: string;
}

export interface ToolRef {
  name: string;
  detail: string;
}

export interface TimelineEvent {
  time: string;
  text: string;
}

export interface AgentScan {
  id: string;
  name: string;
  identity: string;
  scope: "production" | "staging" | string;
  entry: boolean;
  crownJewel: boolean;
  riskNote: string;
  signals: string[];
  score: number;
  score24hAgo: number;
  riskGroup: "Critical" | "High" | "Medium" | string;
  permissions: PermissionRow[];
  tools: ToolRef[];
  timeline: TimelineEvent[];
  mcpServers: string[];
  isolated: boolean;
}

export interface GraphNode {
  id: string;
  label: string;
  sub?: string;
  kind: "agent" | "tool" | "data" | "credential" | "target";
  x: number;
  y: number;
  critical?: boolean;
}

export interface GraphEdge {
  from: string;
  to: string;
  via: string;
  critical?: boolean;
}

export interface TrendPoint {
  label: string;
  value: number;
}

export interface Inventory {
  agents: AgentScan[];
  graph: { nodes: GraphNode[]; edges: GraphEdge[] };
  totalAgents: number;
  criticalPaths: number;
  criticalPathsPrev: number;
  overallScore: number;
  overall24hAgo: number;
  overall7dAgo: number;
  trend: TrendPoint[];
  trendAvg: number;
  trendPrevAvg: number;
  lastScan: string;
  scanDurationMs: number;
  model: string;
  counts: { critical: number; high: number; medium: number };
  entryAgents: string[];
  crownJewelId: string;
}

export interface PathHop {
  nodeId: string;
  label: string;
  kind: string;
  via: string | null;
  risk: number | null;
}

export interface PathResult {
  found: boolean;
  hops: number;
  entryId: string | null;
  targetId: string;
  targetLabel: string;
  nodes: PathHop[];
  summary: string;
}

export interface PathfindingResult {
  path: PathResult;
  sessionId: string;
  outcome: string;
  outcomeTone: string;
  evidenceFileName: string;
  evidenceSha256: string;
  evidenceSizeBytes: number;
  evidencePath: string;
  reportPath: string;
  labNote: string;
}

export interface QueryItem {
  id: string;
  label: string;
  via?: string | null;
}

export interface QueryResult {
  id: string;
  title: string;
  description: string;
  count: number;
  nodeIds: string[];
  edgePairs: [string, string][];
  items: QueryItem[];
}

export interface IsolateResult {
  agentId: string;
  isolated: boolean;
  criticalPaths: number;
  message: string;
}

export function getInventory(): Promise<Inventory> {
  return invoke<Inventory>("get_inventory");
}

export function runScan(): Promise<Inventory> {
  return invoke<Inventory>("run_scan");
}

export function runPathfinding(targetId: string): Promise<PathfindingResult> {
  return invoke<PathfindingResult>("run_pathfinding", { targetId });
}

export function runQuery(queryId: string): Promise<QueryResult> {
  return invoke<QueryResult>("run_query", { queryId });
}

export function isolateAgent(agentId: string): Promise<IsolateResult> {
  return invoke<IsolateResult>("isolate_agent", { agentId });
}

export function readEvidencePack(sessionId: string): Promise<string> {
  return invoke<string>("read_evidence_pack", { sessionId });
}

export function exportReport(pathTargets: string[]): Promise<string> {
  return invoke<string>("export_report", { pathTargets });
}

/** Human-readable size, e.g. 24100 → "23.5 KB". */
export function sizeLabel(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

/** +14.2 style percent change, one decimal. */
export function pctChange(now: number, before: number): number {
  if (before === 0) return 0;
  return Math.round(((now - before) / before) * 1000) / 10;
}
