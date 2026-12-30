//! Un contrat des skills, pour un essai sans état.

use std::sync::Arc;

pub(crate) fn test_skills<T: ?Sized + Send + Sync + 'static>() -> Arc<T> {
    let ports = crate::kernel::ports::Ports::default();
    crate::skills::provide::register(&ports);
    ports.get()
}
