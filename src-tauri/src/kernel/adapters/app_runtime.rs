//! Le runtime de l’application, pour une tâche lancée hors de lui.

pub(in crate::kernel) fn handle() -> tokio::runtime::Handle {
    tauri::async_runtime::handle().inner().clone()
}
