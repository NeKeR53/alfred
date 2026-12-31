//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, ModuleAdditions};
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::api::*;
use crate::accounts::api::{KeyChange, RequiredSkills, ReservedKeys};
use crate::space::api::ModuleManifest;
use crate::functions::api::{Runnable, ScriptKeys};
use crate::kernel::app_db::AgentScope;
use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::{skills::code_mode, skills::code_mode_skills, skills::kept_scripts, skills::skill_keys, skills::skill_modules, skills};

struct Runs;

impl CodeMode for Runs {
    fn execute<'a>(&'a self, state: &'a Arc<AppState>, conversation: &'a str, code: &'a str, input: Value, examples: bool) -> BoxFuture<'a, (AppResult<Value>, Vec<String>)> {
        Box::pin(code_mode::execute(state, conversation, code, input, examples))
    }

    fn execute_for_agent<'a>(&'a self, state: &'a Arc<AppState>, agent: &'a str, scope: AgentScope, thread: &'a str, code: &'a str, input: Value) -> BoxFuture<'a, (AppResult<Value>, Vec<String>)> {
        Box::pin(code_mode::execute_for_agent(state, agent, scope, thread, code, input))
    }

    fn approve_write<'a>(&'a self, state: &'a AppState, conversation: &'a str, reference: &'a str, description: &'a str, input: &'a Value) -> BoxFuture<'a, AppResult<()>> {
        Box::pin(code_mode::approve_reference(state, conversation, reference, description, input))
    }

    fn pause(&self, wait: Duration) -> Box<dyn Any + Send> {
        Box::new(code_mode::pause(wait))
    }

    fn frame_key(&self, state: &AppState) -> String {
        code_mode::frame_key(state)
    }

    fn script(&self, run: &str) -> Option<String> {
        code_mode::script(run)
    }
}

impl Runnable for Runs {
    fn ensure_runnable(&self, state: &AppState, reference: &str, caller: &str) -> AppResult<()> {
        kept_scripts::ensure_runnable(state, reference, caller)
    }
}

struct Commands;

impl SkillCommands for Commands {
    fn check_run(&self, gate: &Gate, program: &str, args: &[String], cwd: Option<&str>) -> AppResult<Checked> {
        code_mode_skills::check_run(gate, program, args, cwd)
    }

    fn execute<'a>(&'a self, checked: &'a Checked, stdin: Option<&'a str>, timeout: Duration) -> BoxFuture<'a, AppResult<Value>> {
        Box::pin(code_mode_skills::execute(checked, stdin, timeout))
    }

    fn script_commands(&self, scripts: &[String], cwd: &Path) -> Vec<String> {
        skills::script_commands(scripts, cwd)
    }

    fn program_commands(&self, programs: &[String], homes: &[String]) -> Vec<String> {
        skills::program_commands(programs, homes)
    }

    fn is_granted_command(&self, command: &str, granted: &Grants, cwd: &Path) -> bool {
        skills::is_granted_command(command, granted, cwd)
    }

    fn is_allowed_command(&self, command: &str, rules: &[String]) -> bool {
        skills::is_allowed_command(command, rules)
    }
}

struct Catalog;

impl SkillCatalog for Catalog {
    fn named(&self, space: &Space, home: &Option<PathBuf>, names: &[String]) -> Vec<Skill> {
        skills::skills_named(space, home, names)
    }

    fn read_named(&self, space: &Space, home: &Option<PathBuf>, names: &[String]) -> AppResult<Vec<Skill>> {
        skills::read_skills_named(space, home, names)
    }

    fn scripts_of(&self, dir: &Path) -> Vec<PathBuf> {
        skills::scripts_of(dir)
    }

    fn programs_of(&self, name: &str, dir: &Path) -> Vec<String> {
        skills::programs_of(name, dir)
    }

    fn classic_grants(&self, space_dir: &Path, entrusted: &[(String, String)]) -> Grants {
        skills::classic_grants(space_dir, entrusted)
    }

    fn instructions(&self, space_dir: &Path, entrusted: &[(String, String)], brief: bool) -> Option<String> {
        skills::instructions(space_dir, entrusted, brief)
    }

    fn space_scripts(&self, space_dir: &Path, closed: &[PathBuf]) -> Vec<String> {
        skills::space_scripts(space_dir, closed)
    }

    fn retarget(&self, state: &AppState, space: &Space) -> AppResult<()> {
        crate::skills::skills_apm::retarget(state, space)
    }
}

struct Modules;

impl ModuleSkills for Modules {
    fn page_guide(&self, space: &Space, module: &str, functions: &[String]) -> Option<String> {
        skill_modules::page_guide(space, module, functions)
    }

    fn of_module(&self, space: &Space, module: &str) -> Vec<(String, PathBuf)> {
        space.module(module).map(|manifest| skill_modules::agent_skills(&space.root, &manifest)).unwrap_or_default()
    }

    fn page_scripts(&self, space: &Space, module: &str) -> Vec<String> {
        space.module(module).map(|manifest| skill_modules::agent_skill_scripts(&space.root, &manifest)).unwrap_or_default()
    }

    fn missing(&self, root: &Path, skill: Option<&str>, skills: &[String]) -> Vec<String> {
        skill_modules::missing_among(root, skill, skills)
    }

    fn module_skill(&self, space: &Space, module: &str) -> Option<String> {
        skill_modules::module_skill(space, module)
    }

    fn merge(&self, root: &Path, manifest: &mut ModuleManifest) {
        skill_modules::merge(root, manifest);
    }
}

struct VaultKeys;

impl ScriptKeys for VaultKeys {
    fn wanted(&self, value: Option<&Value>) -> AppResult<Wanted> {
        skill_keys::wanted(value)
    }

    fn home_of(&self, state: &AppState, wanted: &Wanted, skill: PathBuf, function: &str) -> AppResult<PathBuf> {
        skill_keys::home_of(state, wanted, &[skill], false, function)
    }

    fn open<'a>(&'a self, state: &'a Arc<AppState>, wanted: &'a Wanted) -> BoxFuture<'a, AppResult<Keys>> {
        Box::pin(skill_keys::open(state, wanted))
    }
}

impl SkillKeys for VaultKeys {
    fn owner(&self, state: &AppState, secret: &str) -> AppResult<Option<Owner>> {
        skill_keys::owner(state, secret)
    }

    fn forget(&self, state: &AppState, secret: &str) -> AppResult<()> {
        skill_keys::forget(state, secret)
    }

    fn refuse_account(&self, state: &AppState, secret: &str) -> AppResult<()> {
        skill_keys::refuse_account(state, secret)
    }

    fn with_keys(&self, state: &AppState, skills: &[String]) -> AppResult<Vec<String>> {
        skill_keys::skills_with_keys(state, skills)
    }

    fn read_change(&self, state: &AppState, args: &Value) -> AppResult<Change> {
        Change::read(state, args)
    }

    fn check_change(&self, state: &AppState, change: &Change, id: &str, kind: &str) -> AppResult<()> {
        change.check(state, id, kind)
    }

    fn apply_change(&self, state: &Arc<AppState>, change: Change, id: &str) -> AppResult<()> {
        change.apply(state, id)
    }
}

impl ReservedKeys for VaultKeys {
    fn refuse_account(&self, state: &AppState, secret: &str) -> AppResult<()> {
        SkillKeys::refuse_account(self, state, secret)
    }

    fn shown_owner(&self, state: &AppState, secret: &str) -> AppResult<Option<Value>> {
        Ok(SkillKeys::owner(self, state, secret)?.map(|owner| owner.shown(state.try_space().as_ref())))
    }

    fn check_change(&self, state: &AppState, args: &Value, id: &str, kind: &str) -> AppResult<KeyChange> {
        let change = SkillKeys::read_change(self, state, args)?;
        SkillKeys::check_change(self, state, &change, id, kind)?;
        Ok(Box::new(move |state, id| SkillKeys::apply_change(&VaultKeys, state, change, id)))
    }

    fn forget(&self, state: &AppState, secret: &str) -> AppResult<()> {
        SkillKeys::forget(self, state, secret)
    }
}

impl RequiredSkills for Modules {
    fn missing(&self, root: &std::path::Path, skill: Option<&str>, skills: &[String]) -> Vec<String> {
        ModuleSkills::missing(self, root, skill, skills)
    }
}

/// Donne au reste d’Alfred ce que ce domaine sait faire.
impl ModuleAdditions for Modules {
    fn merge(&self, root: &Path, manifest: &mut ModuleManifest) {
        ModuleSkills::merge(self, root, manifest);
    }
}

pub fn register(ports: &Ports) {
    ports.provide::<dyn CodeMode>(Arc::new(Runs));
    ports.provide::<dyn Runnable>(Arc::new(Runs));
    ports.provide::<dyn SkillCommands>(Arc::new(Commands));
    ports.provide::<dyn SkillCatalog>(Arc::new(Catalog));
    ports.provide::<dyn ModuleSkills>(Arc::new(Modules));
    plugs().provide::<dyn ModuleAdditions>(Arc::new(Modules));
    ports.provide::<dyn SkillKeys>(Arc::new(VaultKeys));
    ports.provide::<dyn ReservedKeys>(Arc::new(VaultKeys));
    ports.provide::<dyn RequiredSkills>(Arc::new(Modules));
    ports.provide::<dyn ScriptKeys>(Arc::new(VaultKeys));
}
