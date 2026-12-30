/** Modèles partagés avec le backend (voir `src-tauri/src/space/`). */

export interface Diagnostic {
  message: string;
  line?: number;
  column?: number;
}

export interface Uses {
  clients?: string[];
  functions?: string[];
}

export interface ResolvedPage {
  /** `module/page`, ou `module/page@instance` dans une section par instance. */
  reference: string;
  module: string;
  id: string;
  title: string;
  icon: string | null;
  description: string;
  hidden: boolean;
  readOnly: boolean;
  missing: boolean;
  errors: Diagnostic[];
  uses: Uses;
  panel: ResolvedPage | null;
  /** Page placée en panneau : son usage. Seul le détail (`detail`, par défaut) attend une sélection pour s’afficher. */
  panelRole?: PanelRole;
  /** Instance du client que montre la page, dans une section par instance. */
  instance?: string | null;
  /** Besoin client dont la page suit les instances : le sien (`perInstance` de la page), sinon celui de sa section. */
  perInstance?: string | null;
  /** Modèle dont la page est la copie (`module/page`) ; `reference` est la sienne, ou porte un suffixe `@…`. */
  template?: string;
  /** Compte choisi pour chaque besoin (`jira` → `acme`). */
  accounts?: Record<string, string>;
  /** La page attend un compte : ce qu’il faut faire, montré à sa place. */
  waiting?: string | null;
  /** Page agent : rendue par la coquille, sans fichier TSX. */
  agent?: AgentPageDecl;
}

/** Usage du panneau de droite d’une page (`placement.role`, guides/page.md, « Le panneau de droite »). */
export type PanelRole = "detail" | "assistant" | "tools" | "preview" | "activity";
/** Les usages du panneau de droite, dans l’ordre où l’interface les propose (`coquille.json`, `panneau`). */

/** Champ `agent` d’une page dans `module.json` ; le cœur relit lui-même ce qui touche au périmètre. */
export interface AgentPageDecl {
  instruction: string;
  functions: Array<string | { name: string; input: Record<string, unknown> }>;
  folder?: { id: string; path?: string };
  provider?: string;
  model?: string;
  effort?: string;
  /** `accord` (par défaut) ou `espace-de-travail`. */
  mode?: string;
  suggestions?: string[];
}

/** Modèle de page d’un module : l’utilisateur en fait des pages et des onglets. */
export interface PageTemplate {
  /** `module/page`. */
  reference: string;
  module: string;
  title: string;
  icon: string | null;
  description: string;
  /** Section déclarée où le module le range (`module/section`). */
  section: string;
  /** Besoins clients du modèle et de son panneau. */
  needs: string[];
  /** Besoin dont la page montre un compte : sans compte, elle attend. */
  perInstance: string | null;
}

/** Section déclarée par un module : l’apparence d’une page et ses onglets par défaut. */
export interface SectionTemplate {
  id: string;
  module: string;
  label: string;
  icon: string | null;
  iconUrl: string | null;
  color: string | null;
  pages: string[];
  /** Le module la propose hors du menu : elle s’ouvre par Ctrl+K ou par un lien. */
  hiddenByDefault?: boolean;
}

/** Onglet demandé à la création d’une page ou d’un onglet. */
export interface NewTab {
  page: string;
  label?: string;
  accounts?: Record<string, string>;
}

export interface ResolvedSection {
  /** `module/section`, ou `module/section@instance` pour la copie d’une section par instance. */
  id: string;
  module: string;
  label: string;
  /** Nom d’icône Lucide, ou chemin d’une image du module (`icons/jira.svg`). */
  icon: string | null;
  /** Adresse `data:` de l’icône image, quand elle est lisible ; absente pour une icône Lucide. */
  iconUrl?: string | null;
  color: string | null;
  hidden: boolean;
  pages: ResolvedPage[];
  /** Besoin client dont la section suit les instances. */
  perInstance?: string | null;
  /**
   * Affichage des comptes : une copie de la section par compte (`sections`, par défaut), ou une seule section avec
   * un onglet par compte (`tabs`), dont chaque page porte son `instance`.
   */
  instancesAs?: "sections" | "tabs";
  /** Instance que montre cette copie de la section. */
  instance?: string | null;
  /** Section déclarée dont celle-ci est la copie. */
  instanceOf?: string | null;
  /** Section par instance sans instance à montrer : ce qu’il faut faire. */
  waiting?: string | null;
}

interface ModuleOrigin {
  marketplace: string;
  version: string;
  commit: string;
  detached?: boolean;
  pinned?: boolean;
  /** Modifié sur place avec l’accord de l’utilisateur : modifiable, toujours lié à son marketplace. */
  edited?: boolean;
}

export interface ClientNeed {
  id: string;
  label: string;
  baseUrl?: string;
  auth?: string;
  /** Aide du parcours de configuration : où trouver la clé, quel compte utiliser. */
  help?: string;
  /** Le module fonctionne sans ce service. */
  optional?: boolean;
  /** Modèle du service (forme de `clients/<id>.json`, sans secret ni compte), créé tel quel par le parcours. */
  client?: Record<string, unknown>;
}

/** Module dont un autre utilise les fonctions et les clients (`requires` du manifeste). */
export interface Requirement {
  module: string;
  minVersion?: string;
}

export interface ModuleSummary {
  id: string;
  name: string;
  version: string;
  description: string;
  readOnly: boolean;
  origin: ModuleOrigin | null;
  /** Publications d’un module développé ici : une par marketplace (adresse git), la dernière version envoyée. */
  published?: Array<{ marketplace: string; version: string; commit: string }>;
  /** Masqué du menu, avec toutes ses sections et ses pages (dépendance installée d’office, ou choix). */
  hidden: boolean;
  requires: Requirement[];
  /** Modules de l’espace qui dépendent de celui-ci. */
  requiredBy: string[];
  pages: number;
  functions: number;
  clients: ClientNeed[];
  /** Skills dont le module dépend (`skill`, puis `skills`) : sans eux, ses pages ne s’affichent pas. */
  skills?: string[];
  webhooks: Array<{ id: string; description: string; function: string }>;
  schedules: Array<{
    id: string;
    description: string;
    function: string;
    everyMinutes?: number;
    everySeconds?: number;
    at?: string;
  }>;
  /** Parcours de configuration : texte d’accueil (`setup` du manifeste). */
  setup?: { welcome?: string } | null;
  /** Tables partagées entre les membres d’une équipe par un dépôt git (`sync.tables` du manifeste). */
  sync?: string[];
  /** Agent imposé par le module (`agent` de `module.json`) : autorisation, harnais, modèle, effort. */
  agent?: { autonomy?: "strict" | "workspace" | "ask"; provider?: string; model?: string; effort?: string };
  /** Le module sait envoyer des fichiers dans la mémoire (`memory` de `module.json`) ; `help` dit lesquels. */
  memory?: { help?: string };
  /** Empreinte du code du module : ses pages se rechargent quand elle change, et seulement alors. */
  code?: string;
}

export interface ResolvedFunction {
  reference: string;
  module: string;
  id: string;
  description: string;
  input: unknown;
  output: unknown;
  tool: boolean;
  missing: boolean;
  errors: Diagnostic[];
  uses: Uses;
  /** Langage : TypeScript (dans l’interface) ou script lancé par Alfred. */
  runtime: FunctionRuntime;
  /** Lecture ou écriture chez le service ; absent, la fonction compte comme une écriture. */
  effect?: FunctionEffect | null;
  /** Écriture qui ne fait qu’un brouillon chez le service, sans rien envoyer (`draft` du manifeste, AP-31). */
  draft?: boolean;
  /** État partagé du module que la sortie de cette lecture alimente (`states` du manifeste). */
  state?: string | null;
  /** Type d’entité du module que la sortie met à jour (`entities` du manifeste). */
  entity?: string | null;
  /** Champ de l’entrée qui porte la sous-clé de l’état, ou l’identifiant de l’entité lue seule. */
  param?: string | null;
  /** Cas de test déclarés avec la fonction. */
  tests?: FunctionTestCase[];
  /** Nombre de réponses d’exemple déclarées (mode « données d’exemple »). */
  examples?: number;
  /** Script gardé par l’agent (Code Mode) : il ne tourne qu’accepté par l’utilisateur. */
  kept?: "toValidate" | "accepted";
  /** Skill qui apporte la fonction (`alfred.skill.json`) ; absent, elle vient du `module.json` du module. */
  skill?: string | null;
}

export type FunctionRuntime = "ts" | "bash" | "pwsh" | "python";
export type FunctionEffect = "read" | "write";

interface FunctionTestCase {
  name: string;
  input: unknown;
  /** Test d’écriture : cible que l’utilisateur choisit, placée à `input[field]`. */
  target?: { field: string; label: string; hint?: string };
  expect?: unknown;
}

export interface Snapshot {
  path: string;
  name: string;
  accent: string | null;
  sections: ResolvedSection[];
  settingsPages: ResolvedPage[];
  /** Vues de conversation des modules (`placement: { kind: "conversation" }`), ouvertes par l’agent. */
  conversationViews?: ResolvedPage[];
  modules: ModuleSummary[];
  functions: ResolvedFunction[];
  bindings: Record<string, string>;
  problems: Array<{ module: string; message: string }>;
  /** Réorganisation enregistrée par l’utilisateur (`alfred.json`) ; l’interface la modifie puis la renvoie entière. */
  layout?: Layout;
  /** Modules affichés avec leurs données d’exemple (réglage du poste, hors de l’espace). */
  examples?: string[];
  /** Modèles de pages des modules. */
  templates?: PageTemplate[];
  /** Sections déclarées par les modules. */
  sectionTemplates?: SectionTemplate[];
  /** Onglets qui se servent de chaque compte : `client/instance` → références. */
  accountUsage?: Record<string, string[]>;
  /** Services dont les comptes peuvent servir à chaque besoin (`module/besoin` → clients), le sien d’abord. */
  compatibleClients?: Record<string, string[]>;
  /** Sections du menu créées pendant l’usage par les modules (`menu.addSection`), dans l’ordre de création. */
  createdSections?: CreatedSection[];
}

/** Section du menu créée par un module : un titre repliable, avec les entrées de sa zone dessous. */
export interface CreatedSection {
  module: string;
  /** Identifiant donné par le module (« atlas ») ; ses entrées sont la zone `section:<module>/<id>`. */
  id: string;
  title: string;
  /** Page du module ouverte par une entrée qui ne nomme pas la sienne (identifiant de page). */
  page: string;
}

export interface Override {
  label?: string;
  icon?: string;
  color?: string;
  hidden?: boolean;
  placement?: Placement;
}

export interface Layout {
  sections: string[];
  tabs?: Record<string, string[]>;
  settings?: string[];
  overrides?: Record<string, Override>;
}

type Placement =
  | { kind: "tab"; section: string }
  | { kind: "panel"; page: string }
  | { kind: "settings" }
  | { kind: "conversation" };

export type PlaceTarget =
  | { kind: "menu"; label: string; icon?: string; color?: string; hiddenByDefault?: boolean }
  | { kind: "tab"; section: string }
  | { kind: "panel"; page: string; role?: PanelRole }
  | { kind: "settings" };

export interface AppInfo {
  version: string;
  serverPort: number;
  pageBase: string;
  platform: string;
  home: string | null;
}

export interface Commit {
  id: string;
  message: string;
  date: string;
  files: string[];
  /** Lignes ajoutées et retirées par fichier, dans l’ordre de `files` ; `null` pour un fichier binaire. */
  lines?: (FileLines | null)[];
}

export interface FileLines {
  added: number;
  removed: number;
}

export const SECTION_COLORS = ["steel", "blue", "violet", "pink", "red", "orange", "green", "teal"] as const;
export type SectionColor = (typeof SECTION_COLORS)[number];

/** Dessin d’une icône d’agent (AP-164), lu par le cœur dans un SVG d’une seule couleur. */
export interface AgentDrawing {
  viewBox: string;
  /** Formes et attributs SVG (`stroke-width`…), d’une liste fermée par le cœur. */
  nodes: [string, Record<string, string>][];
}
