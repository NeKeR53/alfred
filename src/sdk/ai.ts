/** SDK : iA : questions, décisions, agents. */

import { request } from "./bridge";

// --- IA --------------------------------------------------------------------------------------------------------

export interface OneShotOptions {
  /** Ce que le modèle doit produire. */
  instruction: string;
  /** Données de la page utiles à la réponse (objet sérialisable ou texte). */
  context?: unknown;
  /** Schéma JSON de la réponse attendue ; Alfred valide la réponse et relance une fois si elle est invalide. */
  schema: Record<string, unknown>;
}

/** Un choix : son libellé seul, ou un libellé et ce qu’il recouvre (aide le modèle à trancher). */
export type DecisionChoice = string | { label: string; description?: string };

/** Une question posée au modèle de décision local. */
export type DecisionQuestion =
  | {
      /** Un choix parmi des options (par défaut). */
      type?: "choice";
      question: string;
      /** Les choix, dans l’ordre, ou un objet libellé → description. Moins de 20 de préférence. */
      choices: DecisionChoice[] | Record<string, string>;
    }
  | {
      /** Un niveau sur une échelle ordonnée. */
      type: "score";
      question: string;
      /** Les niveaux, du plus bas au plus haut. */
      choices: string[];
    }
  | {
      /** Oui ou non. */
      type: "yesno";
      question: string;
      /** Ce que veut dire oui, ce que veut dire non (facultatif). */
      choices?: { yes?: string; no?: string };
    };

export type DecisionAnswer =
  | {
      type: "choice";
      /** Le libellé retenu. */
      choice: string;
      /** Probabilité du choix retenu, entre 0 et 1. */
      confidence: number;
      /** Probabilité de chaque choix. */
      probabilities: Record<string, number>;
    }
  | {
      type: "score";
      /** Niveau espéré (moyenne pondérée, 0 pour le premier niveau). */
      score: number;
      /** Niveau le plus probable (son indice). */
      level: number;
      confidence: number;
      /** Probabilité de chaque niveau, dans l’ordre. */
      probabilities: number[];
    }
  | {
      type: "yesno";
      answer: boolean;
      /** Probabilité du oui. */
      probability: number;
      confidence: number;
    };

/** Questions toutes prêtes (celles du modèle, en anglais ; le texte peut être en français). */
export type DecisionPreset = "triage" | "email" | "guard" | "moderation" | "router";

/** Texte à lire : une chaîne, un objet (ses champs), ou une liste de messages (les derniers comptent). */
export type DecisionText = string | Record<string, unknown> | unknown[];

export interface DecideOptions {
  text: DecisionText;
  question: string;
  choices: DecisionChoice[] | Record<string, string>;
}

export interface DecideManyOptions {
  text: DecisionText;
  /** Plusieurs questions, chacune sous son identifiant. */
  questions?: Record<string, DecisionQuestion>;
  /** Ou un jeu de questions tout prêt. */
  preset?: DecisionPreset;
}

export interface Decision {
  choice: string;
  confidence: number;
  probabilities: Record<string, number>;
  /** Le texte dépassait ce que le modèle lit (environ 1 000 jetons, question comprise) et a été coupé. */
  truncated: boolean;
}

export interface Decisions {
  answers: Record<string, DecisionAnswer>;
  truncated: boolean;
}

export interface DecideLearnedOptions {
  /** Identifiant d’une décision apprise de l’espace (`pastille/agent`) : ses choix et ses exemples sont les siens. */
  decision: string;
  text: DecisionText;
}

/** Réponse d’une décision apprise. Décider n’apprend rien. */
export interface LearnedDecision {
  decision: string;
  /** Toujours un des choix de la décision. */
  choice: string;
  probabilities: Record<string, number>;
  confidence: number;
  /** `auto` : le choix vaut de lui-même ; `review` : à revoir (abstention, trop peu d’exemples, choix changés). */
  route: "auto" | "review";
  abstain: boolean;
  reason: string;
  examples: number;
  minExamples: number;
  /** Trop peu d’exemples : la décision prédit sans être sûre (mode ombre). */
  shadow: boolean;
}

/** Une décision apprise de l’espace : sa question, ses choix, ses exemples et son état. */
export interface LearnedDecisionInfo {
  id: string;
  question: string;
  choices: Array<{ id: string; name: string }>;
  examples: number;
  minExamples: number;
  status: "model-missing" | "shadow" | "learning" | "relearning" | "ready";
}

/** Les choix sous forme de liste, pour garder leur ordre jusqu’au modèle. */
function orderedChoices(choices: unknown): unknown {
  if (Array.isArray(choices) || choices === null || typeof choices !== "object") return choices;
  return Object.entries(choices as Record<string, unknown>);
}

export interface AgentStartOptions {
  /** Consigne de départ de l’agent. */
  instruction: string;
  /** Contexte de la page transmis à l’agent. */
  context?: unknown;
  /** Titre de la conversation. */
  title?: string;
  /**
   * Fonctions que l’agent peut appeler comme outils, en plus de celles déjà proposées aux agents : `"fonction"`,
   * `"module/fonction"`, ou `{ name, input }` dont les entrées sont imposées (le modèle ne peut pas les changer).
   */
  functions?: Array<string | { name: string; input: Record<string, unknown> }>;
  /**
   * Dossier de travail : un dossier accordé au module (`folders`) et un sous-dossier facultatif. Sans dossier, l’agent
   * travaille dans le dossier du module.
   */
  folder?: { id: string; path?: string };
  /**
   * `"espace-de-travail"` (par défaut) : l’agent n’agit que dans son dossier de travail, sans demande ; ce qui en
   * sortirait est refusé. `"complet"` : il fait ce qu’il veut, sans aucune demande d’autorisation.
   */
  mode?: "espace-de-travail" | "complet";
  /**
   * Harnais, modèle et effort de la conversation ; `model` et `effort` demandent `provider`. Absent, ou harnais pas
   * installé : « Pour vos modules » (Réglages › Modèles › Répondre), et le journal l’explique. Le choix ne change ni l’accord ni le
   * périmètre.
   */
  provider?: "claude" | "codex" | "opencode";
  model?: string;
  effort?: string;
  /** Conversation qui répartit le travail entre d’autres agents (outils de délégation). */
  coordinator?: boolean;
  /** Schéma JSON du résultat attendu en fin de conversation. */
  resultSchema?: Record<string, unknown>;
}

/**
 * Décision locale : le modèle de décision d’Alfred lit `text` et choisit parmi `choices`, avec la probabilité de
 * chaque choix. Calculé sur cet ordinateur, en une fraction de seconde, sans service ni coût. Avec `questions` ou
 * `preset`, plusieurs questions typées en un appel. Rejette tant que le modèle n’est pas téléchargé (Réglages ›
 * Modèles › Voir, entendre, chercher).
 */
function decide(options: DecideOptions): Promise<Decision>;
function decide(options: DecideManyOptions): Promise<Decisions>;
/** Décision apprise : `decision` nomme une décision de l’espace (`ai.learnedDecisions`), qui choisit parmi ses choix. */
function decide(options: DecideLearnedOptions): Promise<LearnedDecision>;
function decide(
  options: DecideOptions | DecideManyOptions | DecideLearnedOptions,
): Promise<Decision | Decisions | LearnedDecision> {
  const params: Record<string, unknown> = { ...options };
  if ("choices" in options) params.choices = orderedChoices(options.choices);
  if ("questions" in options && options.questions)
    params.questions = Object.entries(options.questions).map(([id, question]) => [
      id,
      { ...question, choices: orderedChoices(question.choices) },
    ]);
  return request("ai.decide", params);
}

export const ai = {
  /** Appel unique : une consigne et un contexte entrent, un objet conforme au schéma sort. Sans outil. */
  oneShot<Output = unknown>(options: OneShotOptions): Promise<Output> {
    return request<Output>("ai.oneShot", options);
  },
  decide,
  /** Décisions apprises de l’espace (Laya 0.5, sur cet ordinateur), à utiliser par `ai.decide({ decision, text })`. */
  learnedDecisions(): Promise<{ decisions: LearnedDecisionInfo[] }> {
    return request("ai.learnedDecisions", {});
  },
  /**
   * Lance une conversation d’agent, affichée dans le panneau de droite de la page. La promesse se résout à la fin
   * du premier tour, avec le dernier message de l’agent et, si un schéma est fourni, son résultat structuré.
   */
  startAgent<Result = unknown>(
    options: AgentStartOptions,
  ): Promise<{ conversationId: string; message: string; result?: Result }> {
    return request("ai.startAgent", options);
  },
  /** Envoie un message à une conversation que ce module a lancée ; la relance si elle était au repos. */
  sendToAgent(conversationId: string, message: string): Promise<void> {
    return request("ai.sendToAgent", { conversationId, message });
  },
  /**
   * Relance une conversation lancée par ce module quand l’événement `event` (« module/evenement ») arrive, ou à
   * l’échéance (60 minutes par défaut, 7 jours au plus). `match` filtre son contenu. Le suivi survit à un redémarrage.
   */
  watch(options: AgentWatchOptions): Promise<{ id: string }> {
    return request("ai.watch", options);
  },
  /** Annule un suivi posé par `ai.watch`. */
  cancelWatch(id: string): Promise<void> {
    return request("ai.cancelWatch", { id });
  },
};

export interface AgentWatchOptions {
  conversationId: string;
  event: string;
  match?: Record<string, unknown>;
  timeoutMinutes?: number;
  /** Ce qui est attendu, montré à l’utilisateur (« la CI de alpha »). */
  label?: string;
}
