//! Empreinte de ce qu’un `alfred verify` prouve pour une page : tout le code de son module (fonctions, `lib/`,
//! `module.json`, migrations), sauf le fichier des autres pages déclarées. `--review` juge une capture seulement si ce
//! code n’a pas changé depuis.
//!
//! La vérification obligatoire qui relançait l’agent jusqu’à trois fois est retirée le 2026-12-22 (`docs/garde-fous.md`,
//! question 8) : elle signale sans bloquer. L’encart « Non vérifié » sous le compte rendu (`lib/verification.ts`) le dit.

use std::collections::BTreeSet;

use crate::space::api::{ResolvedPage, Snapshot};
use crate::kernel::space::Space;

/// Les pages de l’espace, une fois chacune (sans les copies par instance).
fn pages(snapshot: &Snapshot) -> Vec<&ResolvedPage> {
    let mut seen = BTreeSet::new();
    snapshot
        .sections
        .iter()
        .flat_map(|section| section.pages.iter())
        .flat_map(|page| std::iter::once(page).chain(page.panel.as_deref()))
        .chain(snapshot.settings_pages.iter())
        .chain(snapshot.conversation_views.iter())
        .filter(|page| page.instance.is_none() && seen.insert(format!("{}/{}", page.module, page.id)))
        .collect()
}

/// Code du module de la page, sans le fichier de ses autres pages.
pub fn page_code(space: &Space, snapshot: &Snapshot, page: &ResolvedPage) -> String {
    let others: Vec<std::path::PathBuf> = pages(snapshot)
        .into_iter()
        .filter(|other| other.module == page.module && other.id != page.id)
        .map(|other| space.page_file(&other.module, &other.id))
        .collect();
    crate::space::api::code_fingerprint_without(&space.module_dir(&page.module), &others)
}
