//! `app` (AP-172) : ce que l’utilisateur fait dans l’application, pour tous les agents. Une table explicite dit, commande
//! par commande, ce que l’outil peut demander à `dispatch` (le point d’entrée de la fenêtre) : aucun double, aucun
//! second chemin. Le reste est porté par un autre outil (`CARRIED`) ou écarté avec sa raison (`EXCLUDED`) ; le test
//! `every_command_is_accounted_for` échoue pour toute commande qui n’est dans aucune des trois listes.
//!
//! Alfred ne refuse rien : l’`effect` revient dans l’aide et dans la réponse, et la consigne dit quand demander. Aucune
//! commande qui rend la valeur d’un secret n’est dans la table, et les réponses sont relues (`redact`).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

type Shared = Arc<AppState>;

pub const TOOL: &str = "app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Change,
    Irreversible,
    Outgoing,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Read => "lecture",
            Kind::Change => "change",
            Kind::Irreversible => "irreversible",
            Kind::Outgoing => "sortant",
        }
    }
}

/// Comment la commande part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// `dispatch`, et on attend sa réponse.
    Core,
    /// `dispatch`, dont le travail peut durer des minutes : on attend un peu, puis il continue seul.
    Long,
    /// La fenêtre garde ces données en mémoire : elle les change elle-même, par son chemin habituel.
    Window,
}

pub struct Entry {
    pub command: &'static str,
    pub kind: Kind,
    pub about: &'static str,
    /// Arguments : `nom:type`, `*` : obligatoire ; types `s`, `n`, `b`, `a` (liste), `o` (objet). Séparés par des espaces.
    pub args: &'static str,
    pub route: Route,
    /// Liste qui dit ce qui va disparaître (titre, date), et l’argument qui le désigne.
    pub preview: Option<(&'static str, &'static str)>,
}

/// Ce qui n’existe que sur un système : la commande (ou un seul argument), le système (`std::env::consts::OS`) et le
/// message rendu ailleurs (raison, et ce qui est possible à la place). Tout le reste vaut sur Mac et sous Windows.
pub struct Only {
    pub command: &'static str,
    pub argument: Option<&'static str>,
    pub os: &'static str,
    pub elsewhere: &'static str,
}

pub const ONLY: &[Only] = &[
    Only {
        command: "cli.installScoop",
        argument: None,
        os: "windows",
        elsewhere: crate::kernel::i18n::fr("`cli.installScoop` n’existe que sous Windows : Scoop est un installateur de Windows. Ici, installer le programme, puis `cli.choose`."),
    },
    Only {
        command: "background.set",
        argument: Some("home"),
        os: "windows",
        elsewhere: crate::kernel::i18n::fr("`home` n’existe que sous Windows : la place près de l’heure ou dans la barre des tâches. Ici, ne pas le donner."),
    },
];

/// Le message rendu quand la demande n’existe pas sur le système `os`.
fn missing_on(os: &str, command: &str, args: &Value) -> Option<&'static str> {
    ONLY.iter()
        .find(|only| only.command == command && only.os != os && only.argument.is_none_or(|name| args.get(name).is_some()))
        .map(|only| only.elsewhere)
}

const fn entry(command: &'static str, kind: Kind, about: &'static str, args: &'static str) -> Entry {
    Entry { command, kind, about, args, route: Route::Core, preview: None }
}
const fn read(command: &'static str, about: &'static str, args: &'static str) -> Entry {
    entry(command, Kind::Read, about, args)
}
const fn change(command: &'static str, about: &'static str, args: &'static str) -> Entry {
    entry(command, Kind::Change, about, args)
}
const fn gone(command: &'static str, about: &'static str, args: &'static str) -> Entry {
    entry(command, Kind::Irreversible, about, args)
}
const fn out(command: &'static str, about: &'static str, args: &'static str) -> Entry {
    entry(command, Kind::Outgoing, about, args)
}
const fn long(mut entry: Entry) -> Entry {
    entry.route = Route::Long;
    entry
}
const fn window(mut entry: Entry) -> Entry {
    entry.route = Route::Window;
    entry
}
const fn shown(mut entry: Entry, list: &'static str, id: &'static str) -> Entry {
    entry.preview = Some((list, id));
    entry
}

/// Familles, dans l’ordre de l’aide.
pub const FAMILIES: &[(&str, &str, &[Entry])] = &[
    ("open", "Ouvrir Alfred, une page, les Réglages, une conversation, un fichier", &[
        change("app.open", "Ouvre la fenêtre, et va au bon endroit si un argument le dit.", "page:s settings:s conversation:s agent:s"),
        change("files.open", "Ouvre un fichier avec l’application du système.", "path:s* base:s"),
        change("files.reveal", "Montre un fichier dans son dossier.", "path:s* base:s"),
        change("links.open", "Ouvre un lien.", "url:s*"),
    ]),
    ("automations", "Automatisations et planifications", &[
        change("automations.setEnabled", "Active ou suspend une automatisation (`list_automations` donne les `id`).", "id:s* enabled:b*"),
        long(out("automations.runNow", "Lance une automatisation maintenant.", "id:s*")),
        change("automations.stop", "Arrête le passage en cours ; une écoute continue se met en pause.", "id:s*"),
        read("schedules.list", "Planifications des modules.", "module:s"),
        change("schedules.setEnabled", "Active ou suspend une planification.", "schedule:s* enabled:b*"),
        long(out("schedules.runNow", "Lance une planification maintenant (« module/id »).", "schedule:s*")),
        change("schedules.stop", "Arrête la planification en cours.", "schedule:s*"),
        read("webhooks.list", "Webhooks déclarés et leur dernière réception.", "module:s"),
    ]),
    ("work", "Travaux en cours : arrêter, reprendre", &[
        read("pill.activities.state", "Ce qui travaille en ce moment, avec les `id`.", ""),
        change("pill.activities.stop", "Arrête une activité (un tour, un agent, une écoute).", "id:s*"),
        change("pill.activities.stopTask", "Arrête la tâche d’un fil.", "conversation:s*"),
        change("pill.activities.open", "Ouvre une activité.", "id:s*"),
        read("agents.taskList", "Travaux des sous-agents d’une conversation.", "conversation:s*"),
        read("agents.taskCourse", "Déroulé d’un de ces travaux.", "conversation:s* taskId:s*"),
        read("agents.watches.list", "Suivis en attente.", "conversation:s"),
        change("agents.watches.cancel", "Annule un suivi.", "id:s*"),
        change("jobs.resume", "Reprend une tâche de fond arrêtée ou en échec.", "id:s*"),
        shown(gone("jobs.remove", "Supprime une tâche de fond et son résultat.", "id:s*"), "jobs.list", "id"),
    ]),
    ("meetings", "Réunions passées et réponse en réunion", &[
        change("meetings.rename", "Renomme une réunion.", "id:s* title:s*"),
        shown(gone("meetings.delete", "Supprime une réunion, son audio et sa transcription.", "id:s*"), "meetings.list", "id"),
        change("meetings.export", "Écrit une réunion dans un fichier.", "id:s* format:s* path:s*"),
        change("meetings.import", "Importe un enregistrement audio ou vidéo.", "path:s* title:s"),
        change("meetings.followup", "Refait les propositions de suivi.", "id:s*"),
        change("meetings.followup.accept", "Lance les propositions de suivi choisies.", "id:s* proposals:a*"),
        out("meetings.followup.mail", "Prépare et envoie le compte rendu par e-mail.", "id:s*"),
        change("meetings.diarize", "Refait la séparation des voix.", "id:s*"),
        read("meetings.settings.get", "Réglages et modèles des réunions.", ""),
        read("meetings.models", "Modèles de transcription.", ""),
        read("meetings.diarization.model", "Modèle de séparation des voix.", ""),
        change("meetings.diarization.download", "Le télécharge.", ""),
        change("meetings.settings.set", "Change les réglages des réunions (l’objet entier).", "settings:o*"),
        change("meetings.model.download", "Télécharge un modèle de transcription.", "level:s*"),
        change("pill.meeting.start", "Démarre « répondre en réunion ».", ""),
        read("pill.meeting.state", "État de la réponse en réunion.", ""),
        out("pill.meeting.say", "Dit à voix haute, dans la réunion, la réponse préparée.", ""),
        change("pill.meeting.cancel", "Arrête la réponse en réunion.", ""),
    ]),
    ("live", "Réglages de la conversation vocale continue (la lancer et l’arrêter : `screen`)", &[
        read("pill.live.state", "Elle tourne ou non.", ""),
        read("pill.live.settings", "Ses réglages.", ""),
        change("pill.live.setSettings", "Change ses réglages.", "endSilenceMs:n idleSeconds:n bargeIn:b"),
    ]),
    ("conversations", "Conversations : lire, renommer, ranger, supprimer", &[
        read("conversations.list", "Conversations de l’espace (`id`, titre, date).", ""),
        read("conversations.get", "Une conversation entière.", "id:s*"),
        window(change("conversations.save", "Renomme (`title`), range (`archived: true`) ou ressort (`archived: false`).", "id:s* title:s archived:b")),
        window(shown(gone("conversations.delete", "Supprime une conversation et ses fichiers.", "id:s*"), "conversations.list", "id")),
    ]),
    ("voice", "Voix, bibliothèque de voix, dictée", &[
        read("voice.status", "État de la voix et de la dictée.", ""),
        read("voice.settings.get", "Réglages de la voix.", ""),
        change("voice.settings.set", "Change les réglages : l’objet lu par `voice.settings.get`, modifié.", "config:o*"),
        change("voice.enabled.set", "Active ou coupe la voix.", "enabled:b*"),
        change("voice.preferences.set", "Dictée, délai d’envoi, lecture des demandes tapées.", "dictation:b pauseSendMs:n readPillTyped:b"),
        change("voice.hush", "Fait taire Alfred.", ""),
        read("voice.muted", "Pourquoi Alfred est muet.", ""),
        read("voice.voices", "Voix du système.", ""),
        read("voice.meetingMic.state", "Micro virtuel de réunion.", ""),
        change("voice.meetingMic.set", "Règle le micro virtuel de réunion.", "input:s enabled:b"),
        read("voice.library.list", "Voix de la bibliothèque.", ""),
        change("voice.library.rename", "Renomme une voix.", "id:s* name:s*"),
        change("voice.library.main", "Choisit la voix principale.", "id:s*"),
        change("voice.library.preview", "Fait entendre une voix.", "id:s* text:s*"),
        change("voice.library.import", "Importe un échantillon de voix.", "path:s*"),
        shown(gone("voice.library.remove", "Supprime une voix de la bibliothèque.", "id:s*"), "voice.library.list", "id"),
        read("voice.whisper.levels", "Modèles de dictée.", ""),
        change("voice.whisper.use", "Choisit le modèle de dictée.", "level:s*"),
        change("voice.whisper.download", "Télécharge un modèle de dictée.", "level:s*"),
        change("voice.whisper.remove", "Retire un modèle de dictée (se retélécharge).", "level:s*"),
        change("voice.qwen.install", "Télécharge la voix d’Alfred.", ""),
    ]),
    ("settings", "Apparence, langue, raccourcis, arrière-plan, mises à jour", &[
        read("settings.get", "Une préférence.", "key:s*"),
        read("settings.getMany", "Plusieurs préférences.", "keys:a*"),
        change("settings.set", "Change une préférence : `appearance.locale` (fr, en, es, de, it), `appearance.theme` (light, dark, null : système), `appearance.textScale`, `appearance.socleTheme`, `appearance.agentsLayout`, `notifications.keepMinutes` (minutes qu’une notification passe dans la liste, 60 par défaut), `shell.shortcuts`, `shell.sidebarCollapsed`, `shell.profile`, `shell.pageLayouts`, `agents.defaults`.", "key:s* value:any"),
        read("app.info", "Version d’Alfred et système.", ""),
        read("background.settings", "Arrière-plan et démarrage.", ""),
        change("background.set", "Règle l’arrière-plan.", "keepOnClose:b launchAtLogin:b home:s"),
        read("pill.shortcuts.get", "Raccourcis globaux.", ""),
        change("pill.shortcuts.set", "Change un raccourci global (vide : aucun).", "id:s* shortcut:s*"),
        read("updatePolicy.get", "Politique de mise à jour des modules et skills.", ""),
        change("updatePolicy.set", "La change.", "scope:s* id:s* kind:s policy:s"),
    ]),
    ("backups", "Sauvegardes de l’espace", &[
        read("backups.list", "Sauvegardes gardées.", ""),
        read("backups.settings", "Réglages des sauvegardes.", ""),
        change("backups.setSettings", "Change le nombre gardé ou le dossier de copie.", "keep:n copyDir:s"),
        change("backups.create", "Sauvegarde maintenant.", ""),
        shown(gone("backups.delete", "Supprime une sauvegarde.", "id:s*"), "backups.list", "id"),
        shown(gone("backups.restore", "Remet la base de l’espace (ou d’un module) à cette sauvegarde ; une sauvegarde de sûreté est faite avant.", "id:s* module:s"), "backups.list", "id"),
        change("backups.exportModule", "Écrit les données d’un module dans un fichier.", "module:s* path:s*"),
        gone("backups.importModule", "Remplace les données d’un module par un export.", "module:s* path:s*"),
    ]),
    ("models", "Fournisseurs et modèles d’IA", &[
        read("ai.providers", "Fournisseurs choisis.", ""),
        read("ai.moduleProviders", "Choix par module.", ""),
        change("ai.setProvider", "Choisit le fournisseur d’une fonctionnalité (`capability`, `default` compris ; `mode`: auto, local, remote, managed ; `remote`: baseUrl, model, voice).", "capability:s* mode:s* remote:o defaultModel:s"),
        change("ai.setModuleProvider", "Choisit celui d’un module.", "module:s* capability:s* mode:s* remote:o"),
        read("ai.testProvider", "Essaie un fournisseur.", "capability:s* remote:o"),
        read("ai.listModels", "Modèles d’une API.", "capability:s* remote:o"),
        read("ai.localModels", "Modèles de cet ordinateur.", ""),
        change("ai.useLocalModel", "Choisit un modèle local.", "capability:s* model:s* path:s"),
        change("ai.downloadLocalModel", "Télécharge un modèle local.", "capability:s* model:s*"),
        change("ai.removeLocalModel", "Retire un modèle local (se retélécharge).", "capability:s* model:s*"),
        read("models.source", "D’où les modèles se téléchargent.", ""),
        change("models.setSource", "Change cette adresse (vide : Hugging Face).", "endpoint:s"),
        read("vision.model", "Modèle de vision.", ""),
        change("vision.download", "Le télécharge.", "level:s*"),
        change("vision.use", "Le choisit.", "level:s*"),
        change("vision.remove", "Le retire.", "level:s*"),
        read("ocr.model", "Modèle de lecture d’images.", ""),
        change("ocr.download", "Le télécharge.", ""),
        read("semantic.model", "Modèle de recherche par le sens.", ""),
        change("semantic.download", "Le télécharge.", ""),
        read("decisions.model", "Modèle de décision.", ""),
        read("learned.model", "Modèle des décisions apprises.", ""),
        change("learned.download", "Le télécharge.", ""),
        change("decisions.download", "Le télécharge.", ""),
    ]),
    ("marketplaces", "Marketplaces et modules installés", &[
        read("marketplace.list", "Marketplaces ajoutés.", ""),
        read("marketplace.modules", "Modules d’un marketplace.", "id:s*"),
        read("marketplace.publications", "Modules publiés d’ici.", ""),
        read("marketplace.updates", "Mises à jour disponibles.", "refresh:b"),
        read("marketplace.updatePlan", "Ce que « Tout mettre à jour » ferait.", ""),
        read("marketplace.suggestVersion", "Version proposée pour publier.", "module:s* marketplace:s"),
        change("marketplace.add", "Ajoute un marketplace.", "url:s* name:s"),
        change("marketplace.refresh", "Rafraîchit.", "id:s"),
        shown(gone("marketplace.remove", "Retire un marketplace.", "id:s*"), "marketplace.list", "id"),
        change("marketplace.install", "Installe un module.", "marketplace:s* module:s* version:s"),
        shown(gone("marketplace.uninstall", "Désinstalle un module.", "module:s*"), "modules.overview", "module"),
        change("marketplace.update", "Met à jour un module.", "module:s* version:s replaceChanges:b"),
        change("marketplace.updateAll", "Met à jour tout ce qui peut l’être.", "modules:a"),
        change("marketplace.pin", "Épingle ou libère une version.", "module:s* pinned:b*"),
        change("marketplace.detach", "Détache un module de sa source.", "module:s*"),
        gone("marketplace.rollback", "Revient à la version d’avant d’un module.", "module:s*"),
        out("marketplace.publish", "Publie un module dans un marketplace.", "module:s* marketplace:s* version:s* message:s"),
    ]),
    ("skills", "Skills de l’espace et d’APM", &[
        read("skills.list", "Skills de l’espace et du poste.", ""),
        read("skills.read", "Lit un skill.", "dir:s*"),
        change("skills.import", "Importe un skill.", "path:s*"),
        change("skills.setActive", "Active ou coupe un skill de l’espace.", "name:s* active:b*"),
        change("skills.setLocalActive", "Active ou coupe un skill du poste.", "dir:s* active:b*"),
        shown(gone("skills.remove", "Supprime un skill de l’espace.", "name:s*"), "skills.list", "name"),
        change("skills.createModule", "Fait un module à partir d’un skill.", "name:s*"),
        read("skillsApm.status", "État d’APM.", ""),
        read("skillsApm.marketplaces", "Marketplaces de skills.", "refresh:b"),
        change("skillsApm.addMarketplace", "En ajoute un.", "source:s*"),
        gone("skillsApm.removeMarketplace", "En retire un.", "name:s*"),
        change("skillsApm.install", "Installe des skills.", "source:s* skills:a"),
        change("skillsApm.checkUpdates", "Cherche des mises à jour.", ""),
        change("skillsApm.acceptUpdate", "Applique une mise à jour.", "package:s* major:b"),
        gone("skillsApm.rollback", "Revient aux versions d’avant.", ""),
        change("skillsApm.setPath", "Chemin du programme APM.", "path:s*"),
        change("skillsApm.setup", "Installe APM.", ""),
        change("skillsApm.cancel", "Arrête la commande APM en cours.", ""),
        gone("skillsApm.deleteToken", "Efface le jeton d’un hôte.", "host:s*"),
    ]),
    ("spaces", "Espaces de travail, partage, historique", &[
        change("space.open", "Ouvre un espace (dossier).", "path:s* name:s existing:b"),
        change("space.close", "Ferme l’espace ouvert.", ""),
        change("spaces.rename", "Renomme un espace.", "path:s* name:s*"),
        gone("spaces.trash", "Met un espace fermé à la corbeille.", "path:s*"),
        change("space.updateLayout", "Nom et couleur de l’espace ouvert.", "name:s accent:s"),
        read("space.history", "Historique git de l’espace.", "limit:n path:s"),
        read("space.commits", "Des commits précis.", "ids:a*"),
        gone("space.restoreFile", "Remet un fichier à son contenu d’avant un commit.", "commit:s* path:s*"),
        read("teamSync.status", "Partage d’un module avec l’équipe.", "module:s*"),
        read("teamSync.statuses", "Partage de plusieurs modules.", "modules:a*"),
        out("teamSync.link", "Partage un module avec un dépôt git d’équipe.", "module:s* url:s*"),
        change("teamSync.unlink", "Arrête le partage.", "module:s*"),
        long(out("teamSync.run", "Synchronise avec l’équipe.", "module:s*")),
    ]),
    ("accounts", "Comptes connectés et accès", &[
        read("clients.list", "Services et comptes (sans secret).", ""),
        read("clients.test", "Essaie un compte.", "client:s* instance:s"),
        change("clients.bind", "Relie le besoin d’un module à un service.", "key:s* client:s"),
        change("clients.defaultInstance", "Choisit le compte par défaut.", "id:s* instance:s*"),
        gone("clients.disconnect", "Déconnecte un compte.", "id:s* instance:s"),
        shown(gone("clients.delete", "Supprime un service.", "id:s*"), "clients.list", "id"),
        gone("clients.deleteInstance", "Supprime un compte d’un service.", "id:s* instance:s*"),
        read("vault.list", "Entrées du coffre, sans leurs valeurs.", ""),
        shown(gone("vault.delete", "Supprime une entrée du coffre.", "id:s*"), "vault.list", "id"),
        read("grants.list", "Accès accordés aux modules.", ""),
        change("grants.revoke", "Retire un accès.", "subject:s* resource:s*"),
        change("grants.restore", "Le rend.", "subject:s* resource:s*"),
        read("folders.listAll", "Dossiers accordés aux modules.", ""),
        read("folders.list", "Ceux d’un module.", "module:s*"),
        change("folders.grant", "Accorde un dossier à un module.", "module:s* path:s* label:s"),
        change("folders.revoke", "Le retire.", "module:s* folder:s*"),
        read("moduleAgent.status", "Agent propre à un module.", "module:s*"),
        change("moduleAgent.set", "Le règle.", "module:s* agent:o*"),
        change("moduleAgent.consent", "Accepte l’agent proposé par un module.", "module:s* agent:o"),
        change("moduleAgent.revoke", "Retire l’accord.", "module:s*"),
    ]),
    ("memory", "Mémoire", &[
        read("memory.overview", "Réglages et sources de la mémoire.", ""),
        change("memory.update", "Les change.", "enabled:b general:b paused:b folder:s rawDays:n module:s mode:s"),
        read("memory.facts", "Faits retenus sur l’utilisateur.", ""),
        read("memory.weeks", "Synthèses par semaine.", ""),
        change("memory.facts.forget", "Oublie un fait.", "id:s*"),
        change("memory.facts.restore", "Le rend.", "id:s*"),
        change("memory.consolidate", "Refait les synthèses.", ""),
        gone("memory.forget", "Oublie ce qu’a noté une source ou un jour.", "path:s day:s module:s"),
        read("memory.model", "Modèle des synthèses.", ""),
        change("memory.setModel", "Le choisit.", "mode:s* remote:o"),
    ]),
    ("modules", "Modules, fonctions, scripts gardés, agents", &[
        read("modules.overview", "Modules de l’espace.", ""),
        read("modules.splitPlan", "Ce qu’un découpage ferait.", "module:s* pages:a*"),
        gone("modules.split", "Découpe un module.", "module:s* pages:a* name:s*"),
        gone("modules.merge", "Fusionne un module dans un autre.", "source:s* target:s*"),
        read("examples.list", "Modules en données d’exemple.", ""),
        read("functions.tests", "Tests des fonctions et leur dernier résultat.", "module:s"),
        change("functions.runTest", "Lance un test d’une fonction (`approved` pour un test qui écrit).", "function:s* test:s* approved:b"),
        change("functions.setTool", "Offre ou non une fonction aux agents.", "reference:s* tool:b*"),
        shown(gone("functions.remove", "Supprime une fonction.", "reference:s*"), "space.snapshot", "reference"),
        change("functions.acceptKept", "Valide un script gardé.", "reference:s*"),
        read("scripts.list", "Scripts lancés et gardés.", "limit:n"),
        read("scripts.run", "Un script lancé.", "id:s*"),
        change("scripts.keep", "Garde un script comme fonction.", "id:s* module:s* name:s* description:s params:a new:b"),
        shown(gone("scripts.remove", "Supprime un script gardé.", "reference:s*"), "scripts.list", "reference"),
        gone("db.dropModule", "Supprime les tables d’un module.", "module:s*"),
        change("db.applyMigrations", "Applique les migrations en attente.", ""),
        read("events.deliveries", "Événements livrés entre modules.", "limit:n"),
        read("journal.recentRuns", "Dernières exécutions de ce qui tourne seul.", "per:n"),
        change("cli.choose", "Choisit un programme demandé par un module (vide : l’oublier).", "module:s* name:s* path:s"),
        read("cli.list", "Programmes demandés par les modules.", "module:s*"),
        change("cli.installScoop", "Installe un programme par Scoop.", "module:s* name:s*"),
        change("python.restart", "Redémarre le Python d’un module.", "module:s*"),
        read("roster.panel", "Fiche d’un agent vue dans son panneau.", "agent:s*"),
        read("roster.traces", "Traces d’un agent.", "agent:s* limit:n"),
        read("states.overview", "États partagés et leur fraîcheur.", ""),
        change("states.written", "Relit les états nourris par ces fonctions.", "functions:a*"),
        change("states.setMaxAge", "Change l’âge maximal d’un état.", "state:s* seconds:n"),
        gone("themes.delete", "Supprime un thème de l’utilisateur.", "name:s*"),
    ]),
];

/// Commandes déjà portées par un autre outil : on s’en sert, sans la doubler ici.
pub const CARRIED: &[(&str, &str)] = &[
    ("pill.live.start", "screen"),
    ("pill.live.stop", "screen"),
    ("automations.list", "list_automations"),
    ("automations.save", "create_automation"),
    ("automations.remove", "remove_automation"),
    ("automations.report", "automation_reports"),
    ("automations.newScript", "create_automation"),
    ("schedules.declare", "declare_schedule"),
    ("schedules.remove", "remove_schedule"),
    ("webhooks.declare", "declare_webhook"),
    ("webhooks.remove", "remove_webhook"),
    ("meetings.list", "meetings"),
    ("meetings.search", "meetings"),
    ("meetings.get", "meeting_read"),
    ("meetings.transcript", "meeting_read"),
    ("meetings.record.start", "meeting_start"),
    ("meetings.record.stop", "meeting_stop"),
    ("meetings.recording", "meetings"),
    ("meetings.speakers", "meeting_voices"),
    ("meetings.voice.name", "meeting_name"),
    ("meetings.passage.name", "meeting_name"),
    ("meetings.speaker.rename", "meeting_name"),
    ("meetings.voice.keep", "meeting_name"),
    ("meetings.voice.join", "meeting_join"),
    ("meetings.voice.undo", "meeting_undo"),
    ("meetings.voice.play", "meeting_play"),
    ("meetings.voice.sample", "meeting_play"),
    ("meetings.voices.sample", "meeting_play"),
    ("meetings.voices.list", "meeting_voices"),
    ("meetings.voices.rename", "voice_rename"),
    ("meetings.voices.forget", "voice_forget"),
    ("meetings.people.set", "meeting_people"),
    ("meetings.participants.set", "meeting_people"),
    ("meetings.summary.set", "meeting_summary"),
    ("jobs.start", "job_start"),
    ("jobs.list", "jobs"),
    ("jobs.get", "jobs"),
    ("jobs.cancel", "job_cancel"),
    ("voice.speak", "say"),
    ("voice.reply.speak", "say"),
    ("voice.transcribe", "transcribe_audio"),
    ("vision.ask", "look_at_image"),
    ("vision.describe", "look_at_image"),
    ("memory.search", "memory_search"),
    ("memory.read", "memory_read"),
    ("memory.note", "memory_note"),
    ("themes.list", "theme"),
    ("themes.read", "theme"),
    ("themes.save", "theme"),
    ("themes.export", "theme"),
    ("functions.call", "run"),
    ("functions.declare", "declare_function"),
    ("clients.declare", "declare_client"),
    ("clients.save", "declare_client"),
    ("clients.saveInstance", "declare_client"),
    ("clients.validate", "validate_client"),
    ("clients.connect", "connect_client"),
    ("clients.probe", "connect_client"),
    ("vault.save", "vault_store"),
    ("setup.grant", "grant_access"),
    ("marketplace.allowEdits", "edit_module"),
    ("space.snapshot", "space_overview"),
    ("space.placePage", "place_page"),
    ("space.deletePage", "delete_page"),
    ("space.menu.addPage", "user_pages"),
    ("space.menu.addTab", "user_pages"),
    ("space.menu.configure", "user_pages"),
    ("space.menu.remove", "user_pages"),
    ("space.menu.move", "user_pages"),
    ("space.menu.moveTab", "user_pages"),
    ("db.schema", "db_schema"),
    ("journal.list", "read_journal"),
    ("examples.set", "show_examples"),
    ("modules.check", "check"),
    ("roster.list", "agents"),
    ("roster.save", "propose_agent"),
    ("roster.remove", "remove_agent"),
    ("roster.restore", "restore_agent"),
    ("roster.setLook", "set_agent_icon"),
    ("roster.folders.list", "agents"),
    ("roster.notebook", "notebook_read"),
    ("learned.list", "learned_decisions"),
    ("learned.journal", "learned_decisions"),
    ("learned.decide", "learned_decide"),
];

/// Commandes écartées, avec leur raison. `prefixe.*` : toute la famille. Le test de couverture les lit.
#[cfg(test)]
pub const EXCLUDED: &[(&str, &str)] = &[
    ("frame.*", "SDK des pages et des fonctions de module : un agent passe par `alfred run` et les outils."),
    ("ui.*", "Plomberie entre la fenêtre et le cœur."),
    ("agentCode.*", "Plomberie du Code Mode : l’agent l’a déjà (`run`)."),
    ("agentPages.*", "Plomberie des pages agent."),
    ("agentModules.*", "Plomberie des vues de module dans une conversation."),
    ("agentWorkspace.*", "Boutons de l’éditeur et du terminal d’un fil : l’agent a son dossier."),
    ("secrets.*", "Valeurs de secrets : jamais rendues à un agent."),
    ("automations.secret", "Valeur d’un secret (adresse d’une automatisation)."),
    ("automations.rotate", "Rend un nouveau secret."),
    ("webhooks.secret", "Valeur d’un secret."),
    ("webhooks.rotate", "Rend un nouveau secret."),
    ("skillsApm.setToken", "Saisie d’un jeton : seul l’utilisateur la fait."),
    ("ai.secret.list", "Module secret : isolation des données face aux modèles publics (`docs/garde-fous.md`)."),
    ("ai.secret.setModel", "Module secret : un agent ne lève pas l’isolation."),
    ("ai.secret.setModule", "Module secret : un agent ne lève pas l’isolation."),
    ("ai.decide", "Service des fonctions de module."),
    ("ai.oneShot", "Service des fonctions de module."),
    ("pill.state", "Plomberie de la pastille."),
    ("pill.place", "Plomberie de la pastille."),
    ("pill.areas", "Plomberie de la pastille."),
    ("pill.rest", "Plomberie de la pastille."),
    ("pill.drawn", "Plomberie de la pastille."),
    ("pill.undrawn", "Plomberie de la pastille."),
    ("pill.accent", "Plomberie de la pastille."),
    ("pill.home", "Plomberie de la pastille."),
    ("pill.work", "La coquille suit le travail des fils."),
    ("pill.report", "La coquille rend compte d’un tour."),
    ("pill.settled", "La coquille demande si un tour suit une question répondue."),
    ("pill.activities.turnEnded", "La coquille signale la fin d’un tour."),
    ("pill.seen", "Ce que l’utilisateur regarde."),
    ("pill.media", "Plomberie de la pastille : où en est le lecteur."),
    ("pill.video", "Lien suivi dans la pastille : `screen` pilote la vidéo."),
    ("pill.left", "Ce que l’utilisateur regarde."),
    ("pill.typed", "Saisie de l’utilisateur."),
    ("pill.typed.sent", "Saisie de l’utilisateur."),
    ("pill.submit", "Saisie de l’utilisateur."),
    ("pill.send", "Fin de sa dictée."),
    ("pill.talk", "Ouvre sa saisie."),
    ("pill.answer", "Réponse de l’utilisateur à une question : l’agent ne répond pas à sa place."),
    ("pill.approve", "Accord de l’utilisateur : l’agent ne se l’accorde pas."),
    ("pill.change", "Demande de changement de l’utilisateur."),
    ("pill.undo", "Geste de la pastille (AP-171, outil `screen`)."),
    ("pill.stack", "Geste de la pastille (AP-171)."),
    ("pill.dismiss", "Geste de la pastille (AP-171)."),
    ("pill.close", "Geste de la pastille (AP-171)."),
    ("pill.open", "Geste de la pastille (AP-171)."),
    ("pill.read", "Geste de la pastille (AP-171)."),
    ("pill.show", "Geste de la pastille (AP-171)."),
    ("pill.reveal", "Geste de la pastille (AP-171)."),
    ("pill.forget", "Question retirée : `close_question` la retire."),
    ("pill.withdraw", "Plomberie de la saisie."),
    ("pill.preview", "Geste de la pastille (AP-171)."),
    ("pill.meeting", "Geste de la pastille (AP-171) : la réunion en grand."),
    ("pill.icon", "Clic sur l’icône."),
    ("pill.menu", "Menu de l’icône."),
    ("pill.link", "Lien suivi dans la pastille : `links.open`."),
    ("pill.file", "Fichier montré dans la pastille : `files.open`."),
    ("pill.copy", "Presse-papiers de l’utilisateur : le harnais a le sien."),
    ("pill.shortcuts.pause", "Pause pendant la saisie d’un raccourci."),
    ("pill.live.silence", "Coupe la phrase en cours : geste de la pastille."),
    ("agents.start", "Sessions des harnais : `delegate`, `send_to_agent`."),
    ("agents.send", "Sessions des harnais : `send_to_agent`."),
    ("agents.steer", "Sessions des harnais."),
    ("agents.answer", "Réponse de l’utilisateur à une carte du harnais."),
    ("agents.cancel", "Demande un identifiant de session interne : `pill.activities.stop` le fait."),
    ("agents.close", "Sessions des harnais."),
    ("agents.stopTask", "Demande un identifiant de session interne : `stop_task`, `pill.activities.stopTask`."),
    ("agents.taskOutput", "Demande un identifiant de session interne : `read_report`."),
    ("agents.models", "Liste des modèles d’un harnais, pour la saisie."),
    ("agents.servers", "Serveurs d’un harnais, pour la saisie."),
    ("agents.probe", "État d’un harnais, pour les formulaires."),
    ("agents.skills", "Autocomplétion de la saisie."),
    ("agents.coordinator.set", "Réglage d’un fil par la coquille."),
    ("agents.tasks.*", "Tâches confiées : `delegate`, `task_status`, `stop_task` et les autres outils de délégation."),
    ("meetings.audio", "Extrait audio pour le lecteur de la page."),
    ("agents.mockupGate.said", "Plomberie des maquettes."),
    ("agents.watches.create", "Outil `wait_for_event`."),
    ("agents.watches.delivered", "Plomberie des suivis."),
    ("agents.watches.pending", "Plomberie des suivis."),
    ("agents.watches.cancelConversation", "La fenêtre l’appelle en rangeant ou supprimant une conversation."),
    ("alfred.plan", "Nom d’événement, pas une commande."),
    ("automations.agentScope", "Périmètre d’un fil, pour la coquille."),
    ("automations.seen", "Marque d’un échec vu par l’utilisateur."),
    ("automations.stoppedNotice", "Message au démarrage."),
    ("badges.list", "Pastilles de compte du menu."),
    ("clients.saveInstance", "Porté par `declare_client`."),
    ("composer.references", "Autocomplétion de la saisie."),
    ("conversations.tidy", "Rangement automatique des vieux tours."),
    ("creator.access", "Droit de créer, vérifié par la coquille."),
    ("creator.check", "Droit de créer, vérifié par la coquille."),
    ("files.read", "Aperçu d’un fichier : le harnais le lit."),
    ("files.readImage", "Aperçu d’un fichier : le harnais le lit."),
    ("files.stat", "Aperçu d’un fichier."),
    ("files.statMany", "Aperçu d’un fichier."),
    ("files.saveCopy", "Sélecteur « Enregistrer sous » : le harnais écrit ses fichiers."),
    ("files.saveExchange", "Fichiers joints à la saisie."),
    ("functions.example", "Données d’exemple, pour la coquille."),
    ("journal.record", "Écriture du journal par la coquille."),
    ("menuZones.list", "Disposition du menu, réglée à la souris."),
    ("menuZones.reorder", "Disposition du menu, réglée à la souris."),
    ("page.brief", "Plomberie de la création de page."),
    ("pages.frameKey", "Plomberie des cadres de page."),
    ("modules.features", "Catalogue de la page Création."),
    ("modules.setup", "Écran d’installation d’un module."),
    ("modules.creatorStatus", "Écran de la page Création."),
    ("voice.library.record.*", "Enregistrement guidé : l’utilisateur parle au micro."),
    ("voice.library.draft.*", "Étapes de cet enregistrement."),
    ("voice.library.add", "Fin de cet enregistrement."),
    ("voice.listen.*", "Dictée au micro de l’utilisateur."),
    ("voice.speak.stop", "`voice.hush` le fait."),
    ("voice.reply.replay", "Bouton d’écoute d’une réponse."),
    ("voice.reply.said", "Phrases dites, pour l’affichage."),
    ("roster.bind", "Plomberie de la coquille (conversation d’un agent)."),
    ("roster.lateral.claim", "Plomberie entre agents."),
    ("roster.lateral.delivered", "Plomberie entre agents."),
    ("roster.previewLook", "Aperçu dans la fiche, rien n’est écrit."),
    ("roster.session.brief", "Plomberie d’une session."),
    ("roster.session.close", "Plomberie d’une session."),
    ("roster.folders.check", "Contrôle de saisie de la fiche."),
    ("states.catalog", "Catalogue pour la page de partage."),
    ("states.feed", "Alimentation des états par la coquille."),
    ("states.freshness", "Âge des données affichées."),
    ("states.renew", "Abonnement d’une page ouverte."),
    ("states.revisit", "Relecture d’une page affichée."),
    ("states.unsubscribe", "Fin d’abonnement d’une page."),
    ("shell.notify", "Outil `notify`."),
    ("space.restore", "Démarrage de l’application."),
    ("space.turnStart", "Photo d’un tour d’agent."),
    ("space.turnEnd", "Photo d’un tour d’agent."),
    ("space.turnChanges", "Fichiers changés par un tour."),
    ("space.undoTurn", "Annuler un tour : bouton de l’utilisateur."),
    ("python.status", "État du Python, pour l’écran."),
];

fn all_entries() -> impl Iterator<Item = &'static Entry> {
    FAMILIES.iter().flat_map(|(_, _, entries)| entries.iter())
}

pub fn find(command: &str) -> Option<&'static Entry> {
    all_entries().find(|entry| entry.command == command)
}

pub fn tool() -> Value {
    json!({
        "name": "app", "group": "capacites",
        "description": "Fait ce que l’utilisateur ferait dans Alfred : automatisations, réunions, conversations, réglages, comptes, ouvrir une page. Sans argument : les familles ; `--family <nom>` : ses commandes ; `--command <nom> --args '{…}'` : la faire. `effect` `irreversible` ou `sortant` : seulement si l’utilisateur l’a demandé pour cette chose précise, sinon `ask_user`.",
        "inputSchema": { "type": "object", "properties": {
            "command": { "type": "string" },
            "family": { "type": "string" },
            "args": { "type": "object" },
        }, "additionalProperties": false },
    })
}

fn argument(spec: &str) -> Value {
    let (name, kind) = spec.split_once(':').unwrap_or((spec, "s"));
    let required = kind.ends_with('*');
    let kind = match kind.trim_end_matches('*') {
        "n" => "number",
        "b" => "boolean",
        "a" => "array",
        "o" => "object",
        "any" => "any",
        _ => "string",
    };
    let mut described = json!({ "name": name, "type": kind });
    if required {
        described["required"] = json!(true);
    }
    described
}

fn help(family: Option<&str>) -> AppResult<Value> {
    let Some(family) = family else {
        return Ok(json!({
            "families": FAMILIES.iter().map(|(id, about, _)| json!({ "family": id, "about": about })).collect::<Vec<_>>(),
            "next": "`alfred app --family <nom>` : les commandes d’une famille.",
        }));
    };
    let Some((id, _, entries)) = FAMILIES.iter().find(|(id, ..)| *id == family) else {
        let known: Vec<&str> = FAMILIES.iter().map(|(id, ..)| *id).collect();
        return Err(AppError::new(format!("Famille inconnue : « {family} ». Familles : {}.", known.join(", "))));
    };
    Ok(json!({
        "family": id,
        "commands": entries.iter().map(|entry| {
            let mut command = json!({ "command": entry.command, "about": entry.about, "effect": entry.kind.word() });
            if !entry.args.is_empty() {
                command["args"] = entry.args.split_whitespace().map(argument).collect();
            }
            for only in ONLY.iter().filter(|only| only.command == entry.command) {
                let system = if only.os == "windows" { "Windows seulement" } else { "Mac seulement" };
                command["system"] = match only.argument {
                    Some(name) => json!(format!("`{name}` : {system}")),
                    None => json!(system),
                };
            }
            command
        }).collect::<Vec<_>>(),
    }))
}

/// Clés dont la valeur texte ne sort jamais, quelle que soit la commande.
const SECRET_KEYS: [&str; 12] = [
    "secret", "token", "password", "apikey", "api_key", "clientsecret", "client_secret", "accesstoken", "refreshtoken",
    "authorization", "cookie", "privatekey",
];
const MASKED: &str = "(masqué)";

/// Retire les valeurs sensibles d’une réponse : champs nommés comme un secret, et identifiants d’une adresse.
pub(crate) fn redact(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (key, child) in object.iter_mut() {
                if child.is_string() && SECRET_KEYS.contains(&key.to_ascii_lowercase().as_str()) {
                    *child = json!(MASKED);
                } else {
                    redact(child);
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(redact),
        Value::String(text) => {
            if let Some(clean) = without_credentials(text) {
                *text = clean;
            }
        }
        _ => {}
    }
}

/// `https://nom:jeton@hote/…` devient `https://(masqué)@hote/…`.
fn without_credentials(text: &str) -> Option<String> {
    let start = text.find("://")? + 3;
    let host = &text[start..];
    let end = host.find(['/', '?', '#', ' ', '"']).unwrap_or(host.len());
    let at = host[..end].rfind('@')?;
    Some(format!("{}{MASKED}{}", &text[..start], &text[start + at..]))
}

/// Cherche, dans une liste, l’élément que désigne `id`, et en donne le titre et la date.
fn described(value: &Value, id: &str) -> Option<Value> {
    match value {
        Value::Object(object) => {
            let designates = ["id", "name", "reference", "file", "module"].iter().any(|key| object.get(*key).and_then(Value::as_str) == Some(id));
            if designates {
                let mut kept = Map::new();
                for key in ["title", "name", "label", "createdAt", "updatedAt", "date", "at", "lastRunAt"] {
                    if let Some(value) = object.get(key).filter(|value| value.is_string() || value.is_number()) {
                        kept.insert(key.to_string(), value.clone());
                    }
                }
                if !kept.is_empty() {
                    return Some(Value::Object(kept));
                }
            }
            object.values().find_map(|child| described(child, id))
        }
        Value::Array(list) => list.iter().find_map(|child| described(child, id)),
        _ => None,
    }
}

/// Ce qui va disparaître : son titre et sa date quand la liste les donne, sinon les arguments.
async fn doomed(state: &Shared, entry: &Entry, args: &Value) -> Value {
    let Some((list, key)) = entry.preview else { return args.clone() };
    let id = args.get(key).and_then(Value::as_str).unwrap_or_default();
    let listed = match crate::entry::dispatch::dispatch(state.clone(), list, list_args(list, args)).await {
        Ok(listed) => listed,
        // La suppression dira elle-même ce qui ne va pas.
        Err(_) => return args.clone(),
    };
    let mut found = described(&listed, id).unwrap_or_else(|| args.clone());
    redact(&mut found);
    found
}

fn list_args(list: &str, args: &Value) -> Value {
    match list {
        "jobs.list" => json!({ "limit": 500 }),
        "scripts.list" => json!({ "limit": 500 }),
        _ => args.clone(),
    }
}

/// Attente d’une commande longue avant de la laisser finir seule.
const LONG_WAIT: Duration = Duration::from_secs(8);
/// Attente de la fenêtre.
const WINDOW_WAIT: Duration = Duration::from_secs(10);
/// Réponse plus longue : coupée, pour ne pas remplir le contexte.
const MAX_ANSWER: usize = 30_000;

async fn perform(state: &Shared, entry: &'static Entry, args: Value) -> AppResult<Value> {
    match entry.route {
        Route::Core => crate::entry::dispatch::dispatch(state.clone(), entry.command, args).await,
        Route::Long => {
            // `dispatch` ne change pas de fil : il attend sur un fil à part, et y finit si l’agent n’attend plus.
            let (state, runtime) = (state.clone(), tokio::runtime::Handle::current());
            let task = tokio::task::spawn_blocking(move || runtime.block_on(crate::entry::dispatch::dispatch(state, entry.command, args)));
            match tokio::time::timeout(LONG_WAIT, task).await {
                Ok(done) => done.map_err(|_| AppError::new("La commande s’est arrêtée sans répondre."))?,
                Err(_) => Ok(json!({ "running": true, "note": "Le travail continue seul." })),
            }
        }
        Route::Window => {
            let id: String = arg(&args, "id")?;
            let title: Option<String> = opt_arg(&args, "title")?;
            let archived: Option<bool> = opt_arg(&args, "archived")?;
            let action = match (entry.command, &title, archived) {
                ("conversations.delete", ..) => "delete",
                (_, None, None) => return Err(AppError::new("Donner `title` ou `archived`.")),
                _ => "change",
            };
            let payload = json!({ "action": action, "id": id, "title": title, "archived": archived });
            state.ask_ui("app:conversation", payload, WINDOW_WAIT).await.map_err(|error| {
                AppError::new(format!("La fenêtre d’Alfred n’a rien changé : {}", error.message))
            })
        }
    }
}

/// Ce qui part au journal : les arguments, sans valeur sensible ni long texte.
fn journal_args(args: &Value) -> Value {
    fn short(value: &mut Value) {
        match value {
            Value::String(text) if text.chars().count() > 120 => *text = format!("{}…", text.chars().take(120).collect::<String>()),
            Value::Object(object) => object.values_mut().for_each(short),
            Value::Array(list) => list.iter_mut().for_each(short),
            _ => {}
        }
    }
    let mut kept = args.clone();
    if kept.get("key").and_then(Value::as_str).is_some_and(|key| key.len() > 40) || kept.get("capability").is_some() {
        if let Some(object) = kept.as_object_mut() {
            object.remove("key");
        }
    }
    redact(&mut kept);
    short(&mut kept);
    kept
}

pub async fn call(state: &Shared, conversation: &str, args: &Value) -> AppResult<Value> {
    let Some(command) = opt_arg::<String>(args, "command")?.filter(|command| !command.is_empty()) else {
        return help(opt_arg::<String>(args, "family")?.as_deref());
    };
    let Some(entry) = find(&command) else {
        let hint = CARRIED.iter().find(|(known, _)| *known == command).map(|(_, tool)| format!(" Elle se fait par `{tool}`."));
        return Err(AppError::new(format!(
            "Commande inconnue : « {command} ».{} `alfred app` liste les familles.",
            hint.unwrap_or_default()
        )));
    };
    let given = args.get("args").filter(|value| !value.is_null()).cloned().unwrap_or_else(|| json!({}));
    if let Some(elsewhere) = missing_on(std::env::consts::OS, entry.command, &given) {
        return Err(AppError::new(elsewhere));
    }
    // Un module secret reste hors d’atteinte d’un modèle public, comme par les autres outils.
    let hidden = crate::ai::ai_secret::hidden_modules(state, conversation);
    if let Some(module) = crate::entry::agent_tools::hidden::secret_target(&hidden, &given) {
        return Err(crate::ai::ai_secret::refused(&module, "cet agent tourne sur un modèle public, il n’a pas accès à ses données."));
    }
    let doomed = match entry.kind {
        Kind::Irreversible => Some(doomed(state, entry, &given).await),
        _ => None,
    };
    let mut result = perform(state, entry, given.clone()).await?;
    redact(&mut result);
    if !hidden.is_empty() {
        result = crate::entry::agent_tools::hidden::without_hidden(&hidden, result);
    }
    if entry.kind != Kind::Read {
        if entry.command == "settings.set" {
            state.emit("settings:changed", json!({ "key": given.get("key"), "value": given.get("value") }));
        }
        let title = format!("`app` : {}", entry.command);
        let detail = json!({ "conversation": conversation, "args": journal_args(&given), "effect": entry.kind.word() });
        crate::functions::journal(state, "agent", &format!("app:{}", entry.command), true, None, &title, Some(&detail));
    }
    let mut answer = json!({ "command": entry.command, "effect": entry.kind.word() });
    if let Some(doomed) = doomed {
        answer["deleted"] = doomed;
    }
    let text = result.to_string();
    if text.len() > MAX_ANSWER {
        let cut = (0..=MAX_ANSWER).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
        answer["truncated"] = json!(true);
        answer["result"] = json!(&text[..cut]);
    } else {
        answer["result"] = result;
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "agent_app_tests.rs"]
mod tests;
