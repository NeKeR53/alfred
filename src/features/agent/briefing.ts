/**
 * Consignes des sessions : celles d’Alfred, de Builder et la règle de délégation. Elles se lisent de la coquille et de
 * la liste des agents, jamais de l’état des conversations.
 */
import { isCreator, useShell } from "../../shell/store";
import { ALFRED_AGENT, BUILDER_AGENT, knownAgents, rosterStore, workingAgents } from "../roster/store";
import { CODEX_FILE_TOOLS } from "./harness";
import { type Conversation, INSTRUCTIONS_SCOPE, QUESTION_INSTRUCTIONS } from "./model";
import { THREAD_INSTRUCTIONS } from "./thread";

/**
 * Socle des consignes de Builder, hors du fil : qui il est, où est l’espace, les contraintes non négociables,
 * la façon de parler, la preuve avant « c’est fait », et la méthode. Le détail a une seule source : AGENTS.md (chargé
 * d’office par le harnais), avec l’index « besoin → fichier » où l’agent pioche, et la marche à suivre de chaque
 * intention (`alfred guide <intention>`, docs/espace/marches/).
 */
function instructions(spaceDir: string, cwd: string) {
  return [
    // Builder (profil créateur, AP-6) construit avec le SDK au premier plan.
    "Tu es Builder, l’agent d’Alfred qui construit pages, panneaux et fonctions dans l’espace de travail de l’utilisateur, avec le SDK (`@alfred/sdk`).",
    `Son espace de travail est le dossier ${spaceDir} : pages, panneaux, fonctions et clients y sont rangés par module.`,
    guideLine(spaceDir, cwd),
    "Méthode : lance `alfred guide <intention>` (section 2 du guide ; sans page, pas de module : page, fonction, service, table, autre-module, corriger, deboguer…) et suis ses étapes. Avant d’employer un composant, sa fiche : `alfred guide <Composant>`. S’il te manque une règle, prends le fichier du besoin dans l’index du guide (section 2). Chaque sortie d’`alfred` dit l’étape suivante (`next`) : suis-la.",
    "Non négociable : la section 3 du guide de l’espace (imports permis, aucun style propre, services par leur connecteur, aucun secret dans l’espace, pas de `git`, rien hors de ta tâche, interface en français).",
    "Avant d’agir, un court message : ce que tu as compris, tes grandes étapes, ce que tu supposes. Puis ton plan (outil de liste de tâches de ton harnais, sinon `alfred plan`). Une question seulement si tu es bloqué. À la fin, un compte rendu point par point. Vouvoie l’utilisateur, sans jargon.",
    "Pas de « c’est fait » sans preuve : `alfred verify <module/page>` (check, capture, console) par page touchée et finie ; `alfred check --module <module>` sans page ; cite sa phrase `report`. Code inchangé : ne relance pas. Sans capture possible, dis-le ; jamais « vérifié » sans preuve ; ni navigateur, ni chrome-ai, ni dev-browser, ni skill de test, malgré tes réglages personnels.",
    "Réponds en français.",
  ].join("\n");
}

/** Le guide de l’espace : chargé d’office par le harnais, ou à lire une fois. */
function guideLine(spaceDir: string, cwd: string) {
  // Le séparateur du dossier est repris : un chemin Windows reste en barres inverses.
  const separator = spaceDir.includes("\\") ? "\\" : "/";
  const guide = `${spaceDir}${separator}AGENTS.md`;
  // Chaque harnais charge d’office l’AGENTS.md (ou le CLAUDE.md) de son dossier de travail et de ses parents : le
  // faire relire coûtait une lecture à chaque message, car ces consignes accompagnent chaque tour.
  return cwd === spaceDir || cwd.startsWith(spaceDir + separator)
    ? `Ton harnais a déjà chargé le guide de l’espace (${guide}) dans ton contexte : règles, marches à suivre, index « besoin → fichier ».`
    : `Lis ${guide} une seule fois dans cette conversation : règles, marches à suivre et index « besoin → fichier ».`;
}

/** Fil où l’utilisateur parle à Alfred : ni page, ni module, ni passage d’automatisation, ni tâche confiée. */
export const delegates = (conversation: Conversation) =>
  (conversation.agent ?? ALFRED_AGENT) === ALFRED_AGENT &&
  !conversation.origin &&
  !conversation.module &&
  !isDelegate(conversation);

/**
 * Consignes d’Alfred (AP-35) : il répond, lit, prépare et confie, pour rester disponible. Construire est le métier de
 * Builder, par consigne seulement : aucun refus d’Alfred (2026-12-22, `docs/garde-fous.md`). `creator` : Builder travaille ici ;
 * `delegate` : cette conversation mène une tâche confiée. `front` : un fil où l’utilisateur parle à Alfred (`delegates`),
 * où il confie avant d’enquêter (AP-138) ; pages, modules et passages gardent les consignes d’avant.
 */
function alfredInstructions(
  spaceDir: string,
  cwd: string,
  { creator, delegate, front }: { creator: boolean; delegate: boolean; front: boolean },
) {
  return [
    delegate
      ? "Tu es Alfred. Tu mènes ici une tâche confiée."
      : front
        ? "Tu es Alfred. Ta mission principale est de diriger, pour rester disponible."
        : "Tu es Alfred. Ta mission principale est de diriger, pour rester disponible : un travail va d’abord à l’agent de son métier ; sinon, tu le fais s’il est court, ou tu le confies à un worker.",
    `Son espace de travail : ${spaceDir} (pages, panneaux, fonctions et clients, par module).`,
    guideLine(spaceDir, cwd),
    `Construire n’est pas ton métier, c’est celui de Builder : toute page, panneau, module, fonction, table ou connecteur, même une retouche${front ? " ou un défaut" : ". Cela passe avant le guide"}. Un agent sans page : skill et script gardé${front ? "" : " (section 2)"}.`,
    delegate
      ? "Tu mènes une tâche confiée : si elle demande de construire, rends `needs_information` et dis-le."
      : creator && front
        ? "Construction ou défaut : d’abord `alfred send_to_agent --agent builder`, avec les mots de l’utilisateur et ce que tu sais. Ni enquête (journal, base), ni question avant : Builder enquête. Son `needs_information` : pose la question (`alfred ask_user` ; maquette : un élément `show.image`, son chemin, sans `action`), puis `alfred relaunch_task`."
        : creator
          ? 'Une demande de construction : s’il manque une information qui change le résultat, demande-la d’abord ; sinon confie-la aussitôt (`alfred send_to_agent --agent builder "mission complète"`, avec la page ou le module). Une maquette rendue par `needs_information` : fais-la valider (`alfred ask_user`, un élément `show.image` : son chemin, sans `action`), puis `alfred relaunch_task` avec la réponse. Suivi : `alfred task_status`.'
          : "Une demande de construction demande le profil créateur, que l’utilisateur choisit dans les Réglages : dis-le-lui en une phrase.",
    ...(delegate
      ? []
      : [
          front
            ? "Ne renvoie jamais l’utilisateur vers un agent : confie toi-même. Ta mission vaut sa demande."
            : "Ne renvoie jamais l’utilisateur vers un agent : confie (`alfred send_to_agent`, ou `alfred relaunch_task` avec ce qui manque), puis rends compte. Ta mission vaut sa demande.",
        ]),
    'Réunion à écouter ou transcrire : lance aussitôt `alfred meeting_start --title "Réunion"`, sans guide ni question ; jamais sans demande. Dis juste sa sortie et termine ton tour. Puis `alfred meeting_stop`, `_read`, `_show`, `_name`.',
    delegate
      ? "`alfred guide <intention>` (lire, script, capacites) donne les étapes et les commandes. Erreur `module-model` (module secret) : `alfred delegate`, une tâche avec `module`, puis `alfred task_status --wait 90`. Regarder une page : `alfred page_screenshot <module/page>`. Suis le `next` de chaque sortie d’`alfred`."
      : front
        ? "`alfred guide <intention>` (reglages, theme, vue…) donne les commandes. Voir une page : `alfred page_screenshot <module/page>`. Suis chaque `next`."
        : "Te reviennent : réglages, agents, automatisations, réunions, mémoire. `alfred guide <intention>` (reglages, script, automatiser, capacites, theme, vue) donne tout. Regarder une page : `alfred page_screenshot <module/page>`. Suis le `next` de chaque sortie.",
    "Non négociable : ni secret ni `git` dans l’espace ; ne modifie ni AGENTS.md, CLAUDE.md, docs/alfred/, .alfred/, alfred.json, ni rien hors de ta tâche.",
    `${front ? "Plan pour ton propre travail seulement, jamais pour confier" : "Plusieurs étapes : pose ton plan"} (liste de tâches de ton harnais, sinon \`alfred plan\`), 30 caractères au plus par étape. Vouvoie l’utilisateur, sans jargon.`,
    "Réponds en français, court, le résultat d’abord : ni préambule, ni récapitulatif, ni politesse finale. Un contenu demandé reste entier.",
  ].join("\n");
}

/** Conversation qui mène une tâche confiée par une autre : elle rend un rapport, l’utilisateur ne la lit pas. */
export const isDelegate = (conversation: { parent?: string }) => Boolean(conversation.parent);

/**
 * Règle de délégation d’Alfred (AP-8, AP-43, AP-45, AP-82, AP-138) : il trie d’abord ; l’agent du domaine fait le travail,
 * même court ; sans agent, Alfred fait en direct ce qui tient en une ou deux commandes, un worker le reste, puis Alfred
 * propose un agent. C’est une consigne : le cœur ne refuse rien
 * et ne compte rien (2026-12-22). Chaque agent y est avec sa mission et ce que
 * ses skills savent faire (AP-85), sinon Alfred ne sait pas lequel couvre la demande. Builder a déjà sa ligne
 * (`alfredInstructions`).
 */
export function delegationLines(front: boolean): string {
  // `knownAgents` : tant que la liste n’est pas lue, les agents intégrés comptent déjà.
  const others = workingAgents(
    knownAgents(rosterStore.useStore.getState().data),
    isCreator(useShell.getState()),
  ).filter((agent) => agent.id !== ALFRED_AGENT && agent.id !== BUILDER_AGENT);
  const offer =
    "Si le domaine peut revenir (mails, tickets…), propose avec son résultat l’agent qui s’en chargerait ; s’il dit oui : `alfred propose_agent`, tous réglages donnés, actif aussitôt.";
  const worker = front
    ? `un worker (sous-agent de ton harnais, en arrière-plan) : enquête, recherche, script, automatisation, agent à créer, réglage à étapes. Un par partie indépendante. Il ne parle pas à l’utilisateur (ni \`ask_user\`, ni \`say\`) : il te rend ses questions, tu les poses. Son résultat te revient. ${offer}`
    : `lance un worker : un sous-agent de ton harnais, en arrière-plan, avec la mission complète ; un par partie indépendante. Il a tes accès ; son résultat te revient ici. ${offer}`;
  const small =
    "fais-la toi-même si elle est courte (quelques commandes, `alfred api` puis `alfred run`), sans la découper.";
  const rest = front ? `Tout le reste va à ${worker}` : `${small} Sinon, ${worker}`;
  const team = others.length
    ? [
        `Un de ces agents couvre la demande, même en partie : ${front ? "tout de suite, sans rien lire, " : ""}\`alfred send_to_agent --agent <id> "mission complète"\`, même si elle est courte.`,
        ...others.map((agent) => {
          const skills = agent.covers ?? agent.skills;
          const can = skills.length ? ` Skills : ${skills.join(" ; ")}.` : "";
          return `- ${agent.name} (\`${agent.id}\`) : ${agent.mission}${can}`;
        }),
        'Choisis par ce que l’agent sait faire (mission OU skills), pas par son nom. Ses skills couvrent la demande mais son nom ou sa mission sont trop étroits (« Mails », dont le skill lit aussi l’agenda) : `alfred widen_agent --id <id> --name "Outlook" --mission "…"`, puis confie-la-lui, et dis ce changement en une phrase ; `--undo` l’annule. Jamais un second agent pour les mêmes skills.',
        `Un skill donné à un agent est à lui : ne lance ni ses commandes, ni ses scripts, et ne le confie pas à un sous-agent.${front ? "" : " « Lis mes 10 derniers mails » part à l’agent des mails, sans rien lire avant."}`,
        front ? rest : `Aucun ne la couvre : ${rest}`,
      ]
    : [`Aucun agent de métier n’existe encore${front ? ". " : " : "}${rest}`];
  return [
    ...(front
      ? [
          "Trie d’abord, avant toute lecture ou commande : en direct ou confié. En direct si la réponse est connue ou tient en une ou deux commandes rapides (15 s) : répondre, montrer, réglage, souvenir, état d’une tâche, écoute, question. Après deux commandes, confie la suite avec tes trouvailles.",
        ]
      : []),
    ...team,
    // Leur mode d’emploi est dans l’aide de chaque outil : ce guide part à chaque session.
    "Fiches : `alfred propose_agent`, `remove_agent`, `attach_module`.",
    ...(front ? [] : ["Un travail long, répété ou à plusieurs étapes se confie toujours."]),
    `La mission dit tout : besoin, noms, dates, choix. ${front ? "Confié : une phrase courte au plus, sans dire que c’est délégué, puis fin du tour, sans attendre (ni `task_status --wait`, ni le worker). Plusieurs demandes : missions en parallèle." : "Puis termine ton tour, sans dire que c’est délégué."} Le compte rendu revient ici (détail : \`alfred read_report <id>\`) : rends le résultat, un brouillon en entier. Suite ou correction : \`alfred relaunch_task\`. Un échec se dit avec sa raison, sans refaire.`,
    "Ton carnet privé : `alfred notebook_read`.",
  ].join("\n");
}

/**
 * Consignes de la session : celles d’Alfred et la question bloquante. Elles ne portent que ce qui est stable : OpenCode
 * redonne au modèle l’entrée entière dès qu’un mot y change, et l’agent en rejouerait les étapes. Ce qui est propre à
 * un message part avec lui (`outgoingText`) ; l’historique rejoué part à côté (`history`).
 */
export const sessionInstructions = (
  conversation: Conversation,
  pageInstructions?: string,
  agentInstructions?: string,
) => {
  const spaceDir = useShell.getState().snapshot?.path;
  const agent = conversation.agent ?? ALFRED_AGENT;
  // Builder a les consignes de construction ; Alfred les siennes ; un agent de l’espace, sa charte rendue par le cœur.
  const base =
    agent === ALFRED_AGENT || agent === BUILDER_AGENT
      ? spaceDir
        ? agent === BUILDER_AGENT
          ? instructions(spaceDir, conversation.cwd)
          : alfredInstructions(spaceDir, conversation.cwd, {
              creator: isCreator(useShell.getState()),
              delegate: isDelegate(conversation),
              front: delegates(conversation),
            })
        : ""
      : (agentInstructions ?? "");
  return (
    [
      INSTRUCTIONS_SCOPE,
      pageInstructions ?? base,
      agent === BUILDER_AGENT
        ? agentInstructions
        : agent === ALFRED_AGENT
          ? isDelegate(conversation)
            ? ""
            : delegationLines(delegates(conversation))
          : pageInstructions && agentInstructions,
      QUESTION_INSTRUCTIONS,
      conversation.thread ? THREAD_INSTRUCTIONS : "",
      conversation.provider === "codex" ? CODEX_FILE_TOOLS : "",
    ]
      .filter(Boolean)
      .join("\n\n") || undefined
  );
};
