/** SDK : barre du haut : recherche, actions et résumé. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { onShellEvent, request } from "./bridge";
import { shell } from "./page";
import { matchesSearch, searchTerms } from "./textSearch";

export interface TopBarSearchOptions {
  /** Nom accessible du champ : « Rechercher un ticket ». Par défaut « Rechercher dans la page ». */
  label?: string;
  /** Texte grisé du champ vide. Par défaut « Rechercher… ». */
  placeholder?: string;
}

export interface TopBarSearchHandle {
  /** Change le texte du champ (vide pour l’effacer). */
  setQuery(query: string): void;
  /** Retire le champ de la barre du haut. */
  dispose(): void;
}

interface DeclaredSearch {
  options: TopBarSearchOptions;
  onQuery: (query: string) => void;
  onRefused?: (error: Error) => void;
  /** Texte propre à cette déclaration ; `null` tant qu’elle n’a pas reçu celui que la coquille a retenu. */
  query: string | null;
}

/** Recherches déclarées par le cadre : la plus récente (une sous-page par-dessus sa page) tient la barre du haut. */
const declaredSearches: DeclaredSearch[] = [];
let listeningSearch = false;

function showTopSearch() {
  const top = declaredSearches.at(-1);
  if (!top) {
    void request("shell.search.remove").catch(() => undefined);
    return;
  }
  const { label, placeholder } = top.options;
  void request<{ query: string }>("shell.search.declare", { label, placeholder }).then(
    (result) => {
      if (declaredSearches.at(-1) !== top) return;
      // La page a déjà son texte (elle l’a changé, ou elle revient au premier plan) : la barre le reprend.
      if (top.query !== null) {
        void request("shell.search.set", { query: top.query }).catch(() => undefined);
      } else if (typeof result?.query === "string") {
        top.query = result.query;
        top.onQuery(result.query);
      }
    },
    (error: Error) => {
      if (!top.onRefused) throw error;
      top.onRefused(error);
    },
  );
}

/**
 * Bas niveau de `useTopBarSearch` (gabarits) : déclare une recherche à la coquille, qui l’affiche dans la barre du
 * haut et rappelle `onQuery` à chaque frappe, et d’emblée avec le texte retenu de la page. Une recherche déclarée
 * ensuite (sous-page) prend la barre jusqu’à son `dispose`, puis la précédente revient avec son texte.
 */
export function declareTopBarSearch(
  options: TopBarSearchOptions,
  onQuery: (query: string) => void,
  /** Refus de la coquille (un panneau) ; sans lui, le refus remonte comme une erreur de la page. */
  onRefused?: (error: Error) => void,
): TopBarSearchHandle {
  if (!listeningSearch) {
    listeningSearch = true;
    onShellEvent("search", (payload) => {
      const query = (payload as { query?: unknown } | null)?.query;
      const top = declaredSearches.at(-1);
      if (!top || typeof query !== "string") return;
      top.query = query;
      top.onQuery(query);
    });
  }
  const entry: DeclaredSearch = { options, onQuery, onRefused, query: null };
  declaredSearches.push(entry);
  showTopSearch();
  return {
    setQuery(query) {
      if (!declaredSearches.includes(entry)) return;
      entry.query = query;
      onQuery(query);
      if (declaredSearches.at(-1) === entry) void request("shell.search.set", { query }).catch(() => undefined);
    },
    dispose() {
      const index = declaredSearches.indexOf(entry);
      if (index < 0) return;
      const wasTop = index === declaredSearches.length - 1;
      declaredSearches.splice(index, 1);
      if (wasTop) showTopSearch();
    },
  };
}

// --- Actions de la barre du haut ----------------------------------------------------------------------------------

/**
 * Ce que la coquille sait d’une action de la barre du haut : jamais la fonction, seulement de quoi la dessiner.
 * `icon` est le nom d’une icône Lucide (« Download ») ; sans icône, l’action va dans le menu « ⋯ ».
 */
export interface TopBarActionDescriptor {
  id: string;
  label: string;
  icon?: string;
  primary?: boolean;
  danger?: boolean;
  disabled?: boolean;
  /** L’action tourne (attente affichée sur son bouton). */
  running?: boolean;
  /** Bascule de vue : les actions d’un même groupe sont des boutons accolés ; `selected` marque la vue affichée. */
  group?: string;
  selected?: boolean;
  /** Action normée du socle (D-499) que la coquille dessine : icône, F5 et Mod+R pour `refresh`. */
  kind?: "refresh" | "openFolder" | "openEditor";
}

/**
 * Une action de la barre du haut telle que la page l’écrit : une `Action` de `socle-ui` (`{ id, label, icon, onPress,
 * primary, danger, confirm, isDisabled, isHidden }`). Les anciens noms (`onClick`, `disabled`, `hidden`) restent lus.
 */
export interface TopBarAction {
  id?: string;
  label: string;
  /** Icône Lucide : l’élément (`<Download size={16} />`) ou le composant (`Download`), dont la coquille dessine l’icône de même nom. */
  icon?: unknown;
  primary?: boolean;
  danger?: boolean;
  isDisabled?: boolean;
  isHidden?: boolean;
  /** Bascule de vue : même `group` pour ses boutons, `selected` pour la vue affichée. */
  group?: string;
  selected?: boolean;
  /** Question posée avant d’agir ; une action `danger` est confirmée, sauf `false` : la page pose sa question elle-même. */
  confirm?: false | string | { title: string; message?: string; confirmLabel?: string };
  /** Notification après réussite : « Export terminé ». */
  success?: string;
  /**
   * Action normée de `socle-ui` (D-499) : la coquille fixe l’icône. `refresh` : F5 et Mod+R, attente pendant
   * `isRefreshing`. `copy` : le cadre copie `copyValue`, puis appelle `onPress` s’il est donné.
   */
  kind?: "refresh" | "copy" | "openFolder" | "openEditor";
  /** `kind: "copy"` : texte copié, ou fonction qui le donne au moment du clic. */
  copyValue?: string | (() => string | Promise<string>);
  /** `kind: "refresh"` : relecture en cours. */
  isRefreshing?: boolean;
  onPress?: () => unknown;
  /** @deprecated Ancien nom de `onPress`. */
  onClick?: () => unknown;
  /** @deprecated Ancien nom de `isDisabled`. */
  disabled?: boolean;
  /** @deprecated Ancien nom de `isHidden`. */
  hidden?: boolean;
  /** @deprecated Ancienne conséquence de `confirm` : passer `confirm: { title, message }`. */
  confirmMessage?: string;
}

const isHidden = (action: TopBarAction) => Boolean(action.isHidden ?? action.hidden);
const isDisabled = (action: TopBarAction) => Boolean(action.isDisabled ?? action.disabled);

/** Nom de l’icône Lucide : celui du composant, ou du composant d’un élément (`<Download />`). */
function iconName(icon: unknown): string | undefined {
  if (!icon || (typeof icon !== "object" && typeof icon !== "function")) return undefined;
  const element = icon as { type?: unknown; $$typeof?: unknown };
  const component = (element.$$typeof && element.type ? element.type : icon) as { displayName?: string; name?: string };
  if (typeof component !== "object" && typeof component !== "function") return undefined;
  return component.displayName ?? (component.name && component.name !== "Object" ? component.name : undefined);
}

/** Description sans fonction d’actions de page, avec un identifiant stable par position et libellé. */
export function describeTopBarActions(
  actions: ReadonlyArray<TopBarAction>,
  running?: string | null,
): TopBarActionDescriptor[] {
  return actions
    .filter((action) => !isHidden(action))
    .map((action, index) => {
      const id = `${index}:${action.label}`;
      // Une copie se fait dans le cadre : la coquille n’en reçoit que l’icône.
      const icon = iconName(action.icon) ?? (action.kind === "copy" ? "Copy" : undefined);
      const kind = action.kind && action.kind !== "copy" ? action.kind : undefined;
      return {
        id,
        label: action.label,
        ...(icon ? { icon } : {}),
        ...(kind ? { kind } : {}),
        ...(action.primary ? { primary: true } : {}),
        ...(action.danger ? { danger: true } : {}),
        ...(isDisabled(action) ? { disabled: true } : {}),
        ...(running === id || (action.kind === "refresh" && action.isRefreshing) ? { running: true } : {}),
        ...(action.group ? { group: action.group, selected: action.selected === true } : {}),
      };
    });
}

/** Confirmation que l’hôte du cadre branche sur `useConfirm` de `socle-ui` (une modale dans le cadre). */
export interface FrameConfirmOptions {
  title: string;
  message?: string;
  confirmLabel: string;
  tone?: "danger" | "default";
}
let frameConfirm: ((options: FrameConfirmOptions) => Promise<boolean>) | null = null;

/** Réservé à l’hôte du cadre : la confirmation des actions de la barre du haut. */
export function setFrameConfirm(confirm: ((options: FrameConfirmOptions) => Promise<boolean>) | null) {
  frameConfirm = confirm;
}

function errorText(error: unknown): string | undefined {
  if (error instanceof Error) return error.message;
  return typeof error === "string" ? error : undefined;
}

/**
 * Notification d’échec d’une action, à passer aux gabarits de `socle-ui` : `onActionError={notifyActionError}`. Le
 * gabarit rend l’erreur ; Alfred l’affiche (toast et cloche) : « « Supprimer » n’a pas abouti ».
 */
export function notifyActionError(action: { label: string }, error?: unknown) {
  const description = errorText(error);
  void shell
    .notify({ title: `« ${action.label} » n’a pas abouti`, ...(description ? { description } : {}), tone: "error" })
    .catch(() => undefined);
}

/** Exécute une action comme une `ActionBar` : confirmation (`danger`, `confirm`), puis `success` ou l’échec notifié. */
export async function runTopBarAction(action: TopBarAction): Promise<void> {
  if (action.confirm !== false && (action.danger || action.confirm)) {
    const asked =
      typeof action.confirm === "object"
        ? action.confirm
        : { title: action.confirm ?? `${action.label} ?`, message: action.confirmMessage };
    const ok = frameConfirm
      ? await frameConfirm({
          title: asked.title,
          ...(asked.message ? { message: asked.message } : {}),
          confirmLabel: ("confirmLabel" in asked && asked.confirmLabel) || action.label,
          tone: action.danger ? "danger" : "default",
        })
      : true;
    if (!ok) return;
  }
  try {
    if (action.kind === "copy") {
      const raw = action.copyValue;
      await navigator.clipboard.writeText(typeof raw === "function" ? await raw() : (raw ?? ""));
    }
    await (action.onPress ?? action.onClick)?.();
    const success = action.success ?? (action.kind === "copy" ? "Copié" : undefined);
    if (success) void shell.notify({ title: success, tone: "success" }).catch(() => undefined);
  } catch (error) {
    notifyActionError(action, error);
  }
}

let listeningActions = false;
export let activateTopBarAction: ((id: string) => void) | null = null;
export let declaredTopBarActions: ReadonlyArray<TopBarActionDescriptor> = [];

/**
 * Bas niveau de `useTopBarActions` : montre des actions dans la barre du haut d’Alfred et rappelle `onActivate(id)`
 * quand l’utilisateur en choisit une. Une seule série par page : la dernière déclarée.
 */
export function declareTopBarActions(
  descriptors: ReadonlyArray<TopBarActionDescriptor>,
  onActivate: (id: string) => void,
): { update(descriptors: ReadonlyArray<TopBarActionDescriptor>): void; dispose(): void } {
  if (!listeningActions) {
    listeningActions = true;
    onShellEvent("topBarAction", (payload) => {
      const id = (payload as { id?: unknown } | null)?.id;
      if (typeof id === "string") activateTopBarAction?.(id);
    });
  }
  const send = (list: ReadonlyArray<TopBarActionDescriptor>) => {
    declaredTopBarActions = list;
    void request("shell.actions.set", { actions: list }).catch(() => undefined);
  };
  activateTopBarAction = onActivate;
  send(descriptors);
  return {
    update: (list) => {
      if (activateTopBarAction === onActivate) send(list);
    },
    dispose: () => {
      if (activateTopBarAction !== onActivate) return;
      activateTopBarAction = null;
      declaredTopBarActions = [];
      void request("shell.actions.set", { actions: [] }).catch(() => undefined);
    },
  };
}

/**
 * Actions de la page dans la barre du haut d’Alfred (zone `topbar` de Socle) : icônes avec infobulle, menu « … »
 * (actions sans icône, destructrices, ou fenêtre étroite) et action principale. La coquille ne reçoit que leur
 * description ; un clic revient à la page, qui exécute l’action comme une `ActionBar` : confirmation d’une action
 * `danger` ou `confirm` (modale de `socle-ui` dans le cadre), attente sur le bouton, notification de `success` ou de
 * l’échec. `options.run` remplace cette exécution. Réservé à une page : un panneau garde ses actions.
 */
export function useTopBarActions(
  actions: ReadonlyArray<TopBarAction>,
  options: { run?: (action: TopBarAction) => unknown } = {},
) {
  const latest = useRef({ actions, run: options.run });
  latest.current = { actions, run: options.run };
  const [running, setRunning] = useState<string | null>(null);
  const handle = useRef<ReturnType<typeof declareTopBarActions> | null>(null);
  const descriptors = describeTopBarActions(actions, running);
  const key = JSON.stringify(descriptors);
  // biome-ignore lint/correctness/useExhaustiveDependencies: la déclaration vit avec la page ; `key` passe ensuite par `update`.
  useEffect(() => {
    const declared = declareTopBarActions(JSON.parse(key), async (id) => {
      const visible = latest.current.actions.filter((action) => !isHidden(action));
      const action = visible.find((item, index) => `${index}:${item.label}` === id);
      if (!action || isDisabled(action)) return;
      setRunning(id);
      try {
        await (latest.current.run ? latest.current.run(action) : runTopBarAction(action));
      } finally {
        setRunning((current) => (current === id ? null : current));
      }
    });
    handle.current = declared;
    return () => {
      declared.dispose();
      if (handle.current === declared) handle.current = null;
    };
  }, []);
  useEffect(() => {
    handle.current?.update(JSON.parse(key));
  }, [key]);
}

/**
 * Vrai quand la page est affichée avec les données d’exemple de son module (mode réglé par l’utilisateur : page
 * d’attente, Réglages › Modules, pastille « Exemple »). Une page qui lit aussi sa propre base y montre alors ses
 * données fictives, jamais mêlées aux vraies. Le cadre est rechargé quand le mode change.
 */
export function isExampleMode(): boolean {
  try {
    return new URLSearchParams(globalThis.location?.search ?? "").get("examples") === "1";
  } catch {
    return false;
  }
}

/**
 * Retiré : la barre du haut n’a plus de résumé (socle-ui 0.4.0, D-253). Le hook reste pour les pages plus anciennes et
 * ne fait rien. Un chiffre clé va dans l’en-tête du gabarit ou dans le contenu de la page.
 * @deprecated
 */
export function useTopBarSummary(_text: string | null | undefined) {}

export interface TopBarSearch {
  /** Texte tapé, tel quel. */
  query: string;
  /** Ses mots, sans casse ni accents (`searchTerms`). */
  terms: string[];
  /** Vrai quand chaque mot apparaît dans un des champs : `items.filter((t) => search.matches(t.titre, t.client))`. */
  matches(...fields: unknown[]): boolean;
  setQuery(query: string): void;
  /** Vide la recherche (« Effacer la recherche » d’un état vide). */
  clear(): void;
}

/**
 * Recherche de la page, placée par Alfred dans la barre du haut (240 px, ⌘F ou Ctrl+F) au lieu d’un champ dans la
 * page. Le texte est retenu tant qu’Alfred est ouvert. Réservée à une page : un panneau de droite n’en a pas.
 */
export function useTopBarSearch(options: TopBarSearchOptions = {}): TopBarSearch {
  const [query, setLocal] = useState("");
  const handle = useRef<TopBarSearchHandle | null>(null);
  const { label, placeholder } = options;
  useEffect(() => {
    const declared = declareTopBarSearch({ label, placeholder }, setLocal);
    handle.current = declared;
    return () => {
      declared.dispose();
      if (handle.current === declared) handle.current = null;
    };
  }, [label, placeholder]);
  const terms = useMemo(() => searchTerms(query), [query]);
  const setQuery = useCallback((next: string) => {
    if (handle.current) handle.current.setQuery(next);
    else setLocal(next);
  }, []);
  return {
    query,
    terms,
    matches: (...fields) => matchesSearch(terms, fields),
    setQuery,
    clear: () => setQuery(""),
  };
}
