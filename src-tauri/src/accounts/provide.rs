//! Le contrat du domaine (`api`), tenu par son propre code.

use crate::space::api::plugs::{plugs, ModuleServices, SpaceAccount, SpaceService};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{json, Value};

use crate::accounts::api::{
    Account, Consents, Folder, Folders, SecretEntry, Secrets, Service, ServiceAccount, ServiceSetup, Services, SignIn,
    Subject,
};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::ports::Ports;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::{accounts::clients, accounts::folders, accounts::oauth, accounts::permissions, accounts::vault};

/// Donne au reste d’Alfred ce que ce domaine sait faire.
pub fn register(ports: &Ports) {
    ports.provide::<dyn Services>(Arc::new(Clients));
    plugs().provide::<dyn ModuleServices>(Arc::new(Clients));
    ports.provide::<dyn ServiceSetup>(Arc::new(Setup));
    ports.provide::<dyn Secrets>(Arc::new(Vault));
    ports.provide::<dyn Folders>(Arc::new(Granted));
    ports.provide::<dyn Consents>(Arc::new(Grants));
}

struct Clients;
struct Setup;
struct Vault;
struct Granted;
struct Grants;

fn service(def: clients::ClientDef) -> Service {
    let accounts = def
        .instances
        .iter()
        .map(|instance| ServiceAccount { id: instance.id.clone(), label: instance.display_label().to_string() })
        .collect();
    Service { id: def.id, label: def.label, base_url: def.base_url, accounts }
}

impl Services for Clients {
    fn find(&self, space: &Space, module: &str, need: &str) -> AppResult<Service> {
        clients::client_for(space, module, need).map(service)
    }

    fn get(&self, space: &Space, id: &str) -> AppResult<Option<Service>> {
        Ok(clients::load(space, id)?.map(service))
    }

    fn compatible(&self, space: &Space, module: &str, need: &str) -> Vec<Service> {
        clients::compatible_clients(space, module, need).into_iter().map(service).collect()
    }

    fn account_of(&self, space: &Space, module: &str, need: &str, wanted: Option<&str>) -> Option<(String, String)> {
        let def = clients::client_for(space, module, need).ok()?;
        let instance = def
            .effective(wanted)
            .map(|client| client.instance)
            .unwrap_or_else(|_| wanted.unwrap_or_default().to_string());
        Some((def.id, instance))
    }

    fn using_secret(&self, space: &Space, secret: &str) -> Vec<String> {
        clients::using_secret(space, secret)
    }

    fn accounts_for(&self, state: &Arc<AppState>, subject: &Subject, need: &str) -> AppResult<Value> {
        clients::frame_instances(state, &json!({ "subject": subject, "client": need }))
    }

    fn lend<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        subject: &'a Subject,
        need: &'a str,
        instance: &'a str,
        tool: &'a str,
    ) -> BoxFuture<'a, AppResult<Account>> {
        clients::tool_account(state, subject, need, instance, tool).boxed()
    }
}

fn space_service(service: Service) -> SpaceService {
    let accounts = service.accounts.into_iter().map(|account| SpaceAccount { id: account.id, label: account.label }).collect();
    SpaceService { id: service.id, label: service.label, accounts }
}

impl ModuleServices for Clients {
    fn find(&self, space: &Space, module: &str, need: &str) -> AppResult<SpaceService> {
        Services::find(self, space, module, need).map(space_service)
    }

    fn get(&self, space: &Space, id: &str) -> AppResult<Option<SpaceService>> {
        Ok(Services::get(self, space, id)?.map(space_service))
    }

    fn compatible(&self, space: &Space, module: &str, need: &str) -> Vec<SpaceService> {
        Services::compatible(self, space, module, need).into_iter().map(space_service).collect()
    }
}

impl ServiceSetup for Setup {
    fn validate(&self, state: &Arc<AppState>, id: &str) -> AppResult<Value> {
        clients::validate_by_agent(state, id)
    }

    fn test_all<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str) -> BoxFuture<'a, AppResult<Vec<Value>>> {
        clients::test_instances(state, id).boxed()
    }

    fn sample<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str, path: &'a str) -> BoxFuture<'a, AppResult<Value>> {
        clients::sample(state, id, path).boxed()
    }

    fn sign_in<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        id: &'a str,
        instance: Option<&'a str>,
    ) -> BoxFuture<'a, AppResult<SignIn>> {
        async move {
            let space = state.space()?;
            let client = clients::load(&space, id)?
                .ok_or_else(|| AppError::new(format!("Le client « {id} » n’existe pas dans cet espace de travail.")))?
                .effective(instance)?;
            let url = oauth::begin(state, &client).await?;
            Ok(SignIn { label: client.label, url })
        }
        .boxed()
    }

    fn release_secret(&self, state: &Arc<AppState>, secret: &str) -> AppResult<()> {
        clients::release_secret(state, secret)
    }

    fn forget_unused(&self, state: &AppState, space: &Space) -> AppResult<Vec<String>> {
        clients::forget_unused(state, space)
    }
}

impl Secrets for Vault {
    fn read(&self, id: &str) -> AppResult<Option<Value>> {
        vault::read_secret(id)
    }

    fn write(&self, id: &str, value: &Value) -> AppResult<()> {
        vault::write_secret(id, value)
    }

    fn delete(&self, id: &str) -> AppResult<()> {
        vault::delete_secret(id)
    }

    fn read_async<'a>(&'a self, id: &'a str) -> BoxFuture<'a, AppResult<Option<Value>>> {
        vault::read_secret_async(id).boxed()
    }

    fn write_async<'a>(&'a self, id: &'a str, value: Value) -> BoxFuture<'a, AppResult<()>> {
        vault::write_secret_async(id, value).boxed()
    }

    fn entry(&self, state: &AppState, id: &str) -> AppResult<Option<SecretEntry>> {
        vault::entry(state, id)
    }

    fn save<'a>(&'a self, state: &'a Arc<AppState>, args: &'a Value) -> BoxFuture<'a, AppResult<Value>> {
        async move {
            vault::handle(state, "vault.save", args).await.unwrap_or_else(|| Err(AppError::new("Coffre indisponible.")))
        }
        .boxed()
    }
}

impl Folders for Granted {
    fn list(&self, state: &AppState, module: &str) -> AppResult<Vec<Folder>> {
        folders::list(state, module)
    }

    fn get(&self, state: &AppState, module: &str, id: &str) -> AppResult<Folder> {
        folders::get(state, module, id)
    }

    fn resolve_dir(&self, state: &AppState, module: &str, id: &str, sub: Option<&str>) -> AppResult<PathBuf> {
        folders::resolve_dir(state, module, id, sub)
    }

    fn grant(&self, state: &AppState, module: &str, path: &Path, label: Option<&str>, by: &str) -> AppResult<Folder> {
        folders::grant(state, module, path, label, by)
    }

    fn forget_module(&self, state: &AppState, module: &str) -> AppResult<()> {
        folders::forget_module(state, module)
    }

    fn check_grantable(&self, state: &AppState, canonical: &Path, agent: bool) -> AppResult<()> {
        folders::refuse_reserved(state, canonical, agent)
    }
}

impl Consents for Grants {
    fn ensure<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        subject: &'a Subject,
        resource: &'a str,
        label: &'a str,
    ) -> BoxFuture<'a, AppResult<()>> {
        permissions::ensure(state, subject, resource, label).boxed()
    }

    fn forget_function(&self, state: &AppState, reference: &str) -> AppResult<()> {
        permissions::forget_function(state, reference)
    }

    fn forget_module(&self, state: &AppState, module: &str) -> AppResult<()> {
        permissions::forget_module(state, module)
    }
}
