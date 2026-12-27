/**
 * Faux backend d’Alfred, en mémoire et cohérent : il répond aux commandes de l’interface et émet ses événements
 * comme le vrai. Il se branche à l’endroit exact où l’application parle au backend hors de Tauri, le pont HTTP de
 * développement : `fetch` vers `/__dev/invoke` pour les commandes, `EventSource` sur `/__dev/events` pour les
 * événements. `src/lib/native.ts` est donc exercé tel quel, sans `vi.mock`.
 *
 * Il joue aussi un faux agent Claude Code derrière les commandes fermées `agents.*` : comme le pilote Rust, il rend
 * des événements normalisés (`agent:event`) au client réel de l’interface (`harness/native.ts`).
 */

import type { MemoryModel, MemoryOverview } from "../../src/features/memory/api";
import type {
  Diagnostic,
  Layout,
  PlaceTarget,
  ResolvedFunction,
  ResolvedPage,
  ResolvedSection,
  Snapshot,
} from "../../src/lib/types";
import type { CreatorAccess } from "../../src/shell/creatorAccess";

type Json = Record<string, unknown>;
type Placement = { kind: "tab"; section: string } | { kind: "panel"; page: string } | { kind: "settings" };

export interface FakePage {
  id: string;
  title: string;
  icon?: string;
  placement: Placement;
  missing?: boolean;
  errors?: Diagnostic[];
}

export interface FakeModule {
  id: string;
  name: string;
  sections: Array<{ id: string; label: string; icon?: string; color?: string }>;
  pages: FakePage[];
  functions: Array<{ id: string; description: string; tool?: boolean }>;
  /** Empreinte du code (`ModuleSummary.code`) : la changer recharge les pages du module. */
  code?: string;
  /** Réponse de `modules.features` : fonctionnalités utilisées, avec leurs preuves. */
  features?: Record<string, { manifest: string[]; files: string[] }>;
}

interface SpaceState {
  path: string;
  name: string;
  modules: FakeModule[];
  layout: Layout;
  accent?: string | null;
}

/** Module proposé par un faux marketplace. */
export interface FakeOffer {
  id: string;
  name: string;
  version?: string;
  description?: string;
  blocked?: string;
}

export interface Call {
  command: string;
  args: Json;
}

const clone = <Value>(value: Value): Value => structuredClone(value);
const slug = (text: string) =>
  text
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

let current: FakeBackend | undefined;

/** Clé de cadre d’un module (32 chiffres hexadécimaux, comme celles de `pages::frame_key`). */
export function frameKeyOf(module: string): string {
  const hex = [...module].map((char) => char.charCodeAt(0).toString(16)).join("");
  return hex.padEnd(32, "0").slice(0, 32);
}

/** `EventSource` du pont : chaque instance reçoit les événements du faux backend en cours. */
class FakeEventSource {
  static instances: FakeEventSource[] = [];
  onmessage: ((message: { data: string }) => void) | null = null;
  readonly url: string;
  constructor(url: string) {
    this.url = url;
    FakeEventSource.instances.push(this);
  }
  close() {
    FakeEventSource.instances = FakeEventSource.instances.filter((source) => source !== this);
  }
}

export class FakeBackend {
  readonly calls: Call[] = [];
  /** Commandes que le faux ne connaît pas : un test les vérifie vides, pour que le faux reste honnête. */
  readonly unknown: string[] = [];
  learned: {
    model: string;
    sizeMb: number;
    status: "missing" | "downloading" | "ready" | "damaged";
    received: number | null;
    total: number | null;
    error: string | null;
    damaged: string | null;
  } = { model: "laya-0.5", sizeMb: 858, status: "missing", received: null, total: null, error: null, damaged: null };
  readonly events: Array<{ name: string; payload: unknown }> = [];
  readonly settings = new Map<string, unknown>();
  /** Thèmes de l’utilisateur, par nom de fichier (sans `.json`) : leur contenu JSON. */
  readonly themes = new Map<string, string>();
  /** Compteurs des pages (`badge.set`), comme `badges.rs` : une entrée par page, toujours supérieure à zéro. */
  badges: Record<string, number> = {};
  /** Zones du menu (`menu.*`), comme `menu_zones.rs`, sans ses vérifications : une zone par page. */
  menuZones: Record<
    string,
    {
      title?: string;
      order: string;
      visible?: number;
      entries: Array<Record<string, unknown> & { id: string }>;
      userOrder?: string[];
    }
  > = {};
  /** Voix : dictée réglée ou non, ce que rendra la prochaine dictée, ce qui a été lu. */
  voice = {
    configured: false,
    transcript: "",
    listening: false,
    spoken: [] as string[],
    /** Phrase donnée par l’agent (`alfred say`) pour le tour en cours (AP-11). */
    said: null as string | null,
    /** `voice.reply.speak` ne répond jamais. */
    replyHang: false,
    readReplies: true,
    readPillTyped: false,
    dictation: true,
  };
  /** Arrière-plan (AP-1, `background.rs`) : la croix cache la fenêtre ; pas d’ouverture à l’ouverture de session. */
  background = {
    keepOnClose: true,
    launchAtLogin: false as boolean | null,
    launchAtLoginError: null as string | null,
    home: null as "clock" | "bar" | null,
  };
  /** Droit de créer (`creator_access.rs`) : acquis, sauf dans les tests qui le retirent. */
  creatorAccess: CreatorAccess = { allowed: true, reason: null, marketplaces: {} };
  readonly conversations = new Map<string, Json>();
  /** Fiches d’agents de l’espace (`agent_roster.rs`), sans Alfred ni Builder ; `rosterHang` laisse la liste sans réponse. */
  roster: Json[] = [];
  /** Agents retirés, à rendre (`agent_trash.rs`). */
  removedAgents: Json[] = [];
  rosterHang = false;
  /** Conversations des questions `ask_user` en attente (`pill.state`) ; `pillHang` laisse la vue sans réponse. */
  pillWaiting: string[] = [];
  pillHang = false;
  /** Conversation vocale continue (AP-12, `pill/live.rs`) : ses réglages ; `liveHang` laisse leur lecture sans réponse. */
  live = { endSilenceMs: 900, idleSeconds: 30, bargeIn: true };
  liveActive = false;
  liveHang = false;
  /** Micro de réunion (AP-13, `voice/meeting_mic.rs`) ; `meetingMicHang` laisse sa lecture sans réponse. */
  meetingMic: {
    enabled: boolean;
    status: Record<string, unknown>;
    alfred: { enabled: boolean; device: string | null };
    platform: string;
  } = {
    enabled: false,
    status: { state: "missing" },
    alfred: { enabled: false, device: null },
    platform: "macos",
  };
  meetingMicHang = false;
  /** Répondre en réunion (AP-13, `pill/meeting.rs`) : son raccourci et le parcours en cours. */
  pillShortcuts = Object.fromEntries(
    Object.entries({
      pill: "Alt+Space",
      dictate: "",
      write: "Alt+Shift+E",
      live: "Alt+Shift+C",
      bar: "Alt+Shift+P",
      meeting: "Alt+Shift+Space",
    }).map(([id, keys]) => [id, { shortcut: keys, default: keys, active: keys !== "", error: null as string | null }]),
  );
  meetingActive = false;
  /** Messages entre agents en attente (`roster.lateral.claim`). */
  lateral: Json[] = [];
  /** Dossiers accordés par agent (AP-16, `agent_folders.rs`) ; `agentFoldersHang` laisse leur lecture sans réponse. */
  agentFolders: Record<string, Json[]> = {};
  agentFoldersHang = false;
  /** Dossiers gênés, par chemin ; `folderTroublesHang` laisse leur vérification sans réponse. */
  folderTroubles: Record<string, "missing" | "refused" | "unwritable"> = {};
  folderTroublesHang = false;
  /** Serveurs MCP du harnais (AP-102). */
  mcpServers: string[] = [];
  /** Traces des échanges entre agents dans le fil d’Alfred (AP-16, `agent_traces.rs`). */
  traces: Json[] = [];
  /** Journal de l’aiguilleur (AP-91, `learned/journal.rs`) ; `routingHang` le laisse sans réponse. */
  routing: Json[] = [];
  routingHang = false;
  /**
   * Panneau d’un agent (AP-17, `agent_panel.rs`) : la réponse de `roster.panel` par agent (parties vides par défaut) ;
   * `agentPanelHang` la laisse sans réponse, `agentPanelError` la fait échouer.
   */
  agentPanels: Record<string, Json> = {};
  agentPanelHang = false;
  agentPanelError: string | null = null;
  /** Carnets par agent : chemin de la note → texte (`roster.notebook`). */
  notebooks: Record<string, Record<string, string>> = {};
  grants: Array<{ subject: string; resource: string; grantedAt: string }> = [];
  journal: Json[] = [];
  /** Photos de l’espace prises aux tours de l’agent (`space.turnStart`, `space.turnEnd`), sans commit. */
  readonly photos = new Map<string, { space: SpaceState; files: string[] }>();
  vault: Json[] = [];
  clients: Json[] = [];
  webhooks: Json[] = [];
  schedules: Json[] = [];
  space: SpaceState | null = null;
  lastSpace: string | null = null;
  /** Dossiers qui sont déjà des espaces de travail (`space.open` avec `existing`). */
  readonly spaceFolders = new Set<string>();
  /** Marketplaces branchés et le catalogue de chacun (par adresse), modules importés (`marketplace/module`). */
  marketplaces: Array<{ id: string; url: string; name: string; addedAt: string; lastChecked: string | null }> = [];
  catalogs = new Map<string, FakeOffer[]>();
  installed: string[] = [];
  skills: {
    space: Array<{ name: string; description?: string; dir: string; path: string; active: boolean; inSpace: boolean }>;
    local: Array<{
      name: string;
      description?: string;
      dir: string;
      path: string;
      active: boolean;
      origin: string;
      folder: string;
      inSpace: boolean;
    }>;
  } = { space: [], local: [] };
  skillsHang = false;
  /** Fichiers que l’agent a modifiés depuis le dernier commit. */
  changed: string[] = [];
  readonly pending = new Map<string, (answer: { result?: unknown; error?: string }) => void>();
  readonly agent = new FakeClaude(this);
  /** Faux : aucun agent (Claude Code, Codex, OpenCode) n’est installé sur le poste simulé. */
  agentsInstalled = true;
  /** Vrai : la détection des agents ne répond jamais (vérification en cours). */
  agentsProbePending = false;
  /** Réponse aux appels de fonctions faits par l’interface (`functions.call`). */
  functionResult: (reference: string, input: unknown) => unknown = () => null;
  #sequence = 0;

  install() {
    current = this;
    FakeEventSource.instances = [];
    globalThis.EventSource = FakeEventSource as unknown as typeof EventSource;
    globalThis.fetch = (async (url: string | URL, init?: RequestInit) => {
      if (!String(url).endsWith("/__dev/invoke")) throw new Error(`Réseau interdit dans les tests : ${url}`);
      const { command, args } = JSON.parse(String(init?.body)) as { command: string; args: Json };
      const body = await this.invoke(command, args ?? {}).then(
        (ok) => ({ ok: ok ?? null }),
        (error: unknown) => ({
          error: {
            message: error instanceof Error ? error.message : String(error),
            detail: (error as { detail?: unknown } | null)?.detail,
          },
        }),
      );
      return { json: async () => body } as Response;
    }) as typeof fetch;
    return this;
  }

  // -------------------------------------------------------------------------------------------------------------
  // Espace
  // -------------------------------------------------------------------------------------------------------------

  /** Prépare un espace déjà ouvert au lancement précédent (`space.restore` le rouvre). */
  withSpace(path: string, name: string, modules: FakeModule[]) {
    this.space = { path, name, modules: clone(modules), layout: { sections: [] } };
    this.spaceFolders.add(path);
    this.lastSpace = path;
    return this;
  }

  module(id: string): FakeModule {
    const found = this.space?.modules.find((module) => module.id === id);
    if (!found) throw new Error(`Module inconnu : ${id}`);
    return found;
  }

  snapshot(): Snapshot {
    const space = this.space;
    if (!space) throw new Error("Aucun espace n’est ouvert.");
    const override = (key: string) => space.layout.overrides?.[key];
    const resolve = (module: FakeModule, page: FakePage): ResolvedPage => {
      const reference = `${module.id}/${page.id}`;
      const changed = override(`page:${reference}`);
      return {
        reference,
        module: module.id,
        id: page.id,
        title: changed?.label ?? page.title,
        icon: changed?.icon ?? page.icon ?? null,
        description: "",
        hidden: changed?.hidden ?? false,
        readOnly: false,
        missing: page.missing ?? false,
        errors: page.errors ?? [],
        uses: {},
        panel: null,
      };
    };
    const sections: ResolvedSection[] = space.modules.flatMap((module) =>
      module.sections.map((section) => {
        const id = `${module.id}/${section.id}`;
        const changed = override(`section:${id}`);
        return {
          id,
          module: module.id,
          label: changed?.label ?? section.label,
          icon: changed?.icon ?? section.icon ?? null,
          color: changed?.color ?? section.color ?? null,
          hidden: changed?.hidden ?? false,
          pages: [],
        };
      }),
    );
    const settingsPages: ResolvedPage[] = [];
    const all = space.modules.flatMap((module) => module.pages.map((page) => ({ module, page })));
    for (const { module, page } of all) {
      const placement = page.placement;
      if (placement.kind === "tab") {
        const id = placement.section.includes("/") ? placement.section : `${module.id}/${placement.section}`;
        sections.find((section) => section.id === id)?.pages.push(resolve(module, page));
      } else if (placement.kind === "settings") settingsPages.push(resolve(module, page));
    }
    for (const { module, page } of all) {
      if (page.placement.kind !== "panel") continue;
      const host = page.placement.page;
      const target = sections.flatMap((section) => section.pages).find((candidate) => candidate.reference === host);
      if (target) target.panel = resolve(module, page);
    }
    const order = space.layout.sections;
    sections.sort((left, right) => {
      const rank = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length);
      return rank(left.id) - rank(right.id);
    });
    const functions: ResolvedFunction[] = space.modules.flatMap((module) =>
      module.functions.map((fn) => ({
        reference: `${module.id}/${fn.id}`,
        module: module.id,
        id: fn.id,
        description: fn.description,
        input: { type: "object" },
        output: null,
        tool: fn.tool ?? false,
        missing: false,
        errors: [],
        uses: {},
        runtime: "ts",
      })),
    );
    return {
      path: space.path,
      name: space.name,
      accent: space.accent ?? null,
      sections,
      settingsPages,
      modules: space.modules.map((module) => ({
        id: module.id,
        name: module.name,
        version: "0.1.0",
        description: "",
        readOnly: false,
        origin: null,
        hidden: false,
        requires: [],
        requiredBy: [],
        pages: module.pages.length,
        functions: module.functions.length,
        clients: [],
        webhooks: [],
        schedules: [],
        code: module.code ?? "1",
      })),
      functions,
      bindings: {},
      problems: [],
      layout: clone(space.layout),
    };
  }

  /** Ce que fait `place_page` côté backend : un nouveau module pour une entrée du menu, sinon le module visé. */
  placePage(title: string, target: PlaceTarget, icon?: string): string {
    const space = this.space;
    if (!space) throw new Error("Aucun espace n’est ouvert.");
    const page: FakePage = { id: slug(title), title, icon, placement: { kind: "settings" }, missing: true };
    let module: FakeModule;
    if (target.kind === "menu") {
      // Comme `unique_module_id` du backend : un second « Recettes » devient `recettes-2`.
      const wanted = slug(target.label);
      const taken = new Set(space.modules.map((existing) => existing.id));
      let id = wanted;
      for (let index = 2; taken.has(id); index++) id = `${wanted}-${index}`;
      module = { id, name: target.label, sections: [], pages: [], functions: [] };
      module.sections.push({ id: "principal", label: target.label, icon: target.icon, color: target.color });
      space.modules.push(module);
      page.placement = { kind: "tab", section: "principal" };
    } else if (target.kind === "tab") {
      module = this.module(target.section.split("/")[0] ?? "");
      page.placement = { kind: "tab", section: target.section };
    } else if (target.kind === "panel") {
      module = this.module(target.page.split("/")[0] ?? "");
      page.placement = { kind: "panel", page: target.page };
    } else {
      module = { id: slug(title), name: title, sections: [], pages: [], functions: [] };
      space.modules.push(module);
    }
    module.pages.push(page);
    this.changed.push(`modules/${module.id}/module.json`);
    return `${module.id}/${page.id}`;
  }

  /** L’agent écrit le fichier d’une page : elle n’est plus « en cours de création ». */
  writePage(reference: string, errors: Diagnostic[] = []) {
    const [module, id] = reference.split("/");
    const page = this.module(module ?? "").pages.find((candidate) => candidate.id === id);
    if (!page) throw new Error(`Page inconnue : ${reference}`);
    page.missing = false;
    page.errors = errors;
    this.changed.push(`modules/${module}/pages/${id}.tsx`);
  }

  // -------------------------------------------------------------------------------------------------------------
  // Événements et demandes à l’interface
  // -------------------------------------------------------------------------------------------------------------

  emit(name: string, payload: unknown = null) {
    this.events.push({ name, payload });
    const data = JSON.stringify({ name, payload });
    queueMicrotask(() => {
      for (const source of FakeEventSource.instances) source.onmessage?.({ data });
    });
  }

  /** Comme `ask_ui` : une demande diffusée à l’interface, qui y répond par `ui.resolve`. */
  ask(name: string, payload: Json): Promise<{ result?: unknown; error?: string }> {
    const requestId = `demande-${++this.#sequence}`;
    return new Promise((resolve) => {
      this.pending.set(requestId, (answer) => {
        this.emit("ui:resolved", { requestId });
        resolve(answer);
      });
      this.emit(name, { ...payload, requestId });
    });
  }

  /** Demande d’accord d’accès, mémorisée comme le fait `permissions::ensure`. */
  async ensureGrant(subject: { kind: string; module: string; reference: string }, resource: string, label: string) {
    const key = `${subject.kind === "function" ? "function" : "page"}:${subject.reference}`;
    if (this.grants.some((grant) => grant.subject === key && grant.resource === resource)) return;
    const answer = await this.ask("permission:ask", { subject, resource, label });
    if ((answer.result as { granted?: boolean } | undefined)?.granted !== true)
      throw new Error(`Accès refusé : ${subject.reference} n’a pas le droit d’utiliser ${label}.`);
    this.grants.push({ subject: key, resource, grantedAt: "2026-11-13T09:00:00Z" });
  }

  commandsCalled(): string[] {
    return this.calls.map((call) => call.command);
  }

  lastCall(command: string): Json | undefined {
    return this.calls.filter((call) => call.command === command).at(-1)?.args;
  }

  // -------------------------------------------------------------------------------------------------------------
  // Commandes
  // -------------------------------------------------------------------------------------------------------------

  async invoke(command: string, args: Json): Promise<unknown> {
    this.calls.push({ command, args: clone(args) });
    const handler = this.handlers[command];
    if (!handler) {
      this.unknown.push(command);
      throw new Error(`Commande inconnue : ${command}`);
    }
    return handler(args);
  }

  readonly handlers: Record<string, (args: Json) => unknown> = {
    // Dossier de travail d’une conversation : ouvertures sans effet.
    "agentWorkspace.openEditor": () => null,
    "agentWorkspace.openExplorer": () => null,
    "badges.list": () => (this.space ? { ...this.badges } : {}),
    "frame.badges.update": (args) => {
      const page = String(args.page);
      const current = this.badges[page] ?? 0;
      const count = Math.max(0, args.op === "increment" ? current + Number(args.value) : Number(args.value));
      if (count === 0) delete this.badges[page];
      else this.badges[page] = count;
      this.emit("badges:changed", { ...this.badges });
      return { count };
    },
    "menuZones.list": () => (this.space ? structuredClone(this.menuZones) : {}),
    "frame.menuZones.update": (args) => {
      const page = String(args.page);
      const zone = this.menuZones[page] ?? { order: "page", entries: [] };
      if (args.op === "setZone")
        Object.assign(zone, { title: args.title, order: args.order ?? "page", visible: args.visible });
      else if (args.op === "setEntries") zone.entries = structuredClone(args.entries as typeof zone.entries);
      else if (args.op === "updateEntry")
        zone.entries = zone.entries.map((entry) =>
          entry.id === args.id ? { ...entry, ...(args.patch as object), id: entry.id } : entry,
        );
      else if (args.op === "removeEntry") zone.entries = zone.entries.filter((entry) => entry.id !== args.id);
      if (args.op === "clear") delete this.menuZones[page];
      else this.menuZones[page] = zone;
      this.emit("menuZones:changed", structuredClone(this.menuZones));
      return null;
    },
    "menuZones.reorder": (args) => {
      const zone = this.menuZones[String(args.page)];
      if (zone) zone.userOrder = args.order as string[];
      this.emit("menuZones:changed", structuredClone(this.menuZones));
      return null;
    },
    "app.info": () => ({
      version: "0.1.0",
      serverPort: 14731,
      pageBase: "alfred-page://localhost",
      platform: "macos",
      home: "/Users/lea",
    }),
    "voice.status": () => ({
      configured: this.voice.configured,
      listenError: this.voice.configured ? null : "Réglages vocaux invalides : aucun modèle de dictée n’est choisi.",
      speakError: null,
      listening: this.voice.listening,
      readReplies: this.voice.readReplies,
      readPillTyped: this.voice.readPillTyped,
      dictation: this.voice.dictation,
      enabled: true,
      qwenInstalled: false,
    }),
    "voice.listen.start": () => {
      if (!this.voice.dictation) throw new Error("La dictée est bloquée (Réglages › Voix).");
      if (!this.voice.configured) throw new Error("Réglages vocaux invalides : aucun modèle de dictée n’est choisi.");
      this.voice.listening = true;
      return null;
    },
    "voice.listen.stop": () => {
      if (!this.voice.listening) throw new Error("Aucune écoute n’est en cours.");
      this.voice.listening = false;
      this.emit("voice:event", { type: "final", text: this.voice.transcript });
      return { text: this.voice.transcript };
    },
    "voice.listen.cancel": () => {
      this.voice.listening = false;
      return null;
    },
    "voice.speak": (args) => {
      this.voice.spoken.push(String(args.text));
      return { interrupted: false };
    },
    "voice.speak.stop": () => null,
    "voice.hush": () => null,
    // Fin d’un tour (AP-134, `voice/reply.rs`). Demande dite : la phrase de `say`, ou un filet simplifié, le premier
    // paragraphe en prose courte. Demande écrite : la question seulement. Le vrai choix est testé côté Rust.
    "voice.reply.speak": (args) => {
      if (this.voice.replyHang) return new Promise(() => undefined);
      const first =
        String(args.text ?? "")
          .trim()
          .split(/\n\s*\n/)[0]
          ?.trim() ?? "";
      const prose = first.length > 0 && first.length <= 200 && !/^[`|>#*-]/.test(first) && !first.endsWith(":");
      const answer = this.voice.said ?? (prose ? first.replaceAll("**", "") : null);
      const question = args.origin === "background" ? null : ((args.question as string | undefined) ?? null);
      const phrase = args.origin === "voice" ? (question ?? answer) : question;
      this.voice.said = null;
      if (!phrase) return { phrase: null, spoken: false };
      if (this.voice.readReplies) this.voice.spoken.push(phrase);
      return { phrase, spoken: this.voice.readReplies };
    },
    "voice.enabled.set": (args) => this.handlers["voice.status"]?.(args),
    "voice.preferences.set": (args) => {
      if (typeof args.dictation === "boolean") this.voice.dictation = args.dictation;
      if (typeof args.readPillTyped === "boolean") this.voice.readPillTyped = args.readPillTyped;
      if (!this.voice.dictation) this.voice.listening = false;
      return this.handlers["voice.status"]?.({});
    },
    "frame.voice.listen.start": () => this.handlers["voice.listen.start"]?.({}),
    "frame.voice.listen.stop": () => this.handlers["voice.listen.stop"]?.({}),
    "frame.voice.listen.cancel": () => this.handlers["voice.listen.cancel"]?.({}),
    "frame.voice.transcribe": (args) => this.handlers["voice.transcribe"]?.(args),
    "frame.voice.transcribe.cancel": () => ({ cancelled: 0 }),
    "frame.voice.speak": (args) => this.handlers["voice.speak"]?.(args),
    "frame.voice.speak.stop": () => null,
    // Canaux (flux, WebSocket) : aucun n’est ouvert dans les parcours ; un cadre qui disparaît en ferme zéro.
    "frame.channels.release": () => ({ closed: 0 }),
    "frame.python.release": () => ({ released: 0 }),
    "settings.get": (args) => this.settings.get(String(args.key)) ?? null,
    "settings.getMany": (args) =>
      Object.fromEntries((args.keys as string[]).map((key) => [key, this.settings.get(key) ?? null])),
    "creator.access": () => clone(this.creatorAccess),
    "creator.check": () => clone(this.creatorAccess),
    "settings.set": (args) => {
      if (args.key === "shell.profile" && args.value === "creator" && this.creatorAccess.allowed === false)
        throw new Error("Créer des modules est bloqué.");
      this.settings.set(String(args.key), args.value);
      return null;
    },
    // Thèmes de l’utilisateur (`user_themes.rs`) : un fichier JSON par thème, gardé ici en mémoire.
    "themes.list": () => ({
      folder: "/Users/test/Library/Application Support/Alfred/themes",
      themes: [...this.themes].map(([name, content]) => ({ file: `${name}.json`, content })),
    }),
    "themes.save": (args) => {
      this.themes.set(String(args.name), String(args.content));
      return null;
    },
    "themes.delete": (args) => {
      this.themes.delete(String(args.name));
      return null;
    },
    "space.restore": () => (this.space && this.lastSpace ? this.#open() : null),
    "space.open": (args) => {
      const path = String(args.path);
      if (args.existing === true && !this.spaceFolders.has(path)) {
        // Comme le cœur : le cas se reconnaît à `detail.code`, le texte suit la langue.
        throw Object.assign(
          new Error(
            `Le dossier ${path} n’est plus un espace de travail : il a été déplacé ou supprimé. Retirez-le de la liste dans Réglages › Espaces.`,
          ),
          { detail: { code: "notASpace" } },
        );
      }
      this.spaceFolders.add(path);
      if (this.space?.path !== path) {
        const name = String(args.name ?? path.split("/").at(-1) ?? "Espace");
        this.space = { path, name, modules: [], layout: { sections: [] } };
      }
      this.lastSpace = path;
      return this.#open();
    },
    "space.close": () => {
      this.lastSpace = null;
      return null;
    },
    "space.snapshot": () => this.snapshot(),
    "space.updateLayout": (args) => {
      const space = this.space;
      if (!space) throw new Error("Aucun espace n’est ouvert.");
      if (args.layout) space.layout = clone(args.layout as Layout);
      if (typeof args.name === "string") space.name = args.name;
      if ("accent" in args) space.accent = (args.accent as string | null) ?? null;
      this.changed.push("alfred.json");
      this.emit("space:changed");
      return this.snapshot();
    },
    // Photos de l’espace : Alfred ne commite rien, il garde l’état de l’espace au début et à la fin d’un tour.
    "space.turnStart": () => {
      if (!this.space) return { tree: null, reason: "Aucun espace n’est ouvert." };
      const tree = `t${this.photos.size + 1}`;
      this.photos.set(tree, { space: clone(this.space), files: [] });
      this.changed = [];
      return { tree };
    },
    // Photo de fin : l’arbre seul ; les fichiers changés depuis la photo précédente se lisent par `space.turnChanges`.
    "space.turnEnd": () => {
      if (!this.space) throw new Error("Aucun espace n’est ouvert.");
      const tree = `t${this.photos.size + 1}`;
      const files = [...new Set(this.changed)];
      this.photos.set(tree, { space: clone(this.space), files });
      this.changed = [];
      return { tree };
    },
    "space.turnChanges": (args) => {
      const files = this.photos.get(String(args.after))?.files ?? [];
      return { files, lines: files.map(() => null) };
    },
    "space.undoTurn": (args) => {
      const before = this.photos.get(String(args.before));
      const after = this.photos.get(String(args.after));
      if (!before || !after) throw new Error("L’annulation n’est plus possible.");
      this.space = clone(before.space);
      this.emit("space:changed");
      return { restored: after.files };
    },
    // Lecture seule du git de l’utilisateur : il n’a rien commité.
    "space.history": () => [],
    "space.deletePage": (args) => {
      const [module, id] = String(args.reference).split("/");
      const owner = this.module(module ?? "");
      owner.pages = owner.pages.filter((page) => page.id !== id);
      this.changed.push(`modules/${module}/pages/${id}.tsx`);
      this.emit("space:changed");
      return null;
    },
    "db.applyMigrations": () => [],
    "pages.frameKey": (args) => ({ key: frameKeyOf(String(args.module)) }),
    "conversations.list": () =>
      [...this.conversations.values()].map(({ turns: _turns, ...header }) => header).reverse(),
    "conversations.get": (args) => this.conversations.get(String(args.id)) ?? null,
    // `alfred verify` obligatoire (`verify_gate.rs`) : le faux espace n’exige rien.
    "agents.verifyGate.begin": () => null,
    "agents.verifyGate.end": () => null,
    "agents.verifyGate.gate": () => ({ text: null }),
    "agents.mockupGate.said": () => null,
    "conversations.save": (args) => {
      const conversation = args.conversation as Json;
      this.conversations.set(String(conversation.id), clone(conversation));
      return null;
    },
    // Rien à ranger (AP-122) : les fils d’essai sont courts.
    "conversations.tidy": () => ({ moved: [] }),
    "conversations.delete": (args) => {
      this.conversations.delete(String(args.id));
      return null;
    },
    "agents.probe": () =>
      this.agentsProbePending
        ? new Promise(() => undefined)
        : this.agentsInstalled
          ? { installed: true, version: "2.1.0", loggedIn: true }
          : { installed: false },
    "agents.start": (args) => this.agent.spawn(args),
    "agents.send": (args) => {
      this.agent.receive(String(args.handle), String(args.text ?? ""));
      return null;
    },
    "agents.answer": (args) => {
      this.agent.answer(String(args.approvalId), String(args.optionId));
      return null;
    },
    "agents.cancel": () => null,
    "agents.models": () => [],
    "agents.servers": () => this.mcpServers,
    "agents.close": (args) => {
      this.agent.kill(String(args.handle));
      return null;
    },
    // Travaux des sous-agents gardés sur le disque (AP-142) : le faux n’en a aucun.
    "agents.taskCourse": () => ({ items: [], cut: false }),
    "agents.watches.list": () => [],
    "agents.watches.pending": () => [],
    "agents.watches.cancel": () => null,
    "agents.watches.delivered": () => null,
    "agents.watches.cancelConversation": () => null,
    "agents.tasks.stop": () => ({ running: [], turns: [], tasks: [] }),
    "agents.tasks.links": () => ({ delegates: [], coordinators: [] }),
    "agents.coordinator.set": () => null,
    "agents.skills": () => [],
    "agents.tasks.claim": () => [],
    // Les questions sont diffusées à la seule interface du test : aucune n’attend une fenêtre ouverte après coup.
    "ui.waiting": () => [],
    "ui.claim": (args) => this.pending.has(String(args.requestId)),
    // Une seule interface dans un test : ce qui y tourne, elle le sait déjà.
    "ui.running": () => null,
    "ui.idle": () => true,
    "ui.resolve": (args) => {
      const settle = this.pending.get(String(args.requestId));
      if (!settle) throw new Error("Cette demande n’attend plus de réponse.");
      this.pending.delete(String(args.requestId));
      settle(typeof args.error === "string" ? { error: args.error } : { result: args.result });
      return null;
    },
    "grants.list": () => clone(this.grants),
    "folders.listAll": () => [],
    "backups.list": () => [],
    "jobs.list": () => [],
    // Mémoire activée d’office, encore vide, comme au premier démarrage : chaque module de l’espace et l’agent la suivent.
    "memory.overview": (): MemoryOverview => ({
      settings: { enabled: true, paused: false, folder: null, modules: {}, files: [], rawDays: 90, announced: true },
      general: true,
      folder: "/Users/lea/Documents/Alfred/Memoire",
      defaultFolder: "/Users/lea/Documents/Alfred/Memoire",
      folderExists: false,
      sources: [
        ...(this.space?.modules ?? []).map((module) => ({ id: module.id, name: module.name })),
        { id: "agent", name: "Notes de l’agent" },
      ].map((source) => ({ ...source, mode: "herite" as const, noted: true, active: true })),
      status: {
        indexing: false,
        consolidating: false,
        files: 0,
        indexedAt: null,
        consolidatedAt: null,
        error: null,
        semanticError: null,
        writerError: null,
      },
    }),
    // Deux souvenirs : un actuel, et celui qu’il remplace.
    "memory.facts": () => ({
      facts: [
        { id: "f1", text: "Je travaille à Lyon", since: "2026-12-20", until: null, old: false },
        { id: "f2", text: "Je travaille à Paris", since: "2026-12-03", until: "2026-12-20", old: true },
      ],
    }),
    "memory.weeks": () => ({ notes: Array(52).fill(0), raw: Array(52).fill(0) }),
    // Aucun modèle choisi pour la consolidation, ni service IA : rien n’est prêt.
    "memory.model": (): MemoryModel => ({
      mode: "auto",
      baseUrl: "",
      model: "",
      hasKey: false,
      via: "none",
      ready: false,
      host: null,
      effectiveModel: null,
      service: null,
    }),
    // Aucun modèle estampillé secret, aucun module secret.
    "ai.secret.list": () => ({ models: { remote: [], harness: [] }, modules: [], service: null }),
    // Aucun service IA fourni : chaque capacité tourne sur cet ordinateur.
    "ai.localModels": () => ({ models: [] }),
    "ai.moduleProviders": () => ({ modules: [] }),
    "ai.providers": () => ({
      service: null,
      providers: [
        ["embeddings", "Recherche par le sens", true],
        ["ocr", "Lecture des images (OCR)", true],
        ["vision", "Compréhension des images", false],
      ].map(([capability, label, available]) => ({
        capability,
        label,
        mode: "auto",
        baseUrl: "",
        model: "",
        voice: "",
        hasKey: false,
        effective: "local",
        service: null,
        local: { available, ready: false, status: available ? "missing" : null, sizeMb: null, model: null },
      })),
    }),
    "semantic.model": () => ({ model: "e5", sizeMb: 470, status: "missing", received: null, total: null, error: null }),
    "decisions.model": () => ({
      model: "laya",
      sizeMb: 647,
      status: "missing",
      received: null,
      total: null,
      error: null,
      damaged: null,
    }),
    // Modèle de l’aiguilleur de la pastille (AP-91) : pas encore téléchargé.
    "learned.model": () => ({ ...this.learned }),
    "learned.download": () => {
      this.learned = { ...this.learned, status: "downloading", received: 0, total: 858 * 1024 * 1024 };
      return { ...this.learned };
    },
    "ocr.model": () => ({
      model: "PaddlePaddle PP-OCRv6 small",
      sizeMb: 30,
      status: "missing",
      received: null,
      total: null,
      error: null,
      damaged: null,
    }),
    // Arrière-plan (AP-1) : la fermeture cache la fenêtre ; l’ouverture de session, éteinte.
    "background.settings": () => ({ ...this.background }),
    "background.set": (args) => {
      const patch = args as { keepOnClose?: boolean; launchAtLogin?: boolean };
      if (typeof patch.keepOnClose === "boolean") this.background.keepOnClose = patch.keepOnClose;
      if (typeof patch.launchAtLogin === "boolean") this.background.launchAtLogin = patch.launchAtLogin;
      return { ...this.background };
    },
    "models.source": () => ({
      endpoint: "https://huggingface.co",
      host: "huggingface.co",
      origin: "default",
      custom: null,
      hasToken: false,
      envEndpoint: false,
      envToken: false,
      loginToken: false,
      cacheDir: "/home/test/.cache/huggingface/hub",
    }),
    "backups.settings": () => ({ keep: 14 }),
    "grants.revoke": (args) => {
      this.grants = this.grants.filter(
        (grant) => !(grant.subject === args.subject && grant.resource === args.resource),
      );
      return null;
    },
    "journal.list": (args) =>
      this.journal.filter((line) => !args.kind || line.kind === args.kind).slice(0, Number(args.limit ?? 200)),
    // Une écriture : le fournisseur relit ses états suivis (rien à relire ici).
    "states.written": () => null,
    "states.overview": () => ({ refreshers: [] }),
    "journal.record": (args) => {
      this.journal.unshift({
        id: this.journal.length + 1,
        at: "2026-11-13T10:00:00+01:00",
        kind: args.kind,
        subject: args.subject,
        status: args.ok ? "ok" : "error",
        durationMs: args.durationMs ?? null,
        summary: args.summary,
        detail: args.detail ?? null,
      });
      this.emit("journal:changed");
      return null;
    },
    "vault.list": () => clone(this.vault),
    "clients.list": () => ({
      clients: clone(this.clients),
      needs: [],
      redirectUri: "http://127.0.0.1:14731/oauth/callback",
    }),
    // Les modules du faux espace n’ont besoin d’aucun service : ils sont prêts d’office.
    "modules.setup": () => ({
      modules: (this.space?.modules ?? []).map((module) => ({
        module: module.id,
        name: module.name,
        description: "",
        welcome: "",
        installed: false,
        ready: true,
        steps: [],
      })),
    }),
    // Fin de l’onboarding : sans service, aucun accès à accorder.
    "setup.grant": () => ({ granted: [] }),
    "webhooks.list": () => clone(this.webhooks),
    "schedules.list": () => clone(this.schedules),
    // Page Activité : l’entrée de la barre latérale lit ce qui tourne seul (vide ici).
    "automations.list": () => ({ automations: [], functions: [], baseUrl: null, maxAgentMinutes: 1440 }),
    // Ouvrir la page Activité marque vus les échecs des automatisations (A-32) : aucun ici.
    "automations.seen": () => ({ cleared: 0 }),
    // Aucune automatisation d’avant A-36 à signaler au démarrage.
    "automations.stoppedNotice": () => null,
    "journal.recentRuns": () => ({}),
    "states.freshness": () => ({ states: [] }),
    "scripts.list": () => ({ kept: [], keepDays: 7 }),
    "marketplace.list": () => clone(this.marketplaces),
    "marketplace.add": (args) => {
      const url = String(args.url);
      if (!this.catalogs.has(url)) throw new Error(`Le dépôt ${url} est introuvable.`);
      const name =
        url
          .split("/")
          .at(-1)
          ?.replace(/\.git$/, "") ?? url;
      const added = { id: name, url, name, addedAt: "2026-11-19T10:00:00Z", lastChecked: null };
      this.marketplaces.push(added);
      return clone(added);
    },
    "marketplace.modules": (args) => {
      const marketplace = this.marketplaces.find((candidate) => candidate.id === args.id);
      if (!marketplace) throw new Error("Marketplace inconnu.");
      return (this.catalogs.get(marketplace.url) ?? []).map((offer) => ({
        version: "1.0.0",
        description: "",
        ...offer,
        installed: this.installed.includes(`${marketplace.id}/${offer.id}`) ? (offer.version ?? "1.0.0") : null,
      }));
    },
    "marketplace.install": (args) => {
      const marketplace = this.marketplaces.find((candidate) => candidate.id === args.marketplace);
      const offer =
        marketplace && this.catalogs.get(marketplace.url)?.find((candidate) => candidate.id === args.module);
      if (!marketplace || !offer || !this.space) throw new Error("Module introuvable.");
      this.installed.push(`${marketplace.id}/${offer.id}`);
      this.space.modules.push({ id: offer.id, name: offer.name, sections: [], pages: [], functions: [] });
      this.changed.push("alfred.lock.json");
      return null;
    },
    // Agents d’Alfred (AP-6 à AP-9) : Alfred et Builder fournis d’office, puis les fiches de `roster`.
    "roster.list": () => {
      if (this.rosterHang) return new Promise(() => undefined);
      const creator = this.settings.get("shell.profile") === "creator" && this.creatorAccess.allowed;
      const base = { instructions: "", skills: [], triggers: [], builtIn: true };
      return {
        creator,
        agents: [
          {
            ...base,
            id: "alfred",
            name: "Alfred",
            mission: "Agent principal.",
            createdBy: "alfred",
            available: true,
            memorySource: "agent",
          },
          {
            ...base,
            id: "builder",
            name: "Builder",
            mission: "Construit.",
            createdBy: "alfred",
            available: creator,
            memorySource: "agent:builder",
          },
          ...this.roster.map((agent) => clone(agent)),
        ],
      };
    },
    "roster.save": (args) => {
      const id = String(
        args.id ??
          String(args.name)
            .toLowerCase()
            .replace(/[^a-z0-9]+/g, "-"),
      );
      // Une fiche existante garde les champs absents, comme `agent_roster.rs`.
      const previous = args.existing ? this.roster.find((agent) => (agent as { id: string }).id === id) : undefined;
      const card = {
        instructions: "",
        skills: [],
        triggers: [],
        ...previous,
        ...args,
        id,
        builtIn: false,
        createdBy: "user",
        available: true,
        memorySource: `agent:${id}`,
      };
      delete (card as Record<string, unknown>).existing;
      // Dossiers de la fiche (AP-16) : gardés à part, comme dans la base d’Alfred ; absents, inchangés.
      const folders = (card as Record<string, unknown>).folders as
        | Array<{ path: string; writable?: boolean }>
        | undefined;
      delete (card as Record<string, unknown>).folders;
      if (folders)
        this.agentFolders[id] = folders.map((folder) => ({
          path: folder.path,
          label: folder.path.split(/[\\/]/).filter(Boolean).at(-1) ?? folder.path,
          writable: folder.writable ?? true,
          grantedAt: "2026-12-20T10:00:00Z",
          grantedBy: "user",
        }));
      this.roster = [...this.roster.filter((agent) => (agent as { id: string }).id !== id), card as Json];
      this.emit("roster:changed", folders ? { agent: id, folders: true } : null);
      return { id };
    },
    "roster.remove": (args) => {
      const its = (agent: Json) => (agent as { id: string }).id === args.id;
      this.removedAgents = [...this.roster.filter(its), ...this.removedAgents];
      this.roster = this.roster.filter((agent) => !its(agent));
      this.emit("roster:changed", null);
      return { id: args.id, paused: [] };
    },
    "roster.restore": (args) => {
      const back = this.removedAgents.find((agent) => (agent as { id: string }).id === args.id);
      if (!back) throw new Error("Rien à restaurer.");
      this.removedAgents = this.removedAgents.filter((agent) => agent !== back);
      this.roster = [...this.roster, back];
      this.emit("roster:changed", null);
      return { id: args.id };
    },
    "roster.bind": () => ({ instructions: "", provider: null, model: null, effort: null, autonomy: null }),
    "roster.lateral.claim": ({ skip }) =>
      this.lateral.filter((message) => !(skip as Json[] | undefined)?.includes(message.id as Json)).slice(0, 50),
    "roster.lateral.delivered": ({ id }) => {
      this.lateral = this.lateral.filter((message) => message.id !== id);
      return null;
    },
    "roster.lateral.attach": () => null,
    "roster.folders.list": (args) => {
      if (this.agentFoldersHang) return new Promise(() => undefined);
      return clone(this.agentFolders[String(args.agent)] ?? []);
    },
    "roster.folders.check": () => {
      if (this.folderTroublesHang) return new Promise(() => undefined);
      return clone(this.folderTroubles);
    },
    "roster.traces": () => clone(this.traces),
    "voice.reply.said": () => [],
    "learned.journal": () => {
      if (this.routingHang) return new Promise(() => undefined);
      return clone({ entries: this.routing, model: this.learned });
    },
    "roster.panel": (args) => {
      if (this.agentPanelHang) return new Promise(() => undefined);
      if (this.agentPanelError) throw new Error(this.agentPanelError);
      const agent = String(args.agent);
      return clone({
        agent,
        exchanges: { items: [] },
        notebook: { notes: 0 },
        activity: { days: 7, turns: 0, errors: 0, workMs: 0, tokens: null },
        activities: { activities: [], shown: false },
        ...((this.agentPanels[agent] as object | undefined) ?? {}),
      } as Json);
    },
    "roster.notebook": (args) => {
      const notes = this.notebooks[String(args.agent)] ?? {};
      if (args.path === undefined) return { notes: Object.keys(notes).map((path) => ({ path, at: 0 })) };
      const content = notes[String(args.path)];
      if (content === undefined) throw new Error(`Le carnet n’a pas de note « ${String(args.path)} ».`);
      return { path: args.path, content };
    },
    // Vue de la pastille (AP-2 à AP-6) : seules les questions en attente servent hors de la pastille (menu de gauche).
    "pill.state": () => {
      if (this.pillHang) return new Promise(() => undefined);
      return {
        phase: { kind: "closed" },
        question: null,
        pending: Math.max(0, this.pillWaiting.length - 1),
        preview: null,
        shortcut: "Alt+Space",
        waiting: this.pillWaiting.map((conversation, index) => ({
          id: `q${index}`,
          conversation,
          question: "Quel dossier ?",
        })),
      };
    },
    // Conversation vocale continue (AP-12) : bornes du cœur (400 ms à 3 s, 10 s à 10 min ou jamais).
    // Travail d’un agent et compte rendu, montrés par la pastille.
    "pill.work": () => null,
    "pill.seen": () => null,
    "pill.typed": () => null,
    "pill.typed.sent": () => null,
    "pill.left": () => null,
    "pill.report": () => null,
    "pill.live.settings": () => (this.liveHang ? new Promise(() => undefined) : { ...this.live }),
    "pill.live.setSettings": (args) => {
      if (this.liveHang) return new Promise(() => undefined);
      const { endSilenceMs, idleSeconds, bargeIn } = args as Partial<typeof this.live>;
      if (endSilenceMs !== undefined) this.live.endSilenceMs = Math.min(3000, Math.max(400, endSilenceMs));
      if (idleSeconds !== undefined)
        this.live.idleSeconds = idleSeconds === 0 ? 0 : Math.min(600, Math.max(10, idleSeconds));
      if (bargeIn !== undefined) this.live.bargeIn = bargeIn;
      return { ...this.live };
    },
    "pill.live.start": () => {
      this.liveActive = true;
      return { active: true };
    },
    "pill.live.stop": () => {
      const stopped = this.liveActive;
      this.liveActive = false;
      return { active: false, stopped };
    },
    "pill.live.silence": () => null,
    "pill.live.state": () => ({ active: this.liveActive, latency: null }),
    // Répondre en réunion (AP-13) : le parcours tourne dans le cœur ; la fenêtre ne fait que l’afficher.
    "pill.meeting.start": () => {
      this.meetingActive = true;
      return { active: true };
    },
    "pill.meeting.say": () => ({ active: this.meetingActive, sent: this.meetingActive }),
    "pill.meeting.cancel": () => {
      const stopped = this.meetingActive;
      this.meetingActive = false;
      return { active: false, stopped };
    },
    "pill.meeting.state": () => ({ active: this.meetingActive, recording: false, latency: null }),
    // Raccourcis globaux de la pastille (AP-34) : tous lus en une commande.
    "pill.shortcuts.get": () => clone(this.pillShortcuts),
    "pill.shortcuts.set": (args) => {
      const { id, shortcut } = args as { id: string; shortcut: string };
      const previous = this.pillShortcuts[id];
      if (!previous) throw new Error(`Raccourci inconnu : « ${id} ».`);
      this.pillShortcuts[id] = { ...previous, shortcut, active: shortcut !== "" };
      return clone(this.pillShortcuts);
    },
    "pill.shortcuts.pause": () => null,
    "voice.meetingMic.state": () =>
      this.meetingMicHang ? new Promise(() => undefined) : clone(this.meetingMic as unknown as Json),
    "voice.meetingMic.set": (args) => {
      if (this.meetingMicHang) return new Promise(() => undefined);
      const patch = args as { enabled?: boolean; mic?: boolean; alfred?: boolean };
      const enabled = patch.mic ?? patch.enabled ?? this.meetingMic.enabled;
      const speaks = patch.alfred ?? patch.enabled ?? this.meetingMic.alfred.enabled;
      const device = "BlackHole 2ch";
      this.meetingMic = {
        ...this.meetingMic,
        enabled,
        alfred: { enabled: speaks, device },
        status: enabled ? { state: "active", device, input: "Micro MacBook Pro" } : { state: "off", device },
      };
      return clone(this.meetingMic as unknown as Json);
    },
    // Skills de l’espace et du poste ; `skillsHang` laisse la lecture sans réponse.
    "skills.list": () => (this.skillsHang ? new Promise(() => undefined) : clone(this.skills as unknown as Json)),
    "skills.read": () => ({
      body: "---\nname: x\n---\n# Consignes\nCorps",
      truncated: false,
      files: [],
      complete: true,
    }),
    "skills.setActive": (args) => {
      const skill = this.skills.space.find((candidate) => candidate.name === args.name);
      if (!skill) throw new Error("Skill introuvable.");
      skill.active = Boolean(args.active);
      return null;
    },
    // APM (skills des marketplaces de skills) n’est pas installé : ni marketplace de skills, ni mise à jour.
    "skillsApm.status": () => ({
      installed: false,
      version: null,
      uv: true,
      tokens: {},
      updates: { pending: [], kept: [], checkedAt: null },
    }),
    "marketplace.updates": () => [],
    "marketplace.publications": () => [],
    // Politiques de mise à jour : rien de réglé (Manuelle partout).
    "updatePolicy.get": () => ({ marketplaces: {}, modules: {}, skills: {} }),
    // État de chaque module, calculé par le cœur : ici, tous actifs et configurés.
    "modules.overview": () => ({
      modules: (this.space?.modules ?? []).map((module) => ({
        module: module.id,
        name: module.name,
        version: "1.0.0",
        description: "",
        readOnly: false,
        hidden: false,
        origin: { kind: "local", name: null, pinned: false, edited: false },
        setup: { ready: true, left: 0, total: 0 },
        update: null,
        publications: [],
        share: null,
        status: { label: "Actif", tone: "success" },
      })),
    }),
    // Tableau de bord du créateur : espace propre, suivi par un dépôt distant ; check sans problème.
    "modules.creatorStatus": () => ({
      modules: (this.space?.modules ?? []).map((module) => ({
        module: module.id,
        publications: [],
        git: { uncommitted: 0, unpushed: 0 },
      })),
      git: { repository: true, upstream: "origin/main", error: null },
    }),
    // Fonctionnalités d’un module (`modules.features`) : celles que le faux module déclare, aucune sinon.
    "modules.features": (args) => {
      const module = (this.space?.modules ?? []).find((candidate) => candidate.id === args.module);
      if (!module) throw new Error(`Module inconnu : ${String(args.module)}`);
      return { features: module.features ?? {} };
    },
    "modules.check": (args) => ({
      module: args.module,
      ok: true,
      problems: 0,
      failedTests: 0,
      ranTests: 0,
      warnings: 0,
      checkedAt: new Date().toISOString(),
    }),
    "folders.list": () => [],
    // Outils en ligne de commande d’un module (panneau du module, page des Réglages) : aucun déclaré.
    "cli.list": () => [],
    "marketplace.refresh": () => [],
    "functions.call": (args) => this.functionResult(String(args.function), args.input),
    // Vérification des fonctions (panneau d’un module) : aucune vérification écrite.
    "functions.tests": () => ({ functions: [] }),
    // Requêtes des cadres : la coquille y joint l’identité du cadre, jamais celle que le message prétend.
    "frame.db.query": (args) => [{ demandeur: (args.subject as Json).reference, sql: args.sql }],
    "frame.db.execute": () => ({ changes: 1, lastInsertId: 1 }),
    "frame.functions.authorize": async (args) => {
      const subject = args.subject as { kind: string; module: string; reference: string };
      const reference = String(args.function);
      if (reference.split("/")[0] === subject.module) return null;
      await this.ensureGrant(subject, `function:${reference}`, `la fonction ${reference}`);
      return null;
    },
    "frame.clients.request": async (args) => {
      const subject = args.subject as { kind: string; module: string; reference: string };
      await this.ensureGrant(subject, `client:${args.client}`, `le client ${args.client}`);
      return { status: 200, ok: true, headers: {}, body: { chemin: args.path } };
    },
  };

  #open() {
    return this.snapshot();
  }
}

// ---------------------------------------------------------------------------------------------------------------
// Faux Claude Code
// ---------------------------------------------------------------------------------------------------------------

/**
 * Un agent Claude Code joué par script, tel que le pilote Rust le rend à l’interface : à chaque message de
 * l’utilisateur, il regarde l’espace, demande l’accord pour une commande, place une page (carte de placement posée par
 * l’outil `place_page`), l’écrit et conclut. `written` garde ce que l’interface lui a envoyé, sous la forme du flux de
 * Claude Code (`user`, `control_response`).
 */
export class FakeClaude {
  readonly #backend: FakeBackend;
  readonly spawned: Json[] = [];
  readonly written: Json[] = [];
  readonly #approvals = new Map<string, (option: string) => void>();
  #conversation = "";
  #session = "";
  killed = false;
  /** Réponse que l’utilisateur a donnée à la commande soumise à l’accord. */
  approvalAnswer: string | undefined;

  constructor(backend: FakeBackend) {
    this.#backend = backend;
  }

  spawn(args: Json) {
    this.spawned.push(clone(args));
    this.#conversation = String(args.conversation ?? "");
    this.#session = `session-${this.spawned.length}`;
    queueMicrotask(() => {
      this.#out({ type: "status", status: "connecting" });
      this.#out({ type: "status", status: "ready" });
    });
    return { handle: this.#session, sessionId: null };
  }

  kill(session: string) {
    if (session !== this.#session) return;
    this.killed = true;
    this.#out({ type: "status", status: "closed" });
  }

  #out(event: Json) {
    this.#backend.emit("agent:event", { ...event, session: this.#session });
  }

  receive(session: string, text: string) {
    this.written.push({ type: "user", message: { content: [{ type: "text", text }] } });
    void this.#turn(session);
  }

  answer(approvalId: string, optionId: string) {
    const behavior = optionId === "deny" ? "deny" : "allow";
    this.written.push({
      type: "control_response",
      response: { request_id: approvalId.replace(/^claude-/, ""), response: { behavior } },
    });
    this.#approvals.get(approvalId)?.(behavior);
  }

  async #turn(_session: string) {
    const backend = this.#backend;
    const tool = (itemId: string, kind: string, title: string, status: string, extra: Json = {}) =>
      this.#out({ type: "activity", itemId, kind, title, status, ...extra });
    this.#out({ type: "session", sessionId: "claude-session-1" });
    this.#out({ type: "status", status: "responding" });
    this.#out({ type: "message", itemId: "m1-text-0", content: "Je regarde ce que contient l’espace.", replace: true });
    tool("outil-1", "tool", "Outil · Alfred / space_overview", "running");
    tool("outil-1", "tool", "Outil · Alfred / space_overview", "completed", { content: "{}" });

    // Une commande hors de ce qui est permis : la carte d’accord attend l’utilisateur.
    const decided = new Promise<string>((resolve) => this.#approvals.set("claude-controle-1", resolve));
    this.#out({
      type: "approval",
      request: {
        id: "claude-controle-1",
        title: "Exécuter une commande",
        detail: "ls modules",
        options: [
          { id: "allow", label: "Autoriser", kind: "allow" },
          { id: "deny", label: "Refuser", kind: "deny" },
        ],
      },
    });
    this.approvalAnswer = await decided;
    tool("outil-2", "command", "Commande", "running", { detail: "ls modules", actions: [] });
    tool("outil-2", "command", "Commande", "completed", { detail: "ls modules", actions: [], content: "suivi" });

    // `place_page` sans emplacement : la carte de placement, puis l’écriture de la page.
    tool("outil-3", "tool", "Outil · Alfred / place_page", "running", { detail: '{\n  "title": "Recettes"\n}' });
    const answer = await backend.ask("agent:question", {
      conversation: this.#conversation,
      kind: "placement",
      payload: { title: "Recettes", description: "Les recettes de la famille.", icon: "chef-hat" },
    });
    let placed = "aucune page";
    if (answer.result) {
      const chosen = answer.result as { title: string; icon?: string; target: PlaceTarget };
      placed = backend.placePage(chosen.title || "Recettes", chosen.target, chosen.icon);
      backend.writePage(placed);
      backend.emit("space:changed");
    }
    tool("outil-3", "tool", "Outil · Alfred / place_page", "completed", { content: answer.error ?? placed });
    this.#out({ type: "message", itemId: "m4-text-0", content: `La page **${placed}** est prête.`, replace: true });
    this.#out({ type: "status", status: "idle" });
  }
}

/** Le faux backend en cours (installé par `install`). */
export function backend(): FakeBackend {
  if (!current) throw new Error("Aucun faux backend installé.");
  return current;
}
