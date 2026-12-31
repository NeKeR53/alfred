//! Relecture de design d’une page, rapportée par l’outil `check` : les règles de socle-ui (DESIGN.md) qu’on lit dans
//! le JSX sans exécuter la page. Imports depuis `socle-ui` seulement (ni chemin interne, ni librairie que Socle
//! couvre déjà, ni l’ancienne `@alfred/ui`), ni `style` ni `className`, ni balise HTML stylée, ni couleur en dur, des
//! actions décrites par des données, et les noms accessibles des composants qui en demandent un. Une page placée
//! dans les Réglages a ses règles propres ; une page placée en panneau rend un `Drawer` à sa racine, sans champ de
//! saisie dans ses lignes ni en-tête détourné (`rows`). Une page de la zone principale reçoit aussi des
//! avertissements de mise en page (`layout`, D-404) : longue pile de blocs, colonne étroite, zone de dépôt posée en
//! bloc, plusieurs actions principales, exemples hors d’un état vide. Toute page affiche son interface tout de suite,
//! sans écran de chargement à la place de toute la page (`loading`). Ce qu’elle écrit en clair se compare aux types de
//! socle-ui et du SDK (`shapes`). Une action d’arrêt a une icône pleine, et une
//! courbe (`Sparkline`) porte sa valeur (D-435, D-437). Chaque remarque dit quoi écrire à la place.

mod catalog;
mod element_rules;
mod layout;
mod loading;
mod mount;
mod reading;
mod roots;
mod rows;
mod shapes;
pub(crate) use rows::with_appended_extension;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub use rows::is_warning;
pub use shapes::check_source;

use oxc::allocator::Allocator;
use oxc::ast::ast::ImportDeclarationSpecifier;
use oxc::ast_visit::Visit;
use oxc::parser::Parser;
use oxc::span::SourceType;

use crate::studio::adapters::{page_sources, socle};
use crate::studio::transpile::Diagnostic;
use catalog::*;
use element_rules::{attribute, attribute_name, element_name, Lint};
use roots::{components, expression_body, panel_root_problem, Body, DefaultExport, Returns};

/// Où la page est placée : ses règles en dépendent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Une page d’une section, dans la zone principale.
    Page,
    /// Une page des Réglages (`placement: { kind: "settings" }`).
    Settings,
    /// Une page du panneau de droite d’une autre page (`placement: { kind: "panel" }`).
    Panel,
}

fn matches_library(source: &str, library: &str) -> bool {
    source == library || source.starts_with(&format!("{library}/"))
}

/// Remarques de design sur le fichier d’une page ; vide si la page ne se lit pas (ses erreurs sont dites ailleurs).
/// `placement` : où la page est placée (zone principale, Réglages ou panneau de droite). Sans le chemin du fichier,
/// les composants importés d’un autre fichier du module ne sont pas suivis : voir `lint_file`.
pub fn lint(source: &str, placement: Placement) -> Vec<Diagnostic> {
    crate::studio::transpile::on_a_deep_stack(|| {
        let none = |_: &Path| None;
        lint_with(source, placement, Path::new("page.tsx"), &rows::Sources::new(&none))
    })
}

/// Remarques de design sur le fichier d’une page, en suivant les composants qu’elle importe du module (`./…`).
pub fn lint_file(path: &Path, placement: Placement) -> Vec<Diagnostic> {
    let Some(source) = page_sources::text(path) else { return Vec::new() };
    crate::studio::transpile::on_a_deep_stack(|| {
        let read = |file: &Path| page_sources::text(file);
        lint_with(&source, placement, path, &rows::Sources::new(&read))
    })
}

/// Sources des fichiers du module que la page importe (`../lib/…`), de proche en proche.
pub fn imported_sources(path: &Path) -> Vec<String> {
    crate::studio::transpile::on_a_deep_stack(|| {
        let read = |file: &Path| page_sources::text(file);
        mount::imported_sources(path, &read)
    })
}

/// La page est un texte à lire ou une conversation : l’examen de sa capture ne juge ni sa hauteur ni sa largeur.
pub fn is_reading_file(path: &Path) -> bool {
    let Some(source) = page_sources::text(path) else { return false };
    crate::studio::transpile::on_a_deep_stack(|| {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, &source, SourceType::tsx()).parse();
        !parsed.fatal_error && reading::is_reading(&parsed.program)
    })
}

fn lint_with(source: &str, placement: Placement, path: &Path, sources: &rows::Sources) -> Vec<Diagnostic> {
    let settings = placement == Placement::Settings;
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() {
        return Vec::new();
    }
    let uses_library = parsed.module_record.requested_modules.keys().any(|specifier| {
        let specifier = specifier.as_str();
        !specifier.starts_with('.')
            && !crate::studio::transpile::ALLOWED_IMPORTS.contains(&specifier)
            && specifier != crate::studio::transpile::RETIRED_UI
    });
    let mut lint = Lint {
        source,
        uses_library,
        socle: BTreeMap::new(),
        settings,
        placement,
        stack: Vec::new(),
        button_allowed: 0,
        rendered: BTreeSet::new(),
        drop_frame: false,
        lucide: BTreeMap::new(),
        client: None,
        client_listed: BTreeSet::new(),
        client_called: false,
        contexts: Vec::new(),
        found: Vec::new(),
    };
    let mut top_bar_actions = None;
    let mut file_drop = None;
    for statement in &parsed.program.body {
        let oxc::ast::ast::Statement::ImportDeclaration(import) = statement else { continue };
        let source_name = import.source.value.as_str();
        let named = || {
            import.specifiers.iter().flatten().filter_map(|specifier| match specifier {
                ImportDeclarationSpecifier::ImportSpecifier(named) => {
                    Some((named.local.name.to_string(), named.imported.name().to_string(), named.span.start))
                }
                _ => None,
            })
        };
        if SOCLE_ENTRIES.contains(&source_name) {
            let exported = socle::exports(source_name);
            for (local, imported, offset) in named() {
                if let Some(current) = socle::replacement(&imported) {
                    lint.report(
                        offset,
                        format!(
                            "Avertissement : `{imported}` est l’ancien nom de `{current}` (socle-ui {}) ; il disparaîtra en 2.0.0. Importer et écrire `{current}` (DESIGN.md, section 8 ; D-336).",
                            socle::version()
                        ),
                    );
                } else if !exported.is_empty() && !exported.contains(&imported.as_str()) {
                    lint.report(
                        offset,
                        format!(
                            "`{imported}` n’existe pas dans `{source_name}` (socle-ui {}) : la page échouerait. Prendre un composant du catalogue (DESIGN.md, section 8, et sa spec dans docs/alfred/socle/specs/) ; si aucun ne convient, demander à l’utilisateur avant de construire (PLACEMENT.md, section 9).",
                            socle::version()
                        ),
                    );
                }
                lint.socle.insert(local, imported);
            }
            continue;
        }
        if source_name.starts_with("socle-ui/") {
            lint.report(
                import.span.start,
                format!("Chemin interne de socle-ui : « {source_name} ». Importer depuis `socle-ui`, `socle-ui/markdown` ou `socle-ui/markdown-editor` (DESIGN.md, règle 3)."),
            );
            continue;
        }
        if source_name == crate::studio::transpile::RETIRED_UI {
            let names: Vec<_> = named().collect();
            if names.is_empty() {
                lint.report(import.span.start, "`@alfred/ui` n’existe plus : importer `socle-ui` (DESIGN.md, section 15).".to_string());
            }
            for (_, imported, offset) in names {
                let instead = UI_REPLACEMENTS
                    .iter()
                    .find(|(old, _)| *old == imported)
                    .map(|(_, instead)| (*instead).to_string())
                    .unwrap_or_else(|| format!("`{imported}` de `socle-ui` (lire sa spec : options différentes)"));
                lint.report(offset, format!("`@alfred/ui` n’existe plus : `{imported}` devient {instead} (DESIGN.md, section 15)."));
            }
            continue;
        }
        if let Some(library) = HEADLESS.iter().find(|library| matches_library(source_name, library)) {
            lint.report(
                import.span.start,
                format!("`{library}` est déjà enveloppé par socle-ui : prendre le composant de `socle-ui` (DESIGN.md, règle 3)."),
            );
        }
        if let Some((library, instead)) = COVERED_LIBRARIES.iter().find(|(library, _)| matches_library(source_name, library)) {
            lint.report(
                import.span.start,
                format!("`{library}` est déjà couvert par socle-ui : utiliser {instead} (DESIGN.md, section 8)."),
            );
        }
        if source_name == "lucide-react" {
            for (local, imported, _) in named() {
                lint.lucide.insert(local, imported);
            }
            continue;
        }
        if source_name != "@alfred/sdk" {
            continue;
        }
        for (local, imported, offset) in named() {
            if imported == "client" {
                lint.client = Some((local, offset));
            }
            if imported == "useTopBarActions" {
                top_bar_actions = Some(offset);
            }
            if imported == "useFileDrop" {
                file_drop = Some(offset);
            }
            if imported == "useTopBarSearch" {
                lint.report(
                    offset,
                    "La barre du haut n’a plus de recherche : la recherche d’une collection est celle de `ListPage` (`search`), sinon un `SearchInput` dans la `toolbar` de `Page` (DESIGN.md, section 4).".to_string(),
                );
            }
        }
    }
    lint.visit_program(&parsed.program);
    // Seul `client(id).instances()`, la liste des comptes à proposer, est permis à une page (SDK.md, section 5).
    if let Some((_, offset)) = lint.client.take() {
        if lint.client_called || lint.client_listed.is_empty() {
            lint.report(
                offset,
                "Une page n’appelle pas un client : chaque appel au service est une fonction du connecteur \
                 (`declare_function`, `effect`, `tests`), que la page appelle avec `functions.call(\"module/fonction\", …)`. \
                 Le client refuse les requêtes des pages ; seul `client(id).instances()`, la liste des comptes, leur est permis."
                    .to_string(),
            );
        }
    }
    if let Some(offset) = file_drop {
        let template = DROP_TEMPLATES.into_iter().find(|name| lint.rendered.contains(*name));
        if let (Some(template), false) = (template, lint.drop_frame) {
            lint.report(
                offset,
                format!("Avertissement : `useFileDrop` sans `isDraggingFiles` sur la `{template}` : l’utilisateur ne voit pas où déposer. Passer `isDraggingFiles={{depot.isDraggingFiles}}` au gabarit, et `dropLabel` pour dire ce qui se passe (SDK.md, section 9)."),
            );
        }
    }
    if let Some(offset) = top_bar_actions {
        if let Some(template) = ["ListPage", "DetailPage"].into_iter().find(|name| lint.rendered.contains(*name)) {
            lint.report(
                offset,
                format!(
                    "Avertissement : `useTopBarActions` dans une page qui rend une `{template}`. Ses actions vont dans `actions` du gabarit : {}, et un écran n’a qu’un bouton plein (PLACEMENT.md, section 6 ; socle-ui D-220, D-575).",
                    if template == "DetailPage" { "une `DetailPage` les montre dans son en-tête" } else { "il range Actualiser (`kind: \"refresh\"`) dans la barre du haut et les autres à droite de son bandeau" }
                ),
            );
        }
    }
    // Une option, une valeur ou une fonction que socle-ui et le SDK n’ont pas : elle est ignorée, ou l’appel échoue.
    for (offset, message) in shapes::check(&parsed.program) {
        lint.report(offset, format!("Avertissement : {message}"));
    }
    for (offset, message) in rows::check(&parsed.program, path, sources, placement == Placement::Panel) {
        lint.report(offset, message);
    }
    if placement == Placement::Panel {
        if let Some((offset, message)) = panel_root_problem(&parsed.program.body, &lint.socle) {
            lint.report(offset, message);
        }
    }
    // L’interface d’abord : jamais un écran de chargement à la place de toute la page.
    for (offset, message) in loading::check(&parsed.program, &lint.socle) {
        lint.report(offset, message);
    }
    // Aucune fonction au montage, ni dans la page, ni dans ce qu’elle importe du module (`lib/`).
    for (offset, message) in mount::check(&parsed.program, path, sources.read) {
        lint.report(offset, message);
    }
    if placement == Placement::Page {
        for (offset, message) in layout::check(&parsed.program, &lint.socle, source) {
            lint.report(offset, message);
        }
    }
    lint.found
}

/// Corps d’une fonction de composant du fichier : sa liste d’instructions, ou l’expression rendue d’une flèche.

#[cfg(test)]
mod tests {
    use super::*;

    /// Un fichier passe avant le dossier du même nom, comme pour le protocole des pages (`pages.rs`).
    #[test]
    fn an_import_tries_files_before_a_folder_index() {
        let from = std::path::Path::new("/m/pages/page.tsx");
        let candidates = rows::import_candidates(from, "../lib/etats.jobs").unwrap();
        let names: Vec<String> = candidates.iter().map(|path| path.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names[..3], ["/m/lib/etats.jobs", "/m/lib/etats.jobs.tsx", "/m/lib/etats.jobs.ts"]);
        let file = names.iter().position(|name| name == "/m/lib/etats.jobs.js").unwrap();
        let index = names.iter().position(|name| name == "/m/lib/etats.jobs/index.tsx").unwrap();
        assert!(file < index, "{names:?}");
    }

    fn messages(source: &str) -> Vec<String> {
        lint(source, Placement::Page).into_iter().map(|found| format!("{}: {}", found.line.unwrap_or(0), found.message)).collect()
    }

    fn panel_messages(source: &str) -> Vec<String> {
        lint(source, Placement::Panel).into_iter().map(|found| format!("{}: {}", found.line.unwrap_or(0), found.message)).collect()
    }

    fn settings_messages(source: &str) -> Vec<String> {
        lint(source, Placement::Settings).into_iter().map(|found| format!("{}: {}", found.line.unwrap_or(0), found.message)).collect()
    }

    fn module_messages(files: &[(&str, &str)], page: &str) -> Vec<String> {
        let map: std::collections::HashMap<std::path::PathBuf, String> =
            files.iter().map(|(path, source)| (std::path::PathBuf::from(path), source.to_string())).collect();
        let read = |path: &Path| map.get(path).cloned();
        let source = map.get(Path::new(page)).cloned().unwrap_or_default();
        lint_with(&source, Placement::Panel, Path::new(page), &rows::Sources::new(&read))
            .into_iter()
            .map(|found| format!("{}: {}", found.line.unwrap_or(0), found.message))
            .collect()
    }

    #[test]
    fn un_champ_de_saisie_dans_une_ligne_de_drawer_est_refuse() {
        let page = r#"
import { Drawer, InlineEdit, PropertyRow, Select, TextField as Saisie } from "socle-ui";
export default function Fiche() {
  return (
    <Drawer
      sections={[
        { id: "a", title: "Suivi", fields: [
          { label: "État", value: <Select label="État" options={[]} /> },
          { label: "Titre", value: <InlineEdit label="Titre" value={t} onSave={enregistrer} /> },
          { label: "Échéance", value: t.echeance, type: "date" },
        ] },
        { id: "b", title: "Notes", content: <Saisie label="Note" /> },
      ]}
    />
  );
}
function Lignes() {
  return <PropertyRow label="Priorité" value={<Select label="Priorité" options={[]} />} />;
}
function Texte() {
  return <PropertyRow label="Titre" value={<InlineEdit label="Titre" value={t} onSave={enregistrer} />} />;
}
"#;
        let found = panel_messages(page);
        assert!(found.iter().any(|m| m.starts_with("8: Champ de saisie `<Select>` dans une ligne de `Drawer` (`value` d’un champ de `fields`)") && m.contains("DESIGN.md, section 6") && m.contains("spec Drawer")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("12: Champ de saisie `<TextField>` dans une section de `Drawer` (`content`)")), "ancien nom, renommé à l’import : {found:?}");
        assert!(found.iter().any(|m| m.starts_with("18: Champ de saisie `<Select>` dans une ligne de `Drawer` (`value` de `PropertyRow`)")), "{found:?}");
        // Forme déclarative : la valeur est brute ; un élément, même un InlineEdit, s’y affiche « [object Object] ».
        assert!(found.iter().any(|m| m.starts_with("9: Élément React en `value` d’un champ de `fields`")), "{found:?}");
        assert!(!found.iter().any(|m| m.starts_with("10:") || m.starts_with("21:")), "valeur typée, InlineEdit de PropertyRow : {found:?}");
        // L’ancien nom `TextField` reçoit en plus son avertissement (ligne 2).
        assert!(found.iter().any(|m| m.starts_with("2: Avertissement : `TextField` est l’ancien nom de `TextInput`")), "{found:?}");
        assert_eq!(found.len(), 5, "{found:?}");
    }

    #[test]
    fn un_composant_du_module_qui_rend_un_champ_est_suivi() {
        let page = r#"
import { Drawer, PropertyRow } from "socle-ui";
import { ChampDirect } from "../lib/champ-direct";
import Bloc from "../lib/bloc";
export default function Details() {
  const champs = (liste) => liste.map((c) => <PropertyRow key={c.id} label={c.nom} value={<ChampDirect champ={c} />} />);
  return <Drawer sections={[{ id: "champs", title: "Champs", content: champs(liste) }, { id: "x", title: "X", content: <Bloc /> }]} />;
}
"#;
        let champ = r#"
import { ComboBox, InlineEdit } from "socle-ui";
import { Choix } from "./choix";
export function ChampDirect({ champ }) {
  if (champ.texte) return <InlineEdit label={champ.nom} value={champ.valeur} onSave={enregistrer} />;
  return champ.multiple ? <ComboBox label={champ.nom} /> : <Choix champ={champ} />;
}
"#;
        let choix = r#"export { Liste as Choix } from "./liste";"#;
        let liste = r#"
import { RadioGroup } from "socle-ui";
export const Liste = ({ champ }) => <RadioGroup label={champ.nom} />;
"#;
        let bloc = r#"
import { Dialog, IconButton, TextField } from "socle-ui";
export default function Bloc() {
  return (
    <>
      <IconButton label="Modifier" onPress={() => ouvrir(<TextField label="Nom" />)} />
      <Dialog isOpen={ouvert} title="Modifier"><TextField label="Nom" /></Dialog>
    </>
  );
}
"#;
        let files = [
            ("m/pages/details.tsx", page),
            ("m/lib/champ-direct.tsx", champ),
            ("m/lib/choix.ts", choix),
            ("m/lib/liste.tsx", liste),
            ("m/lib/bloc.tsx", bloc),
        ];
        let found = module_messages(&files, "m/pages/details.tsx");
        assert!(found.iter().any(|m| m.starts_with("6: `ChampDirect` (de `../lib/champ-direct`) rend un champ de saisie (`<ComboBox>`) dans une ligne de `Drawer` (`value` de `PropertyRow`)")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("7: `champs` rend un champ de saisie")), "{found:?}");
        assert!(!found.iter().any(|m| m.contains("`Bloc`")), "une fenêtre et un gestionnaire ne sont pas des lignes : {found:?}");

        // Seule la liste de choix, reprise d’un autre fichier, rend un champ : elle est trouvée à travers l’export.
        let champ_radio = champ.replace("<ComboBox label={champ.nom} />", "null");
        let files = [("m/pages/details.tsx", page), ("m/lib/champ-direct.tsx", champ_radio.as_str()), ("m/lib/choix.ts", choix), ("m/lib/liste.tsx", liste), ("m/lib/bloc.tsx", bloc)];
        let found = module_messages(&files, "m/pages/details.tsx");
        assert!(found.iter().any(|m| m.contains("`ChampDirect` (de `../lib/champ-direct`) rend un champ de saisie (`<RadioGroup>`)")), "{found:?}");

        // Sans les fichiers du module, la page seule ne dit rien de ses composants.
        assert!(!panel_messages(page).iter().any(|m| m.contains("ChampDirect")), "{:?}", panel_messages(page));
    }

    #[test]
    fn les_lignes_de_drawer_section_et_les_actions_de_ligne() {
        let page = r#"
import { Drawer, DropdownMenu, PropertyRow, Checkbox } from "socle-ui";
import { Pencil } from "lucide-react";
export default function Fiche() {
  return (
    <Drawer>
      <Drawer.Section id="a" title="Accès">
        <PropertyRow
          label="Profil"
          value={profil.nom}
          action={{ type: "icon", icon: <Pencil size={16} />, label: "Changer le profil", menu: (
            <DropdownMenu.Section selectionMode="single" selectedKeys={[profil.id]} onSelectionChange={choisir}>
              <DropdownMenu.Item id="a" label="Admin" />
            </DropdownMenu.Section>
          ) }}
        />
        <Checkbox isSelected={coche}>Appliquer</Checkbox>
      </Drawer.Section>
    </Drawer>
  );
}
"#;
        let found = panel_messages(page);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("17: Champ de saisie `<Checkbox>` dans une section de `Drawer` (enfants de `Drawer.Section`)"), "{found:?}");
    }

    #[test]
    fn l_en_tete_du_drawer_nomme_l_objet() {
        let page = r#"
import { Drawer } from "socle-ui";
export default function Details() {
  return (
    <Drawer
      header={ticket ? { title: `Détails · ${ticket.cle}`, subtitle: "Chaque changement est enregistré aussitôt." } : undefined}
      sections={[]}
    />
  );
}
"#;
        let found = lint(page, Placement::Panel);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| is_warning(&f.message) && f.line == Some(6)), "{found:?}");
        assert!(found[0].message.contains("commence par « Détail »") && found[0].message.contains("DESIGN.md, section 6"), "{found:?}");
        assert!(found[1].message.contains("phrase d’aide (« Chaque changement est enregistré aussitôt. »)"), "{found:?}");

        let bon = r#"
import { Drawer } from "socle-ui";
export default function Details() {
  return <Drawer header={{ title: `${ticket.cle} · ${ticket.titre}`, subtitle: "Bug · Projet Alfred" }} sections={[]} />;
}
"#;
        assert!(panel_messages(bon).is_empty(), "{:?}", panel_messages(bon));
    }

    #[test]
    fn un_import_de_l_ancienne_bibliotheque_dit_le_gabarit_socle() {
        let page = r#"
import { CollectionPage, openForm, Pagination } from "@alfred/ui";
export default function P() {
  return null;
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.contains("`CollectionPage` devient `ListPage`")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`openForm` devient `useOpenForm()`")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`Pagination` devient `pagination` de `ListPage`")), "{found:?}");
    }

    #[test]
    fn socle_ui_s_importe_par_ses_entrees_seulement() {
        let page = r#"
import { Button } from "socle-ui/dist/components/Button";
import { Dialog } from "react-aria-components";
export default function P() {
  return null;
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("2: Chemin interne de socle-ui")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("3: `react-aria-components` est déjà enveloppé")), "{found:?}");
    }

    #[test]
    fn une_librairie_couverte_par_socle_est_refusee_avec_le_composant() {
        let page = r#"
import { createTwoFilesPatch } from "diff";
import ReactMarkdown from "react-markdown";
import { Terminal as XTerm } from "@xterm/xterm";
import { useReactTable } from "@tanstack/react-table";
import { Tree } from "react-arborist";
export default function P() {
  return null;
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("2: `diff` est déjà couvert") && m.contains("<DiffView")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("3: `react-markdown`") && m.contains("socle-ui/markdown")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("4: `@xterm/xterm`") && m.contains("loadTerminal")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("5: `@tanstack/react-table`") && m.contains("ListPage")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("6: `react-arborist`") && m.contains("<TreeView")), "{found:?}");
    }

    #[test]
    fn signale_le_style_propre_meme_renomme_et_les_balises_html() {
        let page = r#"
import { Button as Bouton, Page, PageSection } from "socle-ui";
export default function P() {
  return (
    <Page>
      <PageSection title="Équipe">
        <Bouton className="grand" onPress={go}>Ajouter</Bouton>
        <div style={{ padding: 8 }}>texte</div>
        <form noValidate><select><option>a</option></select></form>
      </PageSection>
    </Page>
  );
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("7: Style propre interdit : `className` sur `<Bouton>` (un composant de socle-ui)")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("8: Style propre interdit : `style`")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("8: Balise HTML `<div>`") && m.contains("`Stack`")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`<select>`") && m.contains("`Select`")), "{found:?}");
        assert!(!found.iter().any(|m| m.contains("`<form>`") || m.contains("`<option>`")), "{found:?}");
    }

    #[test]
    fn signale_les_couleurs_en_dur() {
        let page = r##"
import { Page, PageSection } from "socle-ui";
const accent = "#ff0055";
const ombre = `0 0 4px rgba(0, 0, 0, 0.2)`;
const lien = "#section";
export default function P() {
  return <Page><PageSection title="Bilan" /></Page>;
}
"##;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("3: Couleur en dur")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("4: Couleur en dur")), "{found:?}");
        assert!(!found.iter().any(|m| m.starts_with("5:")), "un fragment d’adresse n’est pas une couleur : {found:?}");
    }

    #[test]
    fn les_actions_sont_des_donnees_et_les_boutons_prennent_on_press() {
        let page = r#"
import { Button, ListPage, Page, PageSection } from "socle-ui";
export default function P() {
  return (
    <Page actions={<Button onClick={ajouter}>Nouveau</Button>}>
      <PageSection title="Équipe" actions={[{ id: "ajouter", label: "Ajouter un membre", onPress: ajouter }]} />
    </Page>
  );
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.contains("`actions` de `<Page>` reçoit une liste d’`Action`")), "{found:?}");
        assert!(!found.iter().any(|m| m.contains("`actions` de `<PageSection>`")), "une liste d’actions convient : {found:?}");
        assert!(found.iter().any(|m| m.contains("`onClick` n’existe pas sur `<Button>`")), "{found:?}");
    }

    #[test]
    fn les_composants_qui_demandent_un_nom_et_un_moteur() {
        let page = r#"
import { DiffView, DocumentViewer, LogViewer, Page, Terminal, TreeView } from "socle-ui";
import { MarkdownEditor } from "socle-ui/markdown-editor";
export default function P() {
  return (
    <Page>
      <LogViewer lines={[]} />
      <Terminal label="Console" />
      <DiffView label="Modifications" before="a" />
      <DocumentViewer label="Facture" data={octets} />
      <TreeView nodes={[]} />
      <MarkdownEditor value="" onChange={changer} />
    </Page>
  );
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("7: `<LogViewer>` sans `label`")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("8: `<Terminal>` sans moteur")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("9: `<DiffView>` sans contenu")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("10: `<DocumentViewer>` sans `loadPdf`")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("11: `<TreeView>` sans `aria-label`")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("12: `<MarkdownEditor>` sans `label`")), "{found:?}");

        let good = r#"
import { loadPdf, loadTerminal } from "@alfred/sdk";
import { DiffView, DocumentViewer, LogViewer, Page, Terminal, TreeView } from "socle-ui";
export default function P() {
  return (
    <Page>
      <LogViewer label="Journal" lines={[]} />
      <Terminal label="Console" engine={loadTerminal} connection={lien} />
      <DiffView label="Modifications" patch={patch} />
      <DocumentViewer label="Facture" data={octets} loadPdf={loadPdf} />
      <TreeView aria-label="Dossiers" nodes={[]} />
    </Page>
  );
}
"#;
        // La page d’essai empile cinq composants de tâches différentes : seule la mise en page est à redire.
        let good: Vec<_> =
            messages(good).into_iter().filter(|m| !m.contains("longue pile") && !m.contains("plusieurs tâches")).collect();
        assert!(good.is_empty(), "{good:?}");
    }

    #[test]
    fn une_page_liste_les_comptes_mais_n_appelle_pas_le_client() {
        let page = |code: &str| {
            let source = format!(
                "// Recette : ListDetail\nimport {{ client, useAsync }} from \"@alfred/sdk\";\nimport {{ Page }} from \"socle-ui\";\n\
                 export default function P() {{\n  const a = useAsync(() => {code}, []);\n  return <Page>{{a.data?.length}}</Page>;\n}}\n"
            );
            messages(&source).iter().any(|m| m.contains("n’appelle pas un client"))
        };
        assert!(!page("client(\"api\").instances()"));
        assert!(page("client(\"api\").get(\"/x\")"));
        assert!(page("client(\"api\").instances().then(() => client(\"api\").get(\"/x\"))"));
        assert!(page("lire(client).instances()"));
    }

    #[test]
    fn la_coquille_et_la_recherche_du_haut_ne_sont_pas_dans_une_page() {
        let page = r#"
import { useTopBarSearch, functions, client } from "@alfred/sdk";
import { AppShell, SettingsPage } from "socle-ui";
export default function P() {
  return <AppShell><SettingsPage groups={[]} /></AppShell>;
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("2: La barre du haut n’a plus de recherche")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("2: Une page n’appelle pas un client")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`<AppShell>` n’a pas sa place")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`<SettingsPage>` n’a pas sa place")), "{found:?}");
    }

    #[test]
    fn une_page_des_reglages_s_applique_tout_de_suite() {
        let page = r#"
import { FormPage, Page, PageSection } from "socle-ui";
export default function P() {
  return (
    <Page width="text">
      <PageSection title="Signature">
        <FormPage title="Signature" sections={[]} submitLabel="Enregistrer" onSubmit={enregistrer} />
      </PageSection>
    </Page>
  );
}
"#;
        let found = settings_messages(page);
        assert!(found.iter().any(|m| m.starts_with("5: Une page des Réglages prend toute la largeur")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("7: Pas de `<FormPage>`")), "{found:?}");
        // Hors des Réglages, seule la colonne étroite d’un formulaire est relevée.
        let ailleurs = messages(page);
        assert!(ailleurs.len() == 1 && ailleurs[0].starts_with("5: Avertissement : `width=\"text\"`"), "{ailleurs:?}");
    }

    #[test]
    fn une_librairie_garde_son_conteneur() {
        let page = r#"
import * as echarts from "echarts";
export default function P() {
  return <div ref={ref} />;
}
"#;
        assert!(messages(page).is_empty(), "{:?}", messages(page));
    }

    #[test]
    fn une_page_conforme_ne_recoit_aucune_remarque() {
        let page = r#"
import { Pencil, Plus } from "lucide-react";
import { notifyActionError, shell, useAsync } from "@alfred/sdk";
import { Text } from "@alfred/kit";
import { ListPage, Page, PageSection, useOpenForm } from "socle-ui";
export default function Taches() {
  const openForm = useOpenForm();
  const taches = useAsync(charger, []);
  return (
    <ListPage
      title="Tâches"
      rows={taches.data}
      columns={[{ id: "titre", label: "Titre" }, { id: "etat", label: "État", type: "status", statuses: ETATS }]}
      empty={{ title: "Aucune tâche", description: "Créez la première tâche." }}
      hasError={Boolean(taches.error)}
      onRetry={taches.reload}
      onSelect={(row) => void shell.publish(row)}
      onActionError={notifyActionError}
      actions={[{ id: "nouvelle", label: "Nouvelle tâche", icon: <Plus size={16} />, primary: true, onPress: () => openForm({ title: "Nouvelle tâche", fields: [{ name: "titre", label: "Titre" }], submitLabel: "Créer", onSubmit: creer }) }]}
      rowActions={(t) => [{ id: "modifier", label: "Modifier", icon: <Pencil size={16} />, onPress: () => modifier(t) }]}
    />
  );
}
export function Bilan() {
  return (
    <Page>
      <PageSection title="Résumé">
        <Text>Contenu</Text>
      </PageSection>
    </Page>
  );
}
"#;
        assert!(messages(page).is_empty(), "{:?}", messages(page));
    }

    #[test]
    fn une_action_d_arret_a_une_icone_pleine() {
        let refusee = r#"
import { Square } from "lucide-react";
import { IconButton, Page, PageSection } from "socle-ui";
export default function Suivi() {
  return (
    <Page actions={[{ id: "arreter", label: "Arrêter", icon: <Square size={16} />, onPress: arreter }]}>
      <PageSection title="Tâche" actions={[{ id: "stop", label: "Interrompre", icon: <Square fill="none" />, onPress: stopRun }]} />
    </Page>
  );
}
"#;
        let found = messages(refusee);
        assert_eq!(found.iter().filter(|m| m.contains("Icône d’arrêt vide")).count(), 2, "{found:?}");
        assert!(found[0].starts_with("6: ") && found[0].contains("fill=\"currentColor\"") && found[0].contains("CircleStop"), "{found:?}");
        assert!(!is_warning(found[0].split_once(": ").unwrap().1));

        let renommee = r#"
import { Square as Carre } from "lucide-react";
import { IconButton, Popover } from "socle-ui";
const bouton = <Popover><IconButton label="Arrêter l’exécution" icon={<Carre />} onPress={go} /></Popover>;
"#;
        assert!(messages(renommee).iter().any(|m| m.contains("Icône d’arrêt vide")), "{:?}", messages(renommee));

        let acceptee = r#"
import { CircleStop, Square, StopCircle } from "lucide-react";
import { Page } from "socle-ui";
export default function Suivi() {
  return (
    <Page actions={[
      { id: "arreter", label: "Arrêter", icon: <Square fill="currentColor" />, onPress: arreter },
      { id: "stop", label: "Stop", icon: <CircleStop />, onPress: stop },
      { id: "interrompre", label: "Interrompre", icon: <StopCircle />, onPress: interrompre },
    ]} />
  );
}
"#;
        assert!(messages(acceptee).is_empty(), "{:?}", messages(acceptee));

        // Un carré décoratif, ou une forme proposée à côté d’une action d’arrêt, ne bloque pas.
        let decor = r#"
import { Circle, Square } from "lucide-react";
import { Page, SegmentedControl } from "socle-ui";
export default function Formes() {
  return (
    <Page
      toolbar={<SegmentedControl label="Forme" options={[{ value: "carre", label: "Carré", icon: <Square /> }, { value: "rond", label: "Rond", icon: <Circle /> }]} value={forme} onChange={choisir} />}
      actions={[{ id: "arreter", label: "Arrêter", icon: <Square fill="currentColor" />, onPress: arreter }]}
    />
  );
}
"#;
        assert!(messages(decor).is_empty(), "{:?}", messages(decor));
    }

    #[test]
    fn une_courbe_porte_sa_valeur() {
        let refusee = r#"
import { Page, PageSection, Sparkline } from "socle-ui";
export default function Suivi() {
  return (
    <Page>
      <PageSection title="Import">
        <Sparkline values={durees} label="Durée des 12 dernières exécutions" />
      </PageSection>
    </Page>
  );
}
"#;
        let found = messages(refusee);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("7: ") && found[0].contains("formatValue") && found[0].contains("D-435"), "{found:?}");
        assert!(!is_warning(found[0].split_once(": ").unwrap().1));

        let acceptee = r#"
import { Page, PageSection, Sparkline } from "socle-ui";
export default function Suivi() {
  return (
    <Page>
      <PageSection title="Import">
        <Sparkline values={durees} formatValue={minutes} fromZero label="Durée des 12 dernières exécutions" />
      </PageSection>
    </Page>
  );
}
"#;
        assert!(messages(acceptee).is_empty(), "{:?}", messages(acceptee));

        // Une `Sparkline` qui ne vient pas de socle-ui n’est pas jugée ici.
        let autre = r#"
import { Sparkline } from "./courbe";
const courbe = <Sparkline values={durees} />;
"#;
        assert!(!messages(autre).iter().any(|m| m.contains("formatValue")), "{:?}", messages(autre));
    }

    #[test]
    fn une_page_en_panneau_rend_un_drawer() {
        let drawer = r#"
import { Drawer } from "socle-ui";
export default function Fiche() {
  const fiche = useFiche();
  if (!fiche) return null;
  return <Drawer header={{ title: fiche.nom }} sections={[{ id: "infos", title: "Infos", fields: [] }]} />;
}
"#;
        assert!(panel_messages(drawer).is_empty(), "{:?}", panel_messages(drawer));

        // Ancien nom, renommé à l'import, ou rendu par un composant du fichier : toujours un Drawer.
        let alias = r#"
import { DetailPanel as Panneau } from "socle-ui";
const Contenu = ({ id }) => (chargement ? <Panneau isLoading /> : <Panneau sections={[]} />);
export default function Fiche() {
  return <Contenu id="a" />;
}
"#;
        let alias_found = panel_messages(alias);
        assert!(alias_found.iter().all(|m| is_warning(m.split_once(": ").unwrap().1) && m.contains("ancien nom de `Drawer`")), "{alias_found:?}");

        let fleche = r#"
import { Drawer } from "socle-ui";
const Fiche = () => <Drawer sections={[]} />;
export default Fiche;
"#;
        assert!(panel_messages(fleche).is_empty(), "{:?}", panel_messages(fleche));
    }

    #[test]
    fn une_page_en_panneau_sans_drawer_est_refusee() {
        let page = r#"
import { Page, PageSection } from "socle-ui";
import { Text } from "@alfred/kit";
export default function Fiche() {
  return (
    <Page>
      <PageSection title="Infos">
        <Text>Contenu</Text>
      </PageSection>
    </Page>
  );
}
"#;
        let found = panel_messages(page);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("6: "), "{found:?}");
        assert!(found[0].contains("`<Page>`") && found[0].contains("DESIGN.md, section 6"), "{found:?}");
        // La même page n'est pas relevée hors du panneau.
        assert!(messages(page).is_empty(), "{:?}", messages(page));

        // Une seule branche sans Drawer suffit, comme un fragment ou un composant du fichier qui n'en rend pas.
        let branche = r#"
import { Drawer, EmptyState } from "socle-ui";
export default function Fiche() {
  return vide ? <EmptyState title="Rien" /> : <Drawer sections={[]} />;
}
"#;
        assert!(panel_messages(branche).iter().any(|m| m.contains("`<EmptyState>`")), "{:?}", panel_messages(branche));
        let fragment = r#"
import { Drawer } from "socle-ui";
function Interne() {
  return <><Drawer sections={[]} /></>;
}
export default function Fiche() {
  return <Interne />;
}
"#;
        assert!(panel_messages(fragment).iter().any(|m| m.contains("fragment")), "{:?}", panel_messages(fragment));

        // Un Drawer qui ne vient pas de socle-ui ne compte pas.
        let local = r#"
function Drawer() {
  return null;
}
export default function Fiche() {
  return <Drawer />;
}
"#;
        assert!(!panel_messages(local).is_empty());
        assert!(!panel_messages("export const x = 1;").is_empty());
    }

    #[test]
    fn un_ancien_nom_de_socle_dit_le_nouveau_et_un_nom_inconnu_est_refuse() {
        let page = r#"
import { Switch as Bascule, Dialog, ListPage, Calendrier } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
export default function P() { return <ListPage title="T" rows={[]} columns={[]} empty={{ title: "Rien" }} />; }
"#;
        let found = lint(page, Placement::Page);
        let warnings: Vec<_> = found.iter().filter(|f| is_warning(&f.message)).collect();
        assert!(warnings.iter().any(|f| f.message.contains("`Switch` est l’ancien nom de `Toggle`") && f.line == Some(2)), "{found:?}");
        assert!(warnings.iter().any(|f| f.message.contains("`Dialog` est l’ancien nom de `Modal`")), "{found:?}");
        let errors: Vec<_> = found.iter().filter(|f| !is_warning(&f.message)).collect();
        assert_eq!(errors.len(), 1, "{found:?}");
        assert!(errors[0].message.starts_with("`Calendrier` n’existe pas dans `socle-ui`") && errors[0].message.contains("PLACEMENT.md, section 9"), "{found:?}");
        // Les noms actuels, types compris, passent.
        let current = r#"
import { Toggle, Modal, type FormField, type StatusMap, useOpenForm } from "socle-ui";
import { MarkdownEditor } from "socle-ui/markdown-editor";
"#;
        assert!(lint(current, Placement::Page).is_empty(), "{:?}", lint(current, Placement::Page));
    }

    #[test]
    fn un_bouton_hors_de_sa_place_est_signale() {
        let page = r#"
import { Button, EmptyState, Modal, Page, PageSection, Popover, Drawer } from "socle-ui";
export default function P() {
  return (
    <Page>
      <PageSection title="Bloc">
        <Button onPress={go}>Exporter</Button>
        <EmptyState title="Rien" action={<Button variant="primary" onPress={go}>Créer</Button>} />
        <Modal isOpen title="Aperçu" footer={<><Button onPress={close}>Annuler</Button><Button variant="primary" onPress={go}>Envoyer</Button></>}>
          <Button onPress={go}>Dans le corps</Button>
        </Modal>
        <Popover trigger={x} title="Filtrer"><Button onPress={go}>Appliquer</Button></Popover>
      </PageSection>
    </Page>
  );
}
const pied = <Button onPress={go}>Hors JSX</Button>;
"#;
        let found = messages(page);
        let buttons: Vec<_> = found.iter().filter(|m| m.contains("`<Button>` posé dans le contenu de la page : refusé")).collect();
        assert_eq!(buttons.len(), 2, "{found:?}");
        // Refusé : une erreur de `design`, plus un avertissement.
        assert!(buttons[0].starts_with("7: `<Button>`") && buttons[1].starts_with("10: `<Button>`"), "{found:?}");
        assert!(buttons.iter().all(|m| !is_warning(m.split_once(": ").unwrap().1)), "{found:?}");
    }

    #[test]
    fn les_zones_sont_imposees_au_contenu() {
        let page = r#"
import { shell, views } from "@alfred/sdk";
import { DetailPage, EmptyState, IconButton, Link, ListPage, Page, PageGrid, PageSection, PropertyRow, Button } from "socle-ui";
export default function P() {
  return (
    <Page>
      <Link onPress={() => shell.navigate("ventes/factures")}>Voir les factures</Link>
      <IconButton icon={x} label="Retour à la liste" onPress={() => setOuvert(null)} />
      <EmptyState title="Rien" action={<Button onPress={() => shell.navigate("reglages")}>Ajouter un compte</Button>} />
      <PageGrid>
        <ListPage title="Factures" rows={[]} columns={[]} />
        <PageSection title="Fiche"><PropertyRow label="Montant" value="12 €" /></PageSection>
        <DetailPage title="F-1" />
      </PageGrid>
      <Link href="https://jira.example">Ouvrir dans Jira</Link>
    </Page>
  );
}
"#;
        let found = messages(page);
        let at = |line: u32, text: &str| found.iter().any(|m| m.starts_with(&format!("{line}: ")) && m.contains(text));
        assert!(at(7, "Navigation dans le contenu : refusée") && at(7, "change de page"), "{found:?}");
        assert!(at(8, "Navigation dans le contenu : refusée") && at(8, "ramène en arrière"), "{found:?}");
        assert!(at(11, "`<ListPage>` posée dans un bloc : refusé"), "{found:?}");
        assert!(at(12, "`<PropertyRow>` dans le contenu de la page : refusé"), "{found:?}");
        assert!(at(13, "`<DetailPage>` posée dans un bloc : refusé"), "{found:?}");
        // L’action d’un état vide peut mener ailleurs ; un lien externe n’est pas une navigation dans Alfred.
        assert!(!at(9, "Navigation") && !at(15, "Navigation"), "{found:?}");
        assert!(found.iter().all(|m| !is_warning(m.split_once(": ").unwrap().1) || !m.contains("refusé")), "{found:?}");
        // Le retour d’une `DetailPage` (`back`) et les propriétés dans un panneau restent permis.
        let fiche = r#"
import { DetailPage, Drawer, PropertyRow } from "socle-ui";
export default function P() {
  return <DetailPage title="F-1" back={{ label: "Factures", onPress: () => views.close() }} />;
}
"#;
        assert!(messages(fiche).is_empty(), "{:?}", messages(fiche));
        let panneau = r#"
import { Drawer, PropertyRow } from "socle-ui";
export default function P() {
  return <Drawer header={{ title: "F-1" }} sections={[{ id: "a", title: "A", content: <PropertyRow label="Montant" value="12 €" /> }]} />;
}
"#;
        let found = lint(panneau, Placement::Panel);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn un_panneau_n_attend_rien() {
        let panneau = r#"
import { Drawer } from "socle-ui";
export default function P() {
  if (!choisi) return <Drawer header={{ title: "Détail" }} empty={{ title: "Sélectionnez une facture" }} />;
  return <Drawer header={{ title: `Facture ${choisi.id}` }} sections={[]} />;
}
"#;
        let found: Vec<_> = lint(panneau, Placement::Panel).into_iter().map(|f| f.message).collect();
        assert!(found.iter().any(|m| m.starts_with("Texte d’attente dans le panneau de droite : refusé") && m.contains("Sélectionnez une facture")), "{found:?}");
        // Le même texte dans une page de la zone principale (un état vide) n’est pas relevé.
        assert!(lint(panneau, Placement::Page).iter().all(|f| !f.message.contains("Texte d’attente")));
    }

    #[test]
    fn des_onglets_dans_la_page_et_la_barre_du_haut_d_une_liste_sont_signales() {
        let page = r#"
import { useTopBarActions } from "@alfred/sdk";
import { ListPage, Tabs } from "socle-ui";
export default function P() {
  useTopBarActions([{ id: "n", label: "Nouveau", onPress: go }]);
  return <><Tabs items={[]} /><ListPage title="T" rows={[]} columns={[]} empty={{ title: "Rien" }} /></>;
}
"#;
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("6: `<Tabs>` dans le contenu de la page : refusé") && m.contains("views.open")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("2: Avertissement : `useTopBarActions` dans une page qui rend une `ListPage`")), "{found:?}");
        let composee = r#"
import { useTopBarActions } from "@alfred/sdk";
import { Page } from "socle-ui";
export default function P() { useTopBarActions([]); return <Page />; }
"#;
        assert!(messages(composee).is_empty(), "{:?}", messages(composee));
    }

    #[test]
    fn une_page_empilee_recoit_ses_avertissements_de_mise_en_page() {
        // La base documentaire de la démo : une colonne de 760 px, quatre blocs, des exemples et une zone de dépôt.
        let page = r#"
import { FileUpload, Link, List, Page, PageSection, TextArea } from "socle-ui";
import { Stack } from "@alfred/kit";
const QUESTIONS_EXEMPLE = ["Quelle garantie ?", "Quel délai ?", "Peut-on poser l’applique ?"];
export default function Base() {
  return (
    <Page width="text">
      <PageSection title="Poser une question" actions={[{ id: "demander", label: "Poser la question", primary: true, onPress: demander }]}>
        <TextArea label="Votre question" value={question} onChange={setQuestion} />
        <Stack gap="xs">{QUESTIONS_EXEMPLE.map((q) => <Link key={q} onPress={() => demander(q)}>{q}</Link>)}</Stack>
      </PageSection>
      {reponse ? <PageSection title="Réponse" /> : null}
      <PageSection title="Ajouter des PDF">
        <FileUpload label="Documents PDF" onAdd={deposer} />
      </PageSection>
      <PageSection title="Documents indexés" empty={docs.length === 0 ? { title: "Aucun document" } : undefined}>
        <List label="Documents" items={[]} />
      </PageSection>
    </Page>
  );
}
"#;
        let found = lint(page, Placement::Page);
        assert!(found.iter().all(|f| is_warning(&f.message)), "des avertissements, pas des erreurs : {found:?}");
        let found = messages(page);
        assert!(found.iter().any(|m| m.starts_with("7: Avertissement : longue pile de 4 blocs") && m.contains("PageGrid") && m.contains("D-404")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("7: Avertissement : `width=\"text\"`") && m.contains("Retirer `width`")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("10: Avertissement : exemples (`QUESTIONS_EXEMPLE`)") && m.contains("état vide")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("14: Avertissement : `<FileUpload>` posé comme un bloc") && m.contains("files.pick") && m.contains("useFileDrop")), "{found:?}");
        assert!(found.iter().any(|m| m.starts_with("7: Avertissement : plusieurs tâches dans la même `<Page>` : saisir ou poser une question (`TextArea`), envoyer des fichiers (`FileUpload`), lister des éléments (`List`).") && m.contains("Une zone, une responsabilité") && m.contains("PLACEMENT.md, principe 4")), "{found:?}");
        assert_eq!(found.len(), 5, "une seule action principale : {found:?}");

        // La même demande, rangée comme le disent les remarques : deux onglets, rien à redire.
        let questions = r#"
import { ChatComposer, ChatPage, ChatTranscript, EmptyState } from "socle-ui";
const EXEMPLES = ["Quelle garantie ?", "Quel délai ?"];
export default function Questions() {
  return (
    <ChatPage composer={<ChatComposer label="Votre question" onSubmit={demander} />}>
      <ChatTranscript empty={<EmptyState title="Aucune question" suggestions={EXEMPLES.map((q) => ({ id: q, label: q, onPress: () => demander(q) }))} />}>
        {messages}
      </ChatTranscript>
    </ChatPage>
  );
}
"#;
        assert!(messages(questions).is_empty(), "{:?}", messages(questions));
        let documents = r#"
import { Upload } from "lucide-react";
import { files, notifyActionError, useFileDrop } from "@alfred/sdk";
import { ListPage } from "socle-ui";
export default function Documents() {
  const depot = useFileDrop({ accept: ["pdf"], onFiles: ajouter });
  return (
    <ListPage
      title="Documents"
      rows={documents}
      columns={[{ id: "nom", label: "Nom" }]}
      empty={{ title: "Aucun document", description: "Ajoutez vos PDF." }}
      onActionError={notifyActionError}
      actions={[{ id: "ajouter", label: "Ajouter des PDF", icon: <Upload size={16} />, primary: true, onPress: () => files.pick({ accept: ["pdf"], multiple: true }) }]}
      isDraggingFiles={depot.isDraggingFiles}
      dropLabel="Déposez les PDF pour les ajouter"
    />
  );
}
"#;
        assert!(messages(documents).is_empty(), "{:?}", messages(documents));

        // Les avertissements de mise en page ne valent que dans la zone principale.
        assert!(!settings_messages(page).iter().any(|m| m.contains("longue pile") || m.contains("exemples")), "{:?}", settings_messages(page));
    }

    /// Dans Alfred, le dépôt passe par `useFileDrop` : `onDropFiles` ne reçoit rien, et le cadre se montre par
    /// `isDraggingFiles` (SDK.md, section 9).
    #[test]
    fn le_depot_de_fichiers_passe_par_use_file_drop_et_montre_son_cadre() {
        let ignored = r#"
import { ListPage } from "socle-ui";
export default function Photos() {
  return <ListPage title="Photos" rows={photos} columns={COLONNES} empty={{ title: "Aucune photo" }} onDropFiles={ajouter} />;
}
"#;
        let found = messages(ignored);
        assert!(found.iter().any(|m| m.starts_with("4: `onDropFiles` de `<ListPage>` ne reçoit rien dans Alfred") && m.contains("useFileDrop")), "{found:?}");
        assert!(lint(ignored, Placement::Page).iter().any(|f| !is_warning(&f.message)), "une erreur : le dépôt serait perdu");

        let hidden = r#"
import { useFileDrop } from "@alfred/sdk";
import { Page, PageSection } from "socle-ui";
export default function Releves() {
  const depot = useFileDrop({ accept: ["csv"], onFiles: importer });
  return <Page><PageSection title="Opérations">{operations}</PageSection></Page>;
}
"#;
        let found = messages(hidden);
        assert!(found.iter().any(|m| m.starts_with("2: Avertissement : `useFileDrop` sans `isDraggingFiles` sur la `Page`")), "{found:?}");

        let shown = hidden.replace("<Page>", "<Page isDraggingFiles={depot.isDraggingFiles} dropLabel=\"Déposez le relevé pour l’importer\">");
        assert!(!messages(&shown).iter().any(|m| m.contains("useFileDrop")), "{:?}", messages(&shown));
        // Un panneau n’a pas de cadre de dépôt : rien à lui reprocher.
        let panel = r#"
import { useFileDrop } from "@alfred/sdk";
import { Drawer } from "socle-ui";
export default function Ticket() {
  useFileDrop({ onFiles: joindre });
  return <Drawer header={{ title: "Ticket" }} sections={[]} />;
}
"#;
        assert!(!panel_messages(panel).iter().any(|m| m.contains("useFileDrop")), "{:?}", panel_messages(panel));
    }

    #[test]
    fn la_pile_compte_les_rangees_de_la_grille_et_les_composants_du_fichier() {
        let grille = r#"
import { Page, PageGrid, PageSection } from "socle-ui";
import { Row } from "@alfred/kit";
export default function Accueil() {
  return (
    <Page>
      <PageGrid columns={3}>
        <PageSection title="A" />
        <PageSection title="B" />
        <PageSection title="C" />
      </PageGrid>
      <Page.Grid columns={4}><PageSection title="1" /><PageSection title="2" /><PageSection title="3" /><PageSection title="4" /></Page.Grid>
      <Row><PageSection title="Gauche" /><PageSection title="Droite" /></Row>
    </Page>
  );
}
"#;
        assert!(messages(grille).is_empty(), "trois rangées : {:?}", messages(grille));

        let longue = r#"
import { Card, Page, PageGrid, PageSection } from "socle-ui";
function Blocs() {
  return <><PageSection title="A" /><PageSection title="B" /></>;
}
export default function Accueil() {
  return (
    <Page>
      <PageGrid>{[1, 2, 3, 4, 5, 6].map((n) => <Card key={n} title={String(n)} />)}<Card title="7" /></PageGrid>
      <Blocs />
      {groupes.map((g) => <PageSection key={g.id} title={g.nom} />)}
    </Page>
  );
}
"#;
        let found = messages(longue);
        // Grille de deux colonnes : trois cases au moins, deux rangées ; deux blocs du composant ; deux par la liste.
        assert!(found.iter().any(|m| m.starts_with("8: Avertissement : longue pile de 6 blocs")), "{found:?}");
    }

    #[test]
    fn la_colonne_etroite_convient_a_un_texte_ou_a_une_conversation() {
        let note = r#"
import { Page, PageSection } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
export default function Note() {
  return <Page width="text"><PageSection title="Procédure"><Markdown>{texte}</Markdown></PageSection></Page>;
}
"#;
        assert!(messages(note).is_empty(), "{:?}", messages(note));
        let paragraphes = r#"
import { Page, PageSection } from "socle-ui";
import { Text } from "@alfred/kit";
export default function Charte() {
  return (
    <Page width="text">
      <PageSection title="Charte">
        <Text as="p">Un.</Text>
        <Text as="p">Deux.</Text>
        <Text as="p">Trois.</Text>
      </PageSection>
    </Page>
  );
}
"#;
        assert!(messages(paragraphes).is_empty(), "{:?}", messages(paragraphes));
        let deux = paragraphes.replace("        <Text as=\"p\">Trois.</Text>\n", "");
        assert!(messages(&deux).iter().any(|m| m.starts_with("6: Avertissement : `width=\"text\"`")), "{:?}", messages(&deux));
    }

    #[test]
    fn une_zone_de_depot_dans_une_fenetre_convient() {
        let page = r#"
import { FileUpload, Modal, Page, PageSection } from "socle-ui";
function Envoi() {
  return <FileUpload label="Pièces" onAdd={ajouter} />;
}
export default function P() {
  return (
    <Page>
      <PageSection title="Pièces jointes">
        <Envoi />
      </PageSection>
      <Modal isOpen={ouvert} onOpenChange={fermer} title="Ajouter">
        <FileUpload label="Pièces" onAdd={ajouter} />
        <Envoi />
      </Modal>
    </Page>
  );
}
"#;
        let found = messages(page);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("10: Avertissement : `<Envoi>` (il rend un `FileUpload`) posé comme un bloc"), "{found:?}");
    }

    #[test]
    fn un_ecran_n_a_qu_une_action_principale() {
        let deux = r#"
import { useTopBarActions } from "@alfred/sdk";
import { Button, Page, PageSection } from "socle-ui";
export default function Bilan() {
  useTopBarActions([{ id: "exporter", label: "Exporter", primary: true, onPress: exporter }]);
  return (
    <Page>
      <PageSection title="Ventes" actions={[{ id: "ajouter", label: "Nouvelle vente", primary: true, onPress: ajouter }]} />
    </Page>
  );
}
"#;
        let found = messages(deux);
        assert!(found.iter().any(|m| m.starts_with("8: Avertissement : 2 actions principales sur le même écran (« Exporter », « Nouvelle vente »)") && m.contains("D-220")), "{found:?}");

        let bouton = r#"
import { Button, Page, PageSection } from "socle-ui";
const actions = [{ id: "creer", label: "Créer", primary: true, onPress: creer }];
export default function P() {
  return (
    <Page actions={actions}>
      <PageSection title="Bloc">
        <Button variant="primary" onPress={envoyer}>Envoyer</Button>
      </PageSection>
    </Page>
  );
}
"#;
        assert!(messages(bouton).iter().any(|m| m.starts_with("8: Avertissement : 2 actions principales sur le même écran (« Créer », « Envoyer »)")), "{:?}", messages(bouton));

        // Une liste de sections qui portent chacune une action principale : plusieurs sur l’écran.
        let liste = r#"
import { Page, PageSection } from "socle-ui";
export default function P() {
  return <Page>{groupes.map((g) => <PageSection key={g.id} title={g.nom} actions={[{ id: "a", label: "Ajouter", primary: true, onPress: ajouter }]} />)}</Page>;
}
"#;
        assert!(messages(liste).iter().any(|m| m.contains("2 actions principales")), "{:?}", messages(liste));

        // Deux écrans distincts, une condition, une fenêtre et un état vide : une seule à la fois.
        let ecrans = r#"
import { usePageContext } from "@alfred/sdk";
import { Button, DetailPage, EmptyState, ListPage, Modal } from "socle-ui";
export default function Factures() {
  const view = usePageContext()?.view ?? null;
  if (view) return <DetailPage title="F-1" back={{ label: "Factures", onPress: fermer }} actions={[{ id: "payer", label: "Payer", primary: true, onPress: payer }]} />;
  return (
    <ListPage
      title="Factures"
      rows={[]}
      columns={[]}
      empty={{ title: "Aucune facture", action: { id: "creer", label: "Nouvelle facture", primary: true, onPress: creer } }}
      actions={vide ? [{ id: "creer", label: "Nouvelle facture", primary: true, onPress: creer }] : [{ id: "importer", label: "Importer", primary: true, onPress: importer }, { id: "x", label: "Exporter", primary: false, onPress: exporter }]}
    />
  );
}
function Fenetre() {
  return <Modal isOpen title="Envoyer" footer={<Button variant="primary" onPress={envoyer}>Envoyer</Button>}><EmptyState title="Rien" action={<Button variant="primary" onPress={go}>Créer</Button>} /></Modal>;
}
"#;
        assert!(!messages(ecrans).iter().any(|m| m.contains("actions principales")), "{:?}", messages(ecrans));
    }

    #[test]
    fn les_exemples_vont_dans_l_etat_vide() {
        let page = r#"
import { EmptyState, Link, List, Page, PageSection } from "socle-ui";
import { Text } from "@alfred/kit";
const QUESTIONS = ["Quelle garantie ?", "Quel délai ?"];
const FAQ = [{ question: "Quelle garantie ?", reponse: "Deux ans." }, { question: "Quel délai ?", reponse: "Trois semaines." }];
const SUGGESTIONS = ["Résume la semaine", "Liste les retards"];
export default function P() {
  return (
    <Page>
      <PageSection title="Questions" empty={{ title: "Aucune question", description: <>{QUESTIONS.map((q) => <Link key={q} onPress={() => poser(q)}>{q}</Link>)}</> }}>
        {messages.length === 0 && QUESTIONS.map((q) => <Link key={q} onPress={() => poser(q)}>{q}</Link>)}
        <List aria-label="FAQ" items={FAQ.map((f) => ({ id: f.question, title: f.question, subtitle: f.reponse }))} />
        {QUESTIONS.map((q) => <Text key={q}>{q}</Text>)}
        {QUESTIONS.slice(0, 2).map((q) => <Link key={q} onPress={() => poser(q)}>{q}</Link>)}
        {SUGGESTIONS.map((s) => <Link key={s} onPress={() => poser(s)}>{s}</Link>)}
        <EmptyState title="Rien" description={<>{SUGGESTIONS.map((s) => <Link key={s} onPress={() => poser(s)}>{s}</Link>)}</>} />
      </PageSection>
    </Page>
  );
}
"#;
        let found: Vec<_> = messages(page).into_iter().filter(|m| m.contains("exemples")).collect();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("14: Avertissement : exemples (`QUESTIONS`)"), "{found:?}");
        assert!(found[1].starts_with("15: Avertissement : exemples (`SUGGESTIONS`)"), "{found:?}");
    }

    #[test]
    fn une_page_ne_porte_qu_une_tache() {
        let tache = |source: &str| -> Vec<String> { messages(source).into_iter().filter(|m| m.contains("plusieurs tâches")).collect() };
        // Une question et une liste, même rangées côte à côte, venues de composants du fichier : deux tâches.
        let deux = r#"
import { Page, PageGrid, PageSection, Table, TextArea } from "socle-ui";
function Question() {
  return <PageSection title="Question"><TextArea label="Votre question" value={q} onChange={setQ} /></PageSection>;
}
export default function P() {
  return (
    <Page>
      <PageGrid>
        <Question />
        {liste.length > 0 ? <PageSection title="Documents"><Table aria-label="Documents" rows={[]} columns={[]} /></PageSection> : null}
      </PageGrid>
    </Page>
  );
}
"#;
        let found = tache(deux);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("8: Avertissement : plusieurs tâches dans la même `<Page>` : saisir ou poser une question (`TextArea`), lister des éléments (`Table`)."), "{found:?}");

        // Une seule tâche : des listes et des tableaux de même rang ; une saisie dans une fenêtre ; une zone de dépôt
        // pour une liste (relevée par sa propre remarque) ; une saisie à côté d’un relevé de conversation.
        let une = r#"
import { Card, ChatTranscript, FileUpload, List, Modal, Page, PageGrid, PageSection, Table, TextArea } from "socle-ui";
export function Tableau() {
  return (
    <Page>
      <PageGrid columns={3}>
        <Card title="Ventes" />
        <PageSection title="Retards"><List aria-label="Retards" items={[]} /></PageSection>
        <PageSection title="Clients"><Table aria-label="Clients" rows={[]} columns={[]} /></PageSection>
      </PageGrid>
      <Modal isOpen={ouvert} title="Note"><TextArea label="Note" value={n} onChange={setN} /></Modal>
    </Page>
  );
}
export function Envoi() {
  return <Page><PageSection title="Pièces"><FileUpload label="Pièces" onAdd={ajouter} /><List aria-label="Pièces" items={[]} /></PageSection></Page>;
}
export default function Echange() {
  return <Page><ChatTranscript>{messages}</ChatTranscript><TextArea label="Message" value={m} onChange={setM} /></Page>;
}
"#;
        assert!(tache(une).is_empty(), "{:?}", tache(une));
        assert!(messages(une).iter().any(|m| m.contains("`<FileUpload>` posé comme un bloc")), "{:?}", messages(une));

        // Des sources listées à part d’une conversation : deux tâches.
        let sources = r#"
import { ChatTranscript, List, Page } from "socle-ui";
export default function P() {
  return <Page><ChatTranscript>{messages}</ChatTranscript><List aria-label="Sources" items={sources} /></Page>;
}
"#;
        assert!(tache(sources).iter().any(|m| m.contains("lister des éléments (`List`), converser (`ChatTranscript`)")), "{:?}", tache(sources));
    }

    #[test]
    fn une_page_ne_remplace_jamais_toute_son_interface_par_un_chargement() {
        let refused = [
            r#"import { useAlfredState } from "@alfred/sdk";
               import { ListPage, Page } from "socle-ui";
               export default function Tickets() {
                 const tickets = useAlfredState("jira/mes-tickets");
                 if (tickets.loading) return <Page state="loading" />;
                 return <ListPage title="Tickets" rows={tickets.data} columns={[]} empty={{ title: "Aucun" }} />;
               }"#,
            r#"import { ListPage, Skeleton } from "socle-ui";
               export default function Tickets() {
                 const { data } = useAlfredState("jira/mes-tickets");
                 if (!data) { return <Skeleton />; }
                 return <ListPage title="Tickets" rows={data} columns={[]} empty={{ title: "Aucun" }} />;
               }"#,
            r#"import { ListPage } from "socle-ui";
               export default function Tickets() {
                 const { data, loading } = useAlfredState("jira/mes-tickets");
                 if (loading) return null;
                 return <ListPage title="Tickets" rows={data} columns={[]} empty={{ title: "Aucun" }} />;
               }"#,
            r#"import { ListPage, Spinner } from "socle-ui";
               const Tickets = () => {
                 const tickets = useAlfredState("jira/mes-tickets");
                 return tickets.loading ? <Spinner /> : <ListPage title="Tickets" rows={tickets.data} columns={[]} empty={{ title: "Aucun" }} />;
               };
               export default Tickets;"#,
        ];
        for source in refused {
            let found = messages(source);
            assert!(found.iter().any(|message| message.contains("remplace toute son interface") || message.contains("soit un chargement")), "{source}\n{found:?}");
            assert!(found.iter().any(|message| message.contains("isLoading={tickets.refreshing}")), "dit quoi écrire : {found:?}");
        }

        // Toute la page en chargement, ou un bloc qui suit une relecture.
        let whole = messages(
            r#"import { Page, PageSection } from "socle-ui";
               export default function Meteo() {
                 const meteo = useAlfredState("meteo/ville");
                 return <Page state={meteo.loading ? "loading" : "ready"}><PageSection title="Ciel" state={meteo.refreshing ? "loading" : "ready"} /></Page>;
               }"#,
        );
        assert!(whole.iter().any(|message| message.contains("`<Page state=\"loading\">`")), "{whole:?}");
        let unknown = messages(
            r#"import { Page } from "socle-ui";
               export default function Semaine() {
                 const taches = useAsync(lister, []);
                 return <Page state={taches.error ? "error" : !taches.data ? "loading" : "ready"} />;
               }"#,
        );
        assert!(unknown.iter().any(|message| message.contains("`<Page state=\"loading\">`")), "{unknown:?}");
        assert!(whole.iter().any(|message| message.contains("suit une relecture")), "{whole:?}");

        // Conforme : le gabarit toujours rendu, chaque bloc avec son attente ; un bloc peut attendre seul.
        let accepted = messages(
            r#"import { useAlfredState } from "@alfred/sdk";
               import { ListPage, Page, PageSection, Skeleton } from "socle-ui";
               function Ciel() {
                 const ciel = useAlfredState("meteo/ciel");
                 if (ciel.loading) return <Skeleton />;
                 return null;
               }
               export default function Tickets() {
                 const tickets = useAlfredState("jira/mes-tickets");
                 if (tickets.error && !tickets.data) return <Page state="error" onRetry={() => void tickets.refresh()} />;
                 return (
                   <Page>
                     <PageSection title="Ciel" state={tickets.loading ? "loading" : "ready"}><Ciel /></PageSection>
                   </Page>
                 );
               }"#,
        );
        assert!(
            !accepted.iter().any(|message| message.contains("chargement") || message.contains("relecture")),
            "{accepted:?}"
        );
    }

    #[test]
    fn une_page_n_appelle_aucune_fonction_au_montage_meme_par_son_lib() {
        let lib = r#"import { functions } from "@alfred/sdk";
export async function releverSupport() {
  return functions.call("relever-support", {});
}
export const ouvrir = (cle: string) => functions.call("ouvrir-ticket", { cle });
"#;
        let page = r#"import { useEffect } from "react";
import { functions, useAlfredState } from "@alfred/sdk";
import { Drawer } from "socle-ui";
import { releverSupport, ouvrir } from "../lib/support";
export default function Support() {
  const charger = async () => { await functions.call("marquer-vu", {}); };
  useEffect(() => { void releverSupport(); }, []);
  useEffect(() => { charger(); }, []);
  useEffect(() => { (async () => { await functions.call("compter", {}); })(); }, []);
  // Conforme : un geste de l’utilisateur, défini dans l’effet mais pas lancé par lui.
  useEffect(() => { const surClic = () => ouvrir("A-1"); window.addEventListener("x", surClic); }, []);
  return <Drawer header={{ title: "Support" }} sections={[]} />;
}
"#;
        let found = module_messages(&[("modules/atlassian/lib/support.ts", lib), ("modules/atlassian/pages/support.tsx", page)], "modules/atlassian/pages/support.tsx");
        let mount: Vec<&String> = found.iter().filter(|message| message.contains("au montage")).collect();
        assert_eq!(mount.len(), 3, "{found:?}");
        assert!(mount[0].contains("« relever-support »"), "suivi jusque dans lib/ : {mount:?}");
        assert!(mount[1].contains("« marquer-vu »"), "{mount:?}");
        assert!(mount[2].contains("« compter »"), "{mount:?}");
        assert!(!found.iter().any(|message| message.contains("ouvrir-ticket")), "{found:?}");
    }

    #[test]
    fn une_page_ne_cache_pas_une_lecture_en_echec_ni_n_appelle_une_fonction_par_use_async() {
        // Ordre de priorité, point 2 : une donnée gardée après un échec se signale dans son bloc.
        let hidden = messages(
            r#"import { useAlfredState } from "@alfred/sdk";
               import { ListPage } from "socle-ui";
               export default function Tickets() {
                 const tickets = useAlfredState("jira/mes-tickets");
                 return <ListPage title="Tickets" rows={tickets.data} columns={[]} empty={{ title: "Aucun" }}
                   isLoading={tickets.refreshing} hasError={Boolean(tickets.error) && !tickets.data} />;
               }"#,
        );
        assert!(hidden.iter().any(|message| message.contains("`hasError` de `ListPage` cache l’échec")), "{hidden:?}");
        let shown = messages(
            r#"import { useAlfredState } from "@alfred/sdk";
               import { ListPage } from "socle-ui";
               export default function Tickets() {
                 const tickets = useAlfredState("jira/mes-tickets");
                 return <ListPage title="Tickets" rows={tickets.data} columns={[]} empty={{ title: "Aucun" }}
                   isLoading={tickets.refreshing} hasError={Boolean(tickets.error)} onRetry={tickets.refresh} />;
               }"#,
        );
        assert!(!shown.iter().any(|message| message.contains("hasError") || message.contains("isLoading")), "{shown:?}");
        // Une relecture se voit : `isLoading` suit `refreshing`, pas `loading` ; une date passe par son type.
        let stale = messages(
            r#"import { useAsync } from "@alfred/sdk";
               import { ListPage } from "socle-ui";
               export default function Tickets() {
                 const tickets = useAsync(lister, []);
                 const quand = (iso: string) => new Date(iso).toLocaleDateString("fr-FR");
                 return <ListPage title="Tickets" rows={tickets.data} columns={[]} empty={{ title: "Aucun" }}
                   isLoading={tickets.loading && Boolean(tickets.data)} hasError={Boolean(tickets.error)} />;
               }"#,
        );
        assert!(stale.iter().any(|message| message.contains("`isLoading` de `ListPage` suit `loading`")), "{stale:?}");
        assert!(stale.iter().any(|message| message.contains("Avertissement : la page formate une valeur elle-même (`toLocaleDateString`)")), "{stale:?}");
        // Ordre de priorité, points 1 et 3 : le chargeur d’un `useAsync` tourne à l’ouverture, comme un effet.
        let page = r#"import { functions, useAsync } from "@alfred/sdk";
import { Drawer } from "socle-ui";
export default function Console() {
  const canal = useAsync(() => functions.call("docker/console", { conteneur: "web" }), []);
  return <Drawer header={{ title: "Console" }} sections={[]} />;
}
"#;
        let found = module_messages(&[("modules/docker/pages/console.tsx", page)], "modules/docker/pages/console.tsx");
        assert!(found.iter().any(|message| message.contains("« docker/console » au montage")), "{found:?}");
    }

    #[test]
    fn les_fichiers_importes_par_une_page_sont_relus_de_proche_en_proche() {
        let files: std::collections::HashMap<std::path::PathBuf, String> = [
            ("m/pages/p.tsx", "import { a } from \"../lib/a\";\nimport { useAsync } from \"@alfred/sdk\";"),
            ("m/lib/a.ts", "import { b } from \"./b\";\nexport const a = 1;"),
            ("m/lib/b.ts", "export const b = () => functions.call(\"lire\", {});"),
        ]
        .into_iter()
        .map(|(path, source)| (std::path::PathBuf::from(path), source.to_string()))
        .collect();
        let read = |path: &Path| files.get(path).cloned();
        let found = mount::imported_sources(Path::new("m/pages/p.tsx"), &read);
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|source| source.contains("functions.call(\"lire\"")));
    }

    /// Une maquette montre l’écran entier : la page au centre, l’élément choisi à droite et les journaux en bas, dans
    /// un `Workspace` du même fichier. Aucune zone n’y est refusée.
    #[test]
    fn une_maquette_compose_ses_zones_dans_un_workspace() {
        let found = messages(
            r#"// Recette : ListDetail
import { Drawer, Page, PageSection, Workspace } from "socle-ui";
const EXEMPLE = { builds: [{ id: "b1", nom: "Build 1" }], journal: "ok" };
export default function Maquette() {
  return (
    <Workspace id="maquette">
      <Workspace.Zone placement="center" label="Builds" header={false}>
        <Page title="Builds">
          <PageSection title="Derniers builds">{EXEMPLE.builds.length}</PageSection>
        </Page>
      </Workspace.Zone>
      <Workspace.Zone placement="right" label="Détail" header={false}>
        <Drawer header={{ title: "Build 1" }} fields={[{ id: "etat", label: "État", value: "Réussi" }]} />
      </Workspace.Zone>
      <Workspace.Zone placement="bottom" label="Journal">{EXEMPLE.journal}</Workspace.Zone>
    </Workspace>
  );
}
"#,
        );
        assert!(!found.iter().any(|message| message.contains("refusé")), "{found:?}");
    }
    #[test]
    fn jamais_de_cartes() {
        // Décision d’Alexandre, 14 décembre 2026 : ni `Card`, ni tuiles de chiffres, ni `PageSection framed`.
        let page = r#"
import { Card, Page, PageSection, StatusTiles, Table } from "socle-ui";
export default function Suivi() {
  return (
    <Page title="Suivi">
      <StatusTiles tiles={[]} />
      <PageSection title="Modules" framed>
        <Card title="Module">x</Card>
      </PageSection>
      <PageSection title="Factures"><Table label="Factures" columns={[]} rows={[]} /></PageSection>
    </Page>
  );
}
"#;
        let found: Vec<_> = lint(page, Placement::Page).into_iter().filter(|f| f.message.contains("Jamais de cartes")).collect();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found.iter().all(|f| !is_warning(&f.message)), "{found:?}");
        for name in ["StatusTiles", "framed", "Card"] {
            assert!(found.iter().any(|f| f.message.contains(name)), "{name} : {found:?}");
        }
    }

}
