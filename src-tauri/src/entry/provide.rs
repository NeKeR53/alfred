//! Le contrat du domaine (`api`), tenu par son propre code.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::kernel::contracts::app::{AlfredCli, Commands, MainWindow, Reason, TrayMenu};
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::state::AppState;
use crate::{entry::agent_cli, entry::agent_tools, entry::background, entry::dispatch};

struct Core;

impl Commands for Core {
    fn command<'a>(&self, state: &'a Arc<AppState>, name: &'a str, args: Value) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(dispatch::dispatch(state.clone(), name, args))
    }

    fn tool<'a>(&self, state: &'a Arc<AppState>, conversation: &'a str, name: &'a str, args: &'a Value) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(agent_tools::call_tool(state, conversation, name, args))
    }
}

struct Cli;

impl AlfredCli for Cli {
    fn receive<'a>(&self, state: &'a Arc<AppState>, conversation: &'a str, body: &'a Value) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(agent_cli::handle(state, conversation, body))
    }

    fn from_script<'a>(&self, state: &'a Arc<AppState>, conversation: &'a str, argv: Vec<String>, stdin: Option<String>, cwd: PathBuf) -> BoxFuture<'a, AppResult<Value>> {
        agent_cli::from_script(state, conversation, argv, stdin, cwd)
    }

    fn as_process(&self, outcome: AppResult<Value>) -> Value {
        agent_cli::as_process(outcome)
    }

    fn parse_args(&self, tool: &Value, argv: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value> {
        agent_cli::parse_args(tool, argv, stdin, cwd)
    }

    fn json_input(&self, raw: &str, stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value> {
        agent_cli::json_input(raw, stdin, cwd)
    }

    #[cfg(windows)]
    fn install(&self, state: &AppState) -> AppResult<PathBuf> {
        agent_cli::install(state)
    }

    fn harness_env(&self, state: &AppState, port: u16, token: &str) -> Vec<(&'static str, String)> {
        agent_cli::harness_env(state, port, token)
    }
}

struct Shell;

impl MainWindow for Shell {
    fn open(&self, reason: Reason) {
        background::open(reason);
    }
}

impl TrayMenu for Shell {
    fn show_icon(&self, shown: bool) {
        if let Some(app) = background::app() {
            background::show_icon(app, shown);
        }
    }

    fn show_tooltip(&self, shown: bool) {
        if let Some(app) = background::app() {
            background::show_tooltip(app, shown);
        }
    }

    fn show_menu(&self, window: &'static str) {
        background::show_menu(window);
    }

    fn refresh_menu(&self) {
        background::refresh_menu();
    }

    #[cfg(windows)]
    fn icon_center(&self) -> Option<f64> {
        background::app().and_then(background::icon_center)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Commands>(Arc::new(Core));
    ports.provide::<dyn AlfredCli>(Arc::new(Cli));
    ports.provide::<dyn MainWindow>(Arc::new(Shell));
    ports.provide::<dyn TrayMenu>(Arc::new(Shell));
}
