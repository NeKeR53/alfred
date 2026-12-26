import { ActivityGroup, type ActivityItem, type ActivityKind, type ActivityStatus, ActivityVisual } from "socle-ui";
import { useShallow } from "zustand/react/shallow";
import { messages } from "../../i18n";
import type { ActivityAction, AgentTask } from "./harness";
import { numberedText, searchFindings, testChecks, webPages } from "./lib/activityOutput";
import { isAgentFileReference } from "./lib/agentFileLinks";
import { activityImageOutput } from "./lib/chatImages";
import type { TurnItem } from "./model";
import { openWork } from "./openedWork";
import { useAgents } from "./store";
import { ConversationFiles } from "./transcript/ConversationFiles";
import { ConversationImages } from "./transcript/ConversationImages";
import { useConversationResources } from "./transcript/resources";

/**
 * Activités de l’agent, en un seul `ActivityGroup` de Socle (D-741, D-743) : une ligne, pour 3 appels comme pour 70.
 * En cours, l’action et le temps ; fini, une icône et un nombre par sorte. Dépliée, une ligne par appel ; un clic y
 * dessine ce que l’appel a donné, sur place, avec ses images et ses fichiers et le lien vers le fichier lu ou modifié.
 */
export type Activity = Extract<TurnItem, { kind: "activity" }>;

/**
 * Titre d’une activité, comme `activityTitle` de OneApp : une commande se lit « Exécuté {commande} », que le détail
 * soit le texte de la commande (Codex) ou ses paramètres JSON.
 */
function activityTitle(activity: Activity): string {
  const title = activity.title || messages().agent.activity.tool;
  if (!/^(?:command|commande|exec_command|terminal|shell|run command)$/i.test(title.trim()) || !activity.detail)
    return title;
  try {
    const input: unknown = JSON.parse(activity.detail);
    if (typeof input === "string") return `Exécuté ${input}`;
    if (input && typeof input === "object") {
      const object = input as Record<string, unknown>;
      const command = object.command ?? object.cmd;
      if (typeof command === "string" && command.trim()) return `Exécuté ${command}`;
    }
  } catch {
    // Le détail est directement le texte de la commande.
    if (activity.detail.trim()) return `Exécuté ${activity.detail}`;
  }
  return title;
}

export function hasActivityOutput(activity: Activity): boolean {
  return Boolean(
    activity.detail?.trim() || activity.content?.trim() || activity.images?.length || activity.files?.length,
  );
}

export function isRunning(activity: Activity): boolean {
  return !["completed", "failed", "cancelled", "stopped"].includes(activity.status);
}

/** Titres donnés par le cœur (`src-tauri/src/agents`), reconnus en français. */
const VIEWED_IMAGE = "Lecture d’image";
const IMAGE_TITLES: ReadonlySet<string> = new Set([VIEWED_IMAGE, "Génération d’image", "Image de l’agent"]);

/** Sorte Socle d’une activité, qui choisit son icône et le mouvement des neuf carrés (D-740). */
function activityKind(activity: Activity): ActivityKind {
  if (activity.activityKind === "analysis") return "think";
  if (activity.activityKind === "command") return "command";
  if (activity.activityKind === "file") return "edit";
  if (activity.activityKind === "search") return "web";
  if (activity.activityKind === "agent") return "delegate";
  if (IMAGE_TITLES.has(activity.title)) return "image";
  const title = activityTitle(activity);
  if (/^(ran|run|exécuté|execute|commande|command|bash|shell|powershell|terminal)(?:\s|$)/i.test(title))
    return "command";
  if (/^(read|lire|lecture|lu|view)\b/i.test(title)) return "read";
  if (/^(edited|edit|modified|modifier|modifié|écrit|write|patch|apply_patch|multiedit)\b/i.test(title)) return "edit";
  if (/^(ls|list|listé|lister|glob|listfiles)\b/i.test(title)) return "list";
  if (/^(searched|search|recherché|recherche|chercher|grep|websearch)\b/i.test(title)) return "search";
  return "other";
}

/**
 * Verbes des titres qu’Alfred compose (« Exécuté npm test ») et de ceux qu’il reconnaît chez un harnais (« Read a.ts »),
 * affichés dans la langue en cours. Le titre reste tel quel pour être reconnu ; seul le verbe montré change.
 */
type Verb = "ran" | "read" | "edited" | "searched" | "listed" | "web" | "delegated" | "viewed";

const SHOWN_VERB: Record<string, Verb> = {
  exécuté: "ran",
  ran: "ran",
  run: "ran",
  lu: "read",
  lire: "read",
  read: "read",
  "lecture de": "read",
  modifié: "edited",
  modified: "edited",
  edited: "edited",
  recherché: "searched",
  searched: "searched",
  listé: "listed",
};

/** « Lit » pendant, « Lu » après. */
function verbOf(key: Verb, status: ActivityStatus): string {
  const { verbs, verbsNow } = messages().agent.activity;
  return (status === "running" ? verbsNow : verbs)[key];
}

function shownVerb(verb: string, status: ActivityStatus): string {
  const key = SHOWN_VERB[verb.toLowerCase()];
  return key ? verbOf(key, status) : verb;
}

function activityStatus(activity: Activity): ActivityStatus {
  if (activity.status === "failed") return "error";
  if (["cancelled", "stopped"].includes(activity.status as string)) return "stopped";
  return isRunning(activity) ? "running" : "done";
}

/**
 * Ce qu’un appel a donné, dessiné sous sa ligne (D-743). Lu dans sa sortie au dépli seulement : une sortie longue ne
 * coûte rien tant que sa ligne est fermée.
 */
function ActivityOutput({ kind, output, mark }: { kind: ActivityKind; output: string; mark?: string }) {
  if (kind === "read") return <ActivityVisual type="lines" {...numberedText(output)} />;
  const items = kind === "search" ? searchFindings(output) : undefined;
  if (items) return <ActivityVisual type="results" items={items} {...(mark ? { mark } : {})} />;
  const pages = kind === "web" ? webPages(output) : undefined;
  if (pages) return <ActivityVisual type="pages" items={pages} />;
  const checks = kind === "command" ? testChecks(output) : undefined;
  return (
    <>
      {checks ? <ActivityVisual type="checks" {...checks} /> : null}
      <ActivityVisual type="lines" text={output} />
    </>
  );
}

/** Verbe et objet d’un appel que le cœur nomme par un titre fixe : recherche web, délégation, image regardée. */
function namedCall(activity: Activity, status: ActivityStatus): { verb: string; object?: string } | undefined {
  const object = activity.detail?.trim().split("\n")[0];
  if (!object) return undefined;
  if (activity.activityKind === "search")
    return { verb: verbOf(/^https?:/i.test(object) ? "read" : "web", status), object };
  if (activity.activityKind === "agent") return { verb: verbOf("delegated", status), object };
  if (activity.title === VIEWED_IMAGE)
    return { verb: verbOf("viewed", status), object: object.split(/[\\/]/).pop() || object };
  return undefined;
}

/** Verbe en tête d’un titre (« Exécuté npm test », « Read src/a.ts ») : il se sépare de l’objet, en chasse fixe. */
const LEADING_VERB =
  /^(Exécuté|Lu|Lire|Read|Modifié|Modified|Edited|Écrit|Recherché|Searched|Listé|Ran|Run)\s+([\s\S]+)$/i;

/** Une commande ou une demande plus longue se coupe sur sa ligne : le détail la redonne en entier. */
const MAX_SAID = 90;

/** Ligne Socle d’une activité : verbe, objet, état, sortie, et ses images et fichiers en pièces. */
export function activityItem(activity: Activity, onOpenFile?: (path: string) => void): ActivityItem {
  const title =
    activityTitle(activity)
      .replace(/\s*\n\s*/g, " ")
      .trim() || messages().agent.activity.tool;
  const split = LEADING_VERB.exec(title);
  const status = activityStatus(activity);
  const kind = activityKind(activity);
  const named = namedCall(activity, status);
  const output = activityImageOutput(activity.content ?? "");
  // La ligne dit déjà la commande ou l’objet : le détail ne les répète que s’ils n’y tiennent pas.
  const said = named?.object ?? (kind === "command" ? split?.[2] : undefined);
  const given = activity.detail?.trim();
  const detail = said && given && said.length <= MAX_SAID && !given.trimEnd().includes("\n") ? undefined : given;
  const drawn = output.text.trim();
  // « Read src/page.tsx » : le chemin du titre s’ouvre d’un clic.
  const fileTitle = FILE_TITLE.exec(activity.title ?? "");
  const openable = fileTitle && onOpenFile && isAgentFileReference(fileTitle[2]) ? fileTitle[2] : undefined;
  return {
    id: activity.id,
    kind,
    verb:
      openable && fileTitle
        ? shownVerb(fileTitle[1], status)
        : (named?.verb ?? (split ? shownVerb(split[1], status) : title)),
    object: openable ?? named?.object ?? split?.[2],
    ...(openable && onOpenFile ? { onObjectPress: () => onOpenFile(openable) } : {}),
    status,
    ...(drawn
      ? {
          visual: (
            <>
              {detail ? <ActivityVisual type="lines" text={detail} /> : null}
              <ActivityOutput kind={kind} output={drawn} />
            </>
          ),
        }
      : detail
        ? { detail }
        : {}),
    attachments: activityAttachments(activity, [...(activity.images ?? []), ...output.images]),
  };
}

/** Images et fichiers produits par l’outil, sous le texte de sa sortie. */
function activityAttachments(activity: Activity, images: readonly string[]) {
  const t = messages().agent.activity;
  const title = activity.title || t.theTool;
  if (!images.length && !activity.files?.length) return undefined;
  return (
    <>
      <ConversationImages images={images} label={t.imagesOf(title)} />
      {activity.files?.length ? <ConversationFiles files={activity.files} label={t.filesOf(title)} /> : null}
    </>
  );
}

/** Fichiers lus ou modifiés par une activité : ses actions, ou les chemins du détail d’une modification. */
function fileActions(activity: Activity): ActivityAction[] {
  const actions: ActivityAction[] = activity.actions?.length
    ? activity.actions
    : activity.activityKind === "file" && activity.detail
      ? activity.detail
          .split("\n")
          .filter(Boolean)
          .map((path) => ({ type: "edit" as const, path }))
      : [];
  return Array.from(new Map(actions.map((action) => [JSON.stringify(action), action])).values());
}

const ACTION_VERB = { read: "read", edit: "edited", search: "searched" } as const;
const ACTION_KIND = { read: "read", edit: "edit", search: "search", listFiles: "list" } as const;
const actionFile = (action: ActivityAction) =>
  action.type === "read" || action.type === "edit" ? action.path?.split(/[\\/]/).pop() || action.path : action.path;
/** « Read src/page.tsx », « Modifié notes.md » : le chemin du titre. */
const FILE_TITLE = /^(Read|Lire|Lecture de|Edited|Modified|Modifié)\s+(\S+)(.*)$/i;

/** Lignes Socle d’une activité : une par fichier touché, le fichier s’ouvrant d’un clic ; sinon une seule. */
export function activityItems(activity: Activity, onOpenFile?: (path: string) => void): ActivityItem[] {
  const actions = fileActions(activity);
  if (!actions.length) return [activityItem(activity, onOpenFile)];
  const status = activityStatus(activity);
  // La sortie d’un appel à plusieurs fichiers n’est celle d’aucun en particulier : elle va sous le dernier.
  const drawn = activityImageOutput(activity.content ?? "").text.trim();
  return actions.map((action, index) => {
    const path = action.path;
    const kind = ACTION_KIND[action.type];
    // Une modification ne montre pas ses lignes (aucune différence Git dans le fil) : elle ouvre le fichier. Un échec
    // garde sa raison.
    const output = index === actions.length - 1 && (kind !== "edit" || status === "error") ? drawn : "";
    const openable = path && onOpenFile && (action.type === "read" || action.type === "edit");
    return {
      id: `${activity.id}:${index}`,
      kind,
      status,
      verb: verbOf(ACTION_VERB[action.type as keyof typeof ACTION_VERB] ?? "listed", status),
      object: [action.query, actionFile(action)].filter(Boolean).join(" "),
      ...(openable ? { onObjectPress: () => onOpenFile(path) } : {}),
      ...(output
        ? {
            visual: (
              <ActivityOutput
                kind={actions.length > 1 ? "command" : kind}
                output={output}
                {...(action.query ? { mark: action.query } : {})}
              />
            ),
          }
        : {}),
    };
  });
}

const NO_WORK: readonly string[] = [];

/**
 * Travail lancé par chaque activité, ou rien (AP-142) : par l’identifiant de l’activité quand le harnais le donne ;
 * sinon (OpenCode), par la mission ou le titre.
 */
function worksOf(activities: readonly Activity[], tasks: Record<string, AgentTask> | undefined): readonly string[] {
  const agents = Object.values(tasks ?? {}).filter((task) => task.kind === "agent");
  if (!agents.length) return NO_WORK;
  return activities.map((activity) => {
    const task =
      agents.find((known) => known.itemId === activity.id) ??
      (activity.activityKind === "agent" && activity.detail
        ? agents.find((known) => !known.itemId && [known.detail, known.title].includes(activity.detail))
        : undefined);
    return task?.taskId ?? "";
  });
}

export function Activities({
  activities,
  live = false,
  startedAt,
  durationMs,
  onOpenFile,
}: {
  activities: readonly Activity[];
  /** Le tour continue : un appel encore en cours se voit sur la ligne. Faux : plus rien ne tourne. */
  live?: boolean;
  /** L’agent travaille encore à cette suite, depuis ce moment : les neuf carrés et le temps sont sur sa ligne. */
  startedAt?: number;
  /** Durée du travail, une fois fini. */
  durationMs?: number;
  /** Ouvre un fichier lu ou modifié par l’agent ; sans lui, les chemins restent du texte. */
  onOpenFile?: (path: string) => void;
}) {
  const { conversation } = useConversationResources();
  const works = useAgents(
    useShallow((state) => (conversation ? worksOf(activities, state.runtime[conversation]?.tasks) : NO_WORK)),
  );
  const items = activities.flatMap((activity, index) => {
    const lines = activityItems(activity, onOpenFile);
    const work = works[index];
    if (!work || !conversation) return lines;
    return lines.map((line) => ({ ...line, onOpenAgent: () => openWork(conversation, work) }));
  });
  return (
    <ActivityGroup
      items={items}
      {...(startedAt !== undefined ? { isRunning: true } : live ? {} : { isRunning: false })}
      {...(startedAt === undefined ? {} : { startedAt })}
      {...(durationMs === undefined ? {} : { durationMs })}
    />
  );
}
