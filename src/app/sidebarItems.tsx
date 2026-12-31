/** Entrées du menu de gauche : sections, zones des pages et agents. */

import { MoreHorizontal } from "lucide-react";
import type { ReactElement, ReactNode } from "react";
import { Sidebar } from "socle-ui";
import { type AgentGlyph, agentIconOf } from "../features/roster/agentIcon";
import { ALFRED_AGENT } from "../features/roster/store";
import { messages } from "../i18n";
import type { CreatedSection, ResolvedSection, SectionColor } from "../lib/types";
import { sectionCount } from "../shell/badges";
import { listIcon, NamedIcon, SectionIcon } from "../shell/icons";
import type { ZoneRow } from "../shell/MenuZone";
import { type MenuZone, orderedEntries, sectionZone } from "../shell/menuZones";
import { runZoneAction } from "../shell/PageZones";
import type { AgentEntry } from "../shell/types";

/** Identifiants de la navigation : une section, une entrée de zone, un agent. */
export const navId = {
  section: (id: string) => `section:${id}`,
  entry: (page: string, entry: string) => `entry:${page}\u0000${entry}`,
  /** Entrée d’une section créée par un module : la clé de sa zone (`section:<module>/<id>`) et l’entrée. */
  sectionEntry: (zone: string, entry: string) => `sentry:${zone}\u0000${entry}`,
  modules: "modules",
  /** Entrée d’un agent (AP-15) : son fil. */
  agent: (id: string) => `agent:${id}`,
  activity: "activity",
};

/** Teintes des entrées fixes du bas (D-466). */
export const FIXED_HUES = { modules: "violet", activity: "blue" } as const;

type Rename = (title: string, initial: string, apply: (value: string) => void) => void;

/** Point d’une entrée sans compteur : au travail, ou réponse attendue. */
const zoneIndicator = ({ badge, status }: Pick<ZoneRow, "badge" | "status">) =>
  badge ? undefined : status === "running" ? "activity" : status === "waiting" ? "waiting" : undefined;

/** Une ligne de zone, en sous-page de la section : compteur, ou point pour une entrée au travail ou en attente. */
function zoneItem(id: string, row: ZoneRow, onAction: (action: string) => void) {
  const actions = (row.actions ?? []).slice(0, 2).map((action) => ({
    icon: <NamedIcon name={action.icon} size={14} />,
    label: `${action.label} ${row.label}`,
    onPress: () => onAction(action.id),
  }));
  return (
    <Sidebar.Item
      key={id}
      id={id}
      label={row.label}
      count={row.badge ? row.badge : undefined}
      indicator={zoneIndicator(row)}
      actions={actions.length ? actions : undefined}
    />
  );
}

/**
 * Entrée d’une section, avec les entrées de zone de ses pages visibles en sous-pages, dans l’ordre de ses onglets.
 * `Sidebar` lit les options de ses enfants directs : l’élément est rendu tel quel, sans composant intermédiaire.
 */
export function sectionItem(
  section: ResolvedSection,
  {
    zones,
    counts,
    menu,
    rename,
    hue,
  }: {
    hue: SectionColor;
    zones: Record<string, MenuZone>;
    counts: Record<string, number>;
    menu: ReactNode;
    rename: Rename;
  },
) {
  const entries = section.pages
    .filter((page) => !page.hidden && zones[page.reference]?.entries.length)
    .flatMap((page) =>
      orderedEntries(zones[page.reference]).map((entry) =>
        zoneItem(navId.entry(page.reference, entry.id), entry, (action) => {
          if (action !== "rename") return runZoneAction(page.reference, entry, action);
          rename(messages().shell.renameNamed(entry.label), entry.label, (value) => {
            const next = value.trim();
            if (next && next !== entry.label) runZoneAction(page.reference, entry, "rename", next);
          });
        }),
      ),
    );
  const count = sectionCount(counts, section.pages);
  return (
    <Sidebar.Item
      key={section.id}
      id={navId.section(section.id)}
      icon={<SectionIcon section={section} size={16} />}
      hue={hue}
      label={section.label}
      count={count > 0 ? count : undefined}
      actions={[
        {
          icon: <MoreHorizontal size={16} aria-hidden="true" />,
          label: messages().shell.sectionActions(section.label),
          menu,
        },
      ]}
    >
      {entries.length ? entries : undefined}
    </Sidebar.Item>
  );
}

/**
 * Section créée par un module (`menu.addSection`) : un titre repliable (`Sidebar.Section`), avec ses entrées dessous
 * en éléments de navigation. Sans entrée, Socle ne l’affiche pas.
 */
export function createdSectionNode(created: CreatedSection, zone: MenuZone | undefined, rename: Rename) {
  const key = sectionZone(created.module, created.id);
  const entries = zone ? orderedEntries(zone) : [];
  return (
    <Sidebar.Section
      key={key}
      id={`created:${created.module}/${created.id}`}
      title={created.title}
      limit={zone?.visible}
    >
      {entries.map((entry) => {
        const actions = (entry.actions ?? []).slice(0, 2).map((action) => ({
          icon: <NamedIcon name={action.icon} size={14} />,
          label: `${action.label} ${entry.label}`,
          onPress: () => {
            if (action.id !== "rename") return runZoneAction(key, entry, action.id);
            rename(messages().shell.renameNamed(entry.label), entry.label, (value) => {
              const next = value.trim();
              if (next && next !== entry.label) runZoneAction(key, entry, "rename", next);
            });
          },
        }));
        return (
          <Sidebar.Item
            key={entry.id}
            id={navId.sectionEntry(key, entry.id)}
            // Un élément de navigation a toujours une icône : celle de l’entrée, sinon un point.
            icon={<NamedIcon name={entry.icon ?? "dot"} size={16} />}
            label={entry.label}
            count={entry.badge ? entry.badge : undefined}
            indicator={zoneIndicator(entry)}
            actions={actions.length ? actions : undefined}
          />
        );
      })}
    </Sidebar.Section>
  );
}

/**
 * Icônes des agents de la section Agents : un seul élément par icône, pour que leurs entrées (mémorisées) ne se
 * redessinent pas. Alfred a son smoking, Builder son marteau, chaque fiche l’icône de son métier (AP-52).
 */
const entryIcons = new Map<AgentGlyph, ReactElement>();
export function agentEntryIcon({ id, icon, iconUrl, glyph }: AgentEntry): ReactElement {
  // Un logo (D-722) : celui d’une entrée de page, qui retombe sur l’icône par défaut s’il ne se lit pas.
  if (iconUrl) return <SectionIcon section={{ iconUrl, icon: null }} size={16} />;
  // Un composant par icône, dessins compris : c’est la clé.
  const Glyph = agentIconOf(id, icon, glyph);
  const known = entryIcons.get(Glyph) ?? listIcon(Glyph);
  entryIcons.set(Glyph, known);
  return known;
}

/**
 * Ce qu’un agent a à dire (AP-107) : le nombre de ses questions et de ses échecs pas encore vus (A-32), et l’anneau de
 * son carré, plein quand il attend une réponse, qui tourne quand il travaille.
 */
export function agentSigns(entry: AgentEntry) {
  const count = entry.questions + (entry.alerts ?? 0);
  return {
    count: count > 0 ? count : undefined,
    indicator: entry.questions > 0 ? ("waiting" as const) : entry.working ? ("activity" as const) : undefined,
  };
}

/** Couleur du trait d’un agent (D-880). Alfred, et un agent sans couleur choisie, sont à l’encre du texte. */
export const agentHue = (entry: AgentEntry) => (entry.id === ALFRED_AGENT ? undefined : entry.hue);
