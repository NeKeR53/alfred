/** Harnais d’agent (`src-tauri/src/agents`) et ce qu’il demande avant d’agir. */
export type Provider = "claude" | "codex" | "opencode";

export type Autonomy = "ask" | "auto" | "strict" | "workspace";
