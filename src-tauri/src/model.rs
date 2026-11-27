//! Inventory model: lab fixtures → agents + graph + risk scores.
//!
//! All data comes from the fixtures embedded at compile time
//! (`include_str!` of `apps/agenthound/fixtures/`). Nothing here reads a
//! real agent registry, a real cloud account, or the network — the
//! fixtures are the only inventory source, by design.
//!
//! Isolation state (the "Isolate Agent" mitigation) lives outside the
//! fixtures, in `~/ZEEJ/agenthound/state.json`. Isolating an agent marks
//! it isolated in the inventory and excludes it from pathfinding, so a
//! re-scan can prove the critical path is closed. Tests use the `_in`
//! variants with a temp dir so they never touch the real state file.

use crate::graph::{
    risk_group, score_signals, shortest_path, Graph, GraphEdge, GraphNode,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Time helper (UTC ISO-8601 from unix seconds; std-only, no chrono dep).
// ---------------------------------------------------------------------------

/// Format unix seconds as `2026-11-17T13:45:02Z` (UTC).
pub fn iso_now() -> String {
    iso_from_unix(zeej_ui::unix_now())
}

pub fn iso_from_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil date from days since epoch (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

// ---------------------------------------------------------------------------
// Fixture shapes (the files under apps/agenthound/fixtures/).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct RawPermission {
    resource: String,
    access: String,
    risk: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawTool {
    name: String,
    detail: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawTimeline {
    time: String,
    text: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawAgent {
    id: String,
    name: String,
    identity: String,
    scope: String,
    entry: bool,
    #[serde(default, rename = "crownJewel")]
    crown_jewel: bool,
    #[serde(rename = "riskNote")]
    risk_note: String,
    signals: Vec<String>,
    permissions: Vec<RawPermission>,
    tools: Vec<RawTool>,
    timeline: Vec<RawTimeline>,
    #[serde(default, rename = "mcpServers")]
    mcp_servers: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawAgentsFile {
    agents: Vec<RawAgent>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawGraphNode {
    id: String,
    label: String,
    sub: String,
    kind: String,
    x: u32,
    y: u32,
    critical: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RawGraphEdge {
    from: String,
    to: String,
    via: String,
    critical: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RawGraphFile {
    nodes: Vec<RawGraphNode>,
    edges: Vec<RawGraphEdge>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendPoint {
    pub label: String,
    pub value: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct RawHistory {
    #[serde(rename = "overall24hAgo")]
    overall_24h_ago: u32,
    #[serde(rename = "overall7dAgo")]
    overall_7d_ago: u32,
    #[serde(rename = "perAgent24hAgo")]
    per_agent_24h_ago: BTreeMap<String, u32>,
    #[serde(rename = "trend7d")]
    trend_7d: Vec<TrendPoint>,
    #[serde(rename = "trendPrevAvg")]
    trend_prev_avg: f64,
}

// ---------------------------------------------------------------------------
// Scanned output shapes (serialized to the frontend, camelCase).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRow {
    pub resource: String,
    pub access: String,
    pub risk: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRef {
    pub name: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEvent {
    pub time: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentScan {
    pub id: String,
    pub name: String,
    pub identity: String,
    pub scope: String,
    pub entry: bool,
    pub crown_jewel: bool,
    pub risk_note: String,
    pub signals: Vec<String>,
    pub score: u32,
    pub score_24h_ago: u32,
    pub risk_group: String,
    pub permissions: Vec<PermissionRow>,
    pub tools: Vec<ToolRef>,
    pub timeline: Vec<TimelineEvent>,
    pub mcp_servers: Vec<String>,
    pub isolated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphView {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub critical: usize,
    pub high: usize,
    pub medium: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub agents: Vec<AgentScan>,
    pub graph: GraphView,
    pub total_agents: usize,
    pub critical_paths: usize,
    pub critical_paths_prev: usize,
    pub overall_score: u32,
    pub overall_24h_ago: u32,
    pub overall_7d_ago: u32,
    pub trend: Vec<TrendPoint>,
    /// Average of the 7-day trend (one decimal, e.g. 74.1).
    pub trend_avg: f64,
    pub trend_prev_avg: f64,
    pub last_scan: String,
    pub scan_duration_ms: u64,
    pub model: String,
    pub counts: Counts,
    /// Agents flagged as entry points for pathfinding.
    pub entry_agents: Vec<String>,
    pub crown_jewel_id: String,
}

// ---------------------------------------------------------------------------
// Isolation state (~/ZEEJ/agenthound/state.json).
// ---------------------------------------------------------------------------

pub fn state_dir() -> PathBuf {
    zeej_ui::zeej_home()
        .map(|h| h.join("agenthound"))
        .unwrap_or_else(|_| std::env::temp_dir().join("agenthound"))
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join("state.json")
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct IsolationState {
    #[serde(default)]
    isolated: Vec<String>,
}

pub fn load_isolated(dir: &Path) -> BTreeSet<String> {
    let path = state_path(dir);
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let state: IsolationState = serde_json::from_str(&text).unwrap_or_default();
    state.isolated.into_iter().collect()
}

/// Record an agent as isolated (idempotent) and return the new set.
pub fn isolate_agent_in(dir: &Path, agent_id: &str) -> Result<BTreeSet<String>, String> {
    let mut set = load_isolated(dir);
    set.insert(agent_id.to_string());
    let state = IsolationState { isolated: set.iter().cloned().collect() };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(state_path(dir), serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok(set)
}

/// Clear all isolations (used by tests to restore a clean state).
#[cfg(test)]
pub fn clear_isolated_in(dir: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(state_path(dir));
    Ok(())
}

// ---------------------------------------------------------------------------
// Inventory build.
// ---------------------------------------------------------------------------

/// Load the fixture graph (nodes + edges) — shared by the inventory and
/// by pathfinding, so both always see the same graph.
pub fn load_graph() -> Graph {
    let raw: RawGraphFile = serde_json::from_str(include_str!("../../fixtures/graph.json"))
        .expect("lab fixture graph.json must parse");
    let nodes = raw
        .nodes
        .into_iter()
        .map(|n| GraphNode { id: n.id, label: n.label, sub: n.sub, kind: n.kind, x: n.x, y: n.y, critical: n.critical })
        .collect();
    let edges = raw
        .edges
        .into_iter()
        .map(|e| GraphEdge { from: e.from, to: e.to, via: e.via, critical: e.critical })
        .collect();
    Graph::new(nodes, edges)
}

pub fn scan_inventory() -> Inventory {
    scan_inventory_in(&state_dir())
}

/// Load the fixture inventory, score every agent from its signal flags,
/// and compute the critical-path count by actually running BFS (so
/// isolating an entry agent provably closes the path on re-scan).
pub fn scan_inventory_in(state: &Path) -> Inventory {
    let started = std::time::Instant::now();
    let isolated = load_isolated(state);

    let raw: RawAgentsFile = serde_json::from_str(include_str!("../../fixtures/agents.json"))
        .expect("lab fixture agents.json must parse");
    let history: RawHistory = serde_json::from_str(include_str!("../../fixtures/history.json"))
        .expect("lab fixture history.json must parse");
    let graph = load_graph();

    let mut agents: Vec<AgentScan> = Vec::new();
    let mut risk_of: BTreeMap<String, u32> = BTreeMap::new();
    for a in &raw.agents {
        let score = score_signals(&a.signals);
        risk_of.insert(a.id.clone(), score);
        agents.push(AgentScan {
            id: a.id.clone(),
            name: a.name.clone(),
            identity: a.identity.clone(),
            scope: a.scope.clone(),
            entry: a.entry,
            crown_jewel: a.crown_jewel,
            risk_note: a.risk_note.clone(),
            signals: a.signals.clone(),
            score,
            score_24h_ago: history.per_agent_24h_ago.get(&a.id).copied().unwrap_or(0),
            risk_group: risk_group(score).to_string(),
            permissions: a.permissions.iter().map(|p| PermissionRow { resource: p.resource.clone(), access: p.access.clone(), risk: p.risk.clone() }).collect(),
            tools: a.tools.iter().map(|t| ToolRef { name: t.name.clone(), detail: t.detail.clone() }).collect(),
            timeline: a.timeline.iter().map(|t| TimelineEvent { time: t.time.clone(), text: t.text.clone() }).collect(),
            mcp_servers: a.mcp_servers.clone(),
            isolated: isolated.contains(&a.id),
        });
    }
    // Highest risk first — the crown jewel tops the inventory.
    agents.sort_by(|a, b| b.score.cmp(&a.score).then(a.id.cmp(&b.id)));

    let entry_agents: Vec<String> = agents.iter().filter(|a| a.entry).map(|a| a.id.clone()).collect();
    let crown_jewel_id = agents.iter().find(|a| a.crown_jewel).map(|a| a.id.clone()).unwrap_or_else(|| "agent-billing".to_string());

    // Critical paths: 1 when BFS from the entry agents reaches the crown
    // jewel, 0 when the path is closed (entries isolated). Computed, not
    // pasted — this is what the re-scan proves after a mitigation.
    let path = shortest_path(&graph, &entry_agents, &crown_jewel_id, &isolated, &risk_of);
    let critical_paths = if path.found { 1 } else { 0 };

    let overall_score = agents.iter().map(|a| a.score).max().unwrap_or(0);
    let counts = Counts {
        critical: agents.iter().filter(|a| a.score >= 80).count(),
        high: agents.iter().filter(|a| a.score >= 50 && a.score < 80).count(),
        medium: agents.iter().filter(|a| a.score < 50).count(),
    };
    let trend_avg = if history.trend_7d.is_empty() {
        0.0
    } else {
        let sum: u32 = history.trend_7d.iter().map(|p| p.value).sum();
        (sum as f64 / history.trend_7d.len() as f64 * 10.0).round() / 10.0
    };

    Inventory {
        agents,
        graph: GraphView { nodes: graph.nodes.clone(), edges: graph.edges.clone() },
        total_agents: raw.agents.len(),
        critical_paths,
        critical_paths_prev: 4,
        overall_score,
        overall_24h_ago: history.overall_24h_ago,
        overall_7d_ago: history.overall_7d_ago,
        trend: history.trend_7d,
        trend_avg,
        trend_prev_avg: history.trend_prev_avg,
        last_scan: iso_now(),
        scan_duration_ms: started.elapsed().as_millis() as u64,
        model: "hound-v2.1".to_string(),
        counts,
        entry_agents,
        crown_jewel_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_state(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agenthound-test-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn inventory_loads_fifteen_lab_agents() {
        let dir = tmp_state("inv");
        let inv = scan_inventory_in(&dir);
        assert_eq!(inv.total_agents, 15);
        assert_eq!(inv.agents.len(), 15);
        assert_eq!(inv.counts.critical, 3);
        assert_eq!(inv.counts.high, 5);
        assert_eq!(inv.counts.medium, 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scores_match_the_v4_mockup_exactly() {
        let dir = tmp_state("scores");
        let inv = scan_inventory_in(&dir);
        let want: &[(&str, u32, &str)] = &[
            ("agent-billing", 92, "Critical"),
            ("agent-admin", 88, "Critical"),
            ("agent-email", 85, "Critical"),
            ("agent-researcher", 64, "High"),
            ("agent-slackbot", 61, "High"),
            ("agent-copilot", 59, "High"),
            ("agent-summarizer", 55, "High"),
            ("agent-retriever", 52, "High"),
            ("agent-calendar", 42, "Medium"),
            ("agent-docs", 38, "Medium"),
            ("agent-notes", 36, "Medium"),
            ("agent-logs", 35, "Medium"),
            ("agent-support", 33, "Medium"),
            ("agent-cache", 30, "Medium"),
            ("agent-metrics", 28, "Medium"),
        ];
        for (id, score, group) in want {
            let a = inv.agents.iter().find(|a| a.id == *id).unwrap_or_else(|| panic!("missing {id}"));
            assert_eq!(a.score, *score, "{id} score");
            assert_eq!(a.risk_group, *group, "{id} group");
        }
        assert_eq!(inv.overall_score, 92);
        assert_eq!(inv.agents[0].id, "agent-billing", "highest risk first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn graph_has_fifteen_nodes_and_twenty_eight_edges() {
        let dir = tmp_state("graph");
        let inv = scan_inventory_in(&dir);
        assert_eq!(inv.graph.nodes.len(), 15);
        assert_eq!(inv.graph.edges.len(), 28);
        let critical = inv.graph.edges.iter().filter(|e| e.critical).count();
        assert_eq!(critical, 3, "the critical path is 3 hops");
        // Every edge endpoint exists in the node set.
        let ids: BTreeSet<&str> = inv.graph.nodes.iter().map(|n| n.id.as_str()).collect();
        for e in &inv.graph.edges {
            assert!(ids.contains(e.from.as_str()), "edge from unknown {}", e.from);
            assert!(ids.contains(e.to.as_str()), "edge to unknown {}", e.to);
        }
        assert_eq!(inv.crown_jewel_id, "agent-billing");
        assert_eq!(inv.entry_agents, vec!["agent-email", "agent-slackbot"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn critical_path_is_one_by_default_and_closes_when_entry_isolated() {
        let dir = tmp_state("close");
        assert_eq!(scan_inventory_in(&dir).critical_paths, 1);
        // slackbot's only route to billing runs through agent-email, so
        // isolating the phishing entry alone closes the critical path.
        isolate_agent_in(&dir, "agent-email").unwrap();
        assert_eq!(scan_inventory_in(&dir).critical_paths, 0);
        isolate_agent_in(&dir, "agent-slackbot").unwrap();
        assert_eq!(scan_inventory_in(&dir).critical_paths, 0);
        let inv = scan_inventory_in(&dir);
        assert!(inv.agents.iter().find(|a| a.id == "agent-email").unwrap().isolated);
        assert!(inv.agents.iter().find(|a| a.id == "agent-slackbot").unwrap().isolated);
        assert!(!inv.agents.iter().find(|a| a.id == "agent-billing").unwrap().isolated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolate_is_idempotent_and_state_round_trips() {
        let dir = tmp_state("idem");
        isolate_agent_in(&dir, "agent-email").unwrap();
        isolate_agent_in(&dir, "agent-email").unwrap();
        assert_eq!(load_isolated(&dir).len(), 1);
        clear_isolated_in(&dir).unwrap();
        assert!(load_isolated(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trend_matches_history_and_avg_is_computed() {
        let dir = tmp_state("trend");
        let inv = scan_inventory_in(&dir);
        assert_eq!(inv.trend.len(), 7);
        assert_eq!(inv.trend.last().map(|p| p.value), Some(inv.overall_score));
        assert_eq!(inv.trend.first().map(|p| p.label.as_str()), Some("Nov 07"));
        // (58+65+70+75+80+79+92)/7 = 74.142… → 74.1.
        assert!((inv.trend_avg - 74.1).abs() < 0.001, "trend avg {}", inv.trend_avg);
        assert_eq!(inv.overall_24h_ago, 88);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso_formatter_matches_known_epoch() {
        assert_eq!(iso_from_unix(1_794_873_600), "2026-11-17T00:00:00Z");
        assert_eq!(iso_from_unix(0), "1970-01-01T00:00:00Z");
    }
}
