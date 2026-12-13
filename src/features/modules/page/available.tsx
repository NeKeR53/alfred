/**
 * Modules disponibles dans les marketplaces de modules : leur fiche (en lecture seule) et leur installation, par le
 * parcours d’import existant. Plugins → Modules les liste à côté des modules installés.
 */
import { Download, SquareArrowOutUpRight } from "lucide-react";
import type { DetailSection, StatusMap } from "socle-ui";
import { notify } from "../../../shell/notifications";
import { InstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions } from "../store";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

/** Identifiant de ligne d’un module disponible dans la liste des modules. */
export const availableRowId = (entry: CatalogEntry) => `dispo:${entry.key}`;

export const IN_SPACE: StatusMap = {
  Installé: { label: "Installé", tone: "success" },
  "Mise à jour": { label: "Mise à jour", tone: "info" },
  "Développé ici": { label: "Développé ici", tone: "neutral" },
  Disponible: { label: "Disponible", tone: "neutral" },
  "Même nom déjà là": { label: "Même nom déjà là", tone: "warning" },
  Illisible: { label: "Illisible", tone: "danger" },
};

/** Où en est ce module du catalogue dans l’espace de travail. */
export function inSpace(entry: CatalogEntry): string | null {
  const { module } = entry;
  if (module.error) return "Illisible";
  if (module.own) return "Développé ici";
  if (module.installed) return module.version && module.installed !== module.version ? "Mise à jour" : "Installé";
  if (module.conflict) return "Même nom déjà là";
  return null;
}

/** Cadence d’une planification déclarée, en mots. */
function cadence(schedule: { everyMinutes?: number; everySeconds?: number; at?: string }): string {
  if (schedule.everyMinutes) return `toutes les ${schedule.everyMinutes} min`;
  if (schedule.everySeconds) return `toutes les ${schedule.everySeconds} s`;
  if (schedule.at) return `chaque jour à ${schedule.at}`;
  return "à la demande";
}

export const catalogSections = ({ module }: CatalogEntry): DetailSection[] => [
  {
    id: "configuration",
    title: "Configuration",
    fields: [
      { id: "description", label: "Description", value: module.description },
      ...(module.skill ? [{ id: "skill", label: "Skill", value: `Livre le skill ${module.skill}` }] : []),
      {
        id: "setup",
        label: "Parcours",
        value: module.clients?.length
          ? `${module.clients.length} ${module.clients.length > 1 ? "comptes demandés" : "compte demandé"} après l’import`
          : "Rien à configurer",
      },
      ...(module.blocked ? [{ id: "blocked", label: "Import", value: module.blocked }] : []),
      ...(module.error ? [{ id: "error", label: "Manifeste", value: module.error }] : []),
    ],
  },
  {
    id: "pages",
    title: "Pages",
    summary: module.pages?.length ? String(module.pages.length) : undefined,
    empty: "Aucune page",
    content: shortList(
      "Pages",
      (module.pages ?? []).map((page) => ({
        id: page.id,
        title: page.title,
        subtitle: page.description || undefined,
      })),
    ),
  },
  {
    id: "accounts",
    title: "Comptes",
    empty: "Aucun compte",
    content: shortList(
      "Comptes",
      (module.clients ?? []).map((client) => ({
        id: client.id,
        title: client.label || client.id,
        subtitle: client.optional ? "Facultatif, demandé après l’import" : "Demandé après l’import",
      })),
    ),
  },
  {
    id: "functions",
    title: "Fonctions",
    summary: module.functions?.length ? String(module.functions.length) : undefined,
    empty: "Aucune fonction",
    defaultCollapsed: true,
    content: shortList(
      "Fonctions",
      (module.functions ?? []).map((fn) => ({ id: fn.id, title: fn.id, subtitle: fn.description || undefined })),
    ),
  },
  {
    id: "automations",
    title: "Automatisations",
    empty: "Aucune automatisation",
    content: shortList("Automatisations", [
      ...(module.schedules ?? []).map((schedule) => ({
        id: `schedule:${schedule.id}`,
        title: schedule.description || schedule.id,
        subtitle: cadence(schedule),
      })),
      ...(module.webhooks ?? []).map((webhook) => ({
        id: `webhook:${webhook.id}`,
        title: webhook.description || webhook.id,
        subtitle: "Webhook",
      })),
    ]),
  },
  { id: "share", title: "Partage en équipe", empty: "Se règle après l’import" },
  {
    id: "dependencies",
    title: "Dépendances",
    fields: [
      {
        id: "requires",
        label: "Requiert",
        value: [
          ...(module.requires ?? []).map(
            (requirement) => `${requirement.module}${requirement.minVersion ? ` v${requirement.minVersion}+` : ""}`,
          ),
          ...(module.extends ? [`données de ${module.extends}`] : []),
        ].join(", "),
      },
      {
        id: "installs",
        label: "Importe aussi",
        value: (module.dependencies ?? []).map((step) => `${step.name} v${step.version}`).join(", "),
        hideEmpty: true,
      },
    ],
  },
  { id: "data", title: "Données", empty: "Se crée à l’import" },
];

export const catalogHeader = (entry: CatalogEntry, onInstall: (entry: CatalogEntry) => void) => {
  const state = inSpace(entry);
  const installed = Boolean(entry.module.installed);
  const reason = entry.module.error
    ? "Son manifeste est illisible."
    : entry.module.own
      ? "Ce module est développé dans cet espace de travail."
      : installed
        ? "Déjà installé."
        : entry.module.conflict
          ? "Un module du même nom est déjà dans l’espace de travail."
          : (entry.module.blocked ?? undefined);
  return {
    title: entry.module.name || entry.module.id,
    subtitle: `Marketplace ${entry.marketplace.name}${entry.module.version ? ` · version ${entry.module.version}` : ""}`,
    status: state ? IN_SPACE[state] : { label: "Disponible", tone: "neutral" as const },
    actions: [
      {
        id: "import",
        label: "Installer",
        icon: <Download {...icon} />,
        primary: true,
        disabledReason: reason,
        onPress: () => onInstall(entry),
      },
      ...(installed
        ? [
            {
              id: "open",
              label: "Ouvrir sa fiche dans Modules",
              icon: <SquareArrowOutUpRight {...icon} />,
              onPress: () => openModules({ module: entry.module.id }),
            },
          ]
        : []),
      {
        id: "copy",
        label: "Copier l’adresse du marketplace",
        kind: "copy" as const,
        copyValue: entry.marketplace.url,
      },
    ],
  };
};

/** Fenêtre « Importer » d’un module disponible ; à la fin, la fiche suit le module installé. */
export function InstallFlow({ entry, onClose }: { entry: CatalogEntry; onClose: () => void }) {
  return (
    <InstallDialog
      module={entry.module}
      marketplace={entry.marketplace}
      onClose={onClose}
      onConfirm={async () => {
        await moduleActions.install(entry.marketplace.id, entry.module.id, entry.module.version);
        onClose();
        useModulesPage.setState({ installed: entry.module.id });
        notify({
          title: `${entry.module.name} installé`,
          description: "Sa fiche est dans Modules.",
          tone: "success",
          action: { label: "Ouvrir la fiche", run: () => openModules({ module: entry.module.id }) },
        });
      }}
    />
  );
}
