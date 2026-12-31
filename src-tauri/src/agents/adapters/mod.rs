//! La technique du domaine `agents` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

pub(in crate::agents) mod agent_cards;
pub(in crate::agents) mod agent_folders_store;
pub(in crate::agents) mod agent_images;
pub(in crate::agents) mod agent_missions_store;
pub(in crate::agents) mod agent_notebook_files;
pub(in crate::agents) mod agent_pages_store;
pub(in crate::agents) mod agent_panel_store;
pub(in crate::agents) mod agent_roster_store;
pub(in crate::agents) mod agent_rules_store;
pub(in crate::agents) mod agent_traces_store;
pub(in crate::agents) mod agent_trash_files;
pub(in crate::agents) mod agent_trash_store;
pub(in crate::agents) mod agent_undo_store;
pub(in crate::agents) mod agents_window;
pub(in crate::agents) mod app_runtime;
pub(in crate::agents) mod claude_files;
pub(in crate::agents) mod codex_files;
pub(in crate::agents) mod composer_files;
pub(in crate::agents) mod conversation_files;
pub(in crate::agents) mod conversations_store;
pub(in crate::agents) mod delegation_store;
#[cfg(windows)]
pub(in crate::agents) mod enclosure_windows;
pub(in crate::agents) mod folder_files;
pub(in crate::agents) mod folders;
pub(in crate::agents) mod instruction_files;
#[cfg(any(windows, test))]
pub(in crate::agents) mod opencode_program;
pub(in crate::agents) mod opencode_server;
pub(in crate::agents) mod process;
pub(in crate::agents) mod programs;
pub(in crate::agents) mod setup_command;
pub(in crate::agents) mod task_course_store;
pub(in crate::agents) mod task_output_files;
pub(in crate::agents) mod watches_store;
pub(in crate::agents) mod workspace_open;
