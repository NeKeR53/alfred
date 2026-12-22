//! Outils et serveurs MCP que la fiche d’un agent retire, dits au harnais dans sa propre configuration (AP-102). Le harnais
//! les ôte de la liste du modèle ; Alfred ne refuse rien.
//!
//! La fiche garde ce qui est retiré, pas ce qui est donné : une ancienne fiche garde tout, et un serveur ajouté plus tard
//! est donné d’office. Seuls figurent ici les réglages que les trois harnais savent appliquer (règle d’Alexandre) :
//!
//! | | Claude Code | Codex | OpenCode |
//! |---|---|---|---|
//! | Recherche web | `--disallowedTools` | `web_search="disabled"` | règles `webfetch`, `websearch` |
//! | Sous-agents | `--disallowedTools` | `features.multi_agent=false` | règles `subagent`, `task` |
//! | Serveur MCP | `--disallowedTools mcp__<nom>` | `mcp_servers.<nom>.enabled=false` | règle `<nom>_*` |
//!
//! Vérifié avec Claude Code 2.1.355, Codex 0.179 et OpenCode 2.6.6.

use serde_json::{json, Value};

pub const WEB: &str = "web";
pub const SUBAGENTS: &str = "subagents";
/// Outils qu’une fiche peut retirer.
pub const TOOLS: [&str; 2] = [WEB, SUBAGENTS];

/// Ce qu’une fiche retire à son agent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Removed {
    pub tools: Vec<String>,
    pub servers: Vec<String>,
}

impl Removed {
    pub fn has(&self, tool: &str) -> bool {
        self.tools.iter().any(|removed| removed == tool)
    }
}

/// Nom d’un serveur MCP dans celui de ses outils : Claude Code et OpenCode remplacent le reste par `_`.
fn tool_prefix(server: &str) -> String {
    server.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// Valeurs de `--disallowedTools` pour Claude Code.
pub fn claude_rules(removed: &Removed) -> Vec<String> {
    let web = removed.has(WEB).then_some(["WebFetch", "WebSearch"]);
    let agents = removed.has(SUBAGENTS).then_some(["Agent", "Task"]);
    let named = web.into_iter().chain(agents).flatten().map(str::to_string);
    named.chain(removed.servers.iter().map(|server| format!("mcp__{}", tool_prefix(server)))).collect()
}

/// Réglages de `codex app-server`. `servers` : seulement des serveurs que Codex connaît. Il ne démarre plus s’il doit en
/// éteindre un autre (« invalid transport »).
pub fn codex_config(removed: &Removed) -> Vec<String> {
    let web = removed.has(WEB).then(|| "web_search=\"disabled\"".to_string());
    let agents = removed.has(SUBAGENTS).then(|| "features.multi_agent=false".to_string());
    web.into_iter().chain(agents).chain(removed.servers.iter().map(|server| format!("mcp_servers.{server}.enabled=false"))).collect()
}

/// Règles de session d’OpenCode.
pub fn opencode_rules(removed: &Removed) -> Vec<Value> {
    let web = removed.has(WEB).then_some(["webfetch", "websearch"]);
    let agents = removed.has(SUBAGENTS).then_some(["subagent", "task"]);
    let named = web.into_iter().chain(agents).flatten().map(str::to_string);
    let servers = removed.servers.iter().map(|server| format!("{}_*", tool_prefix(server)));
    named.chain(servers).map(|action| json!({ "action": action, "resource": "*", "effect": "deny" })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_removes_tools_and_servers_in_each_harness() {
        assert!(claude_rules(&Removed::default()).is_empty() && codex_config(&Removed::default()).is_empty() && opencode_rules(&Removed::default()).is_empty());
        let removed = Removed { tools: TOOLS.map(String::from).to_vec(), servers: vec!["claude.ai Gmail".into(), "figma".into()] };
        assert_eq!(claude_rules(&removed), ["WebFetch", "WebSearch", "Agent", "Task", "mcp__claude_ai_Gmail", "mcp__figma"]);
        let actions: Vec<Value> = opencode_rules(&removed).into_iter().map(|rule| rule["action"].clone()).collect();
        assert_eq!(actions, ["webfetch", "websearch", "subagent", "task", "claude_ai_Gmail_*", "figma_*"]);
        let codex = codex_config(&Removed { servers: vec!["figma".into()], ..removed });
        assert_eq!(codex, ["web_search=\"disabled\"", "features.multi_agent=false", "mcp_servers.figma.enabled=false"]);
    }
}
