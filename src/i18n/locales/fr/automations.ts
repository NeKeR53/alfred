/** Libellés de la rubrique `automations`, en français : la référence des autres langues (`../<langue>/automations.ts`). */
export const automations = {
  // Déclencheur et action, en clair (`api.ts`).
  triggerCron: (cron: string) => `Planning ${cron}`,
  triggerWebhook: "Appel HTTP local",
  triggerScript: "Script",
  triggerState: (state: string, params: string) => `Quand ${state} change${params ? ` (${params})` : ""}`,
  actionFunction: (name: string) => `fonction ${name}`,
  actionSteps: (count: number, functions: string) => `${count} étapes : ${functions}`,
  actionScript: (name: string) => `script ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `agent de la page ${page}${existing ? " dans une conversation existante" : ""}, ${minutes} min au plus`,
  validationInPage: (page: string, what: string) => `avec l’agent de la page ${page}, ${what}`,
  notSecretModel: (model: string) => `${model} n’est pas un modèle secret.`,
  pageDocument: "Document de la page",
  pageDocumentText: (title: string, id: string) =>
    `Cette conversation porte sur le document « ${title} » de la page (identifiant : ${id}).`,
  agentOf: "Quel agent",
  spaceAgentOption: "L’agent d’Alfred",
  spaceAgentDescription: "Il appelle les fonctions de l’espace et écrit dans le dossier de l’automatisation.",
  pageAgentOption: "L’agent d’une page",
  pageAgentDescription:
    "Celui de la page choisie, réglé comme elle : son modèle, ses fonctions, son dossier et les skills de son module.",
  page: "Page",
  pageSelectDescription:
    "Les pages qui ont un agent. Une page qui place ses conversations elle-même apparaît après sa première ouverture.",
  noAgentPage: "Aucune page avec un agent dans l’espace.",
  document: "Document",
  noDocument: "Aucun document",
  documentDescription:
    "Les documents de la page qui ont déjà une conversation. Chaque passage porte sur lui et se range avec lui dans la page.",
  newPageConversationDescription: "Chaque passage ouvre une conversation de la page, retrouvée dans sa liste.",
  targetPageDescription:
    "Une conversation de cette page, en mode « Seulement dans son dossier ». Changer de conversation remet l’automatisation à valider.",
  actionAgent: (existing: boolean, minutes: number) =>
    `agent${existing ? " dans une conversation existante" : ""}, ${minutes} min au plus`,

  // Modèle unique (`model.ts`).
  functionMissingRuns: "Fonction introuvable : les exécutions échoueront.",
  onEachCall: "À chaque appel de son adresse",
  functionMissingCalls: "Fonction introuvable : les appels échoueront.",
  lastCallFailed: "Le dernier appel a échoué : voir l’historique.",
  badge: {
    invalid: "À corriger",
    toValidate: "À valider",
    running: "En cours",
    failed: "En échec",
    paused: "En pause",
    active: "Active",
    proposal: "Correction proposée",
  },
  validationMessageInConversation: (title: string) => `un message dans la conversation « ${title} »`,
  validationNewConversation: "une conversation neuve avec l’agent",
  validationAgent: (what: string, minutes: number, instruction: string) =>
    `${what} (${minutes} min au plus), consigne : « ${instruction} »`,
  validationScript: (name: string) => `le script ${name}, dans son état actuel`,
  validationIf: (condition: string) => ` si ${condition}`,
  validationMessage: (trigger: string, what: string) => `${trigger} : elle lancera ${what}, sans vous demander.`,

  // Section de la fiche d’un module (`ModuleAutomations.tsx`).
  title: "Automatisations",
  notRead: (error: string) => `Les automatisations n’ont pas pu être lues. ${error}`,
  sectionDescription: "Ce que le module lance de lui-même, tant qu’Alfred est ouvert.",
  followInActivity: "Suivre dans Activité",
  running: "en cours",
  failedAt: (when: string) => `échec à ${when}`,
  succeededAt: (when: string) => `réussie à ${when}`,
  neverRun: "jamais lancée",

  // Passages agentiques (`agentRuns.ts`).
  triggerData: "Données du déclencheur",
  marker: (name: string) => `Depuis l’automatisation « ${name} »`,
  runImpossible: (title: string, why: string) => `Passage impossible : la conversation « ${title} » ${why}.`,
  conversationDeleted: "a été supprimée",
  conversationArchived: "est archivée",
  conversationTitle: (name: string) => `${name} · automatisation`,
  conversationOrigin: (name: string) => `l’automatisation « ${name} »`,

  // Formulaire (`AutomationForm.tsx`).
  inputNotObject: 'L’entrée doit être un objet JSON, par exemple {} ou { "projet": "ACME" }.',
  inputReserved: "La clé « event » est réservée : elle reçoit ce qu’apporte le déclencheur.",
  inputUnreadable: "JSON illisible : vérifiez les guillemets et les virgules.",
  scriptCreated: "Script créé",
  modified: "Automatisation modifiée",
  created: "Automatisation créée",
  editTitle: (name: string) => `Modifier « ${name} »`,
  newTitle: "Nouvelle automatisation",
  formDescription: "Une action lancée sans vous, tant qu’Alfred est ouvert.",
  cancel: "Annuler",
  save: "Enregistrer",
  name: "Nom",
  namePlaceholder: "Relance des impayés",
  action: "Action",
  stepsOption: "Étapes, dans l’ordre",
  stepsDescription:
    "Des fonctions et des capacités d’Alfred, puis un agent si besoin. La sortie d’une étape nourrit la suivante, avec des conditions simples.",
  scriptOption: "Script",
  scriptDescription:
    "Une fonction qui enchaîne les autres avec sa propre logique (Python ou TypeScript). Son code fait partie de votre accord.",
  agentOption: "Agent",
  agentDescription: "Une conversation sans surveillance, avec l’agent d’Alfred ou celui d’une page.",
  step: (index: number) => `Étape ${index}`,
  function: "Fonction",
  noFunction: "Aucune fonction dans l’espace : demandez-en une à l’agent.",
  account: "Compte",
  accountDescription: "Passé à la fonction dans input.instance.",
  noAccount: "Aucun (compte par défaut)",
  input: "Entrée (JSON)",
  inputFirstDescription:
    'Objet passé à la fonction. Une valeur "$event.body.id" est remplacée par la donnée du déclencheur.',
  inputNextDescription:
    'Une valeur "$prev.total" (étape précédente), "$steps.1.items" ou "$event.body.id" est remplacée par la valeur lue.',
  when: "Lancer seulement si",
  whenFirstPlaceholder: "$event.body.type == paiement",
  whenNextPlaceholder: "$prev.total > 0",
  whenDescription: "Une comparaison : == != > >= < <= contient existe vide non-vide. Vide : toujours.",
  stopIf: "Arrêter ensuite si",
  stopIfPlaceholder: "$prev.restant == 0",
  continueOnError: "Continuer si elle échoue",
  removeStep: (index: number) => `Retirer l’étape ${index}`,
  addStep: "Ajouter une étape",
  script: "Script",
  scriptSelectDescription:
    "Une fonction de l’espace. Elle reçoit input.event et appelle les autres par functions.call.",
  newPythonScript: "Nouveau script Python",
  newTypeScriptScript: "Nouveau script TypeScript",
  scriptNotOpened: "Le script ne s’est pas ouvert",
  openScript: "Ouvrir le script",
  instruction: "Consigne",
  instructionPlaceholder:
    "Relis les factures impayées de plus de 30 jours et relance chaque client par sa fonction d’envoi.",
  instructionDescription:
    "L’agent reçoit aussi les données du déclencheur. Personne ne regarde : il appelle les fonctions de l’espace et écrit dans son dossier, rien d’autre, et ne pose pas de question.",
  maxDuration: "Durée maximale",
  minutesUnit: "minutes",
  maxDurationExisting:
    "Attente de son tour comprise. Au-delà, le message sort de la file ou le tour est arrêté, et le passage compte comme un échec.",
  maxDurationNew: "Au-delà, la conversation est arrêtée et le passage compte comme un échec.",
  conversation: "Conversation",
  newConversationOption: "Une nouvelle conversation à chaque passage",
  newConversationDescription: "Chaque passage ouvre sa conversation, dans le dossier de l’automatisation.",
  existingConversationOption: "Une conversation existante",
  existingConversationDescription:
    "Chaque passage y ajoute la consigne, marquée « Depuis l’automatisation ». Si l’agent y travaille, le message attend son tour.",
  targetConversation: "Conversation visée",
  choose: "Choisir…",
  loading: "Chargement…",
  notOnlyFolder: (title: string) => `${title} (mode : pas seulement son dossier)`,
  asksEachAction: (title: string) => `${title} (mode : toujours demander)`,
  targetDescription:
    "Une conversation existante : le passage prend son mode. « Toujours demander » ne convient pas, personne n’y répond. Changer de conversation remet l’automatisation à valider.",
  trigger: "Déclencheur",
  cronOption: "Planning",
  cronDescription: "À heures fixes, en heure locale.",
  webhookOption: "Appel HTTP local",
  webhookDescription: "Un service (webhook) ou un autre programme appelle son adresse locale, avec son secret.",
  scriptTriggerOption: "Script",
  scriptTriggerDescription: "Une page, une fonction ou un script de l’espace la lance par automations.trigger.",
  stateOption: "Un état change",
  stateDescription:
    "Quand une donnée d’un service change (un nouveau ticket, un CI qui passe au rouge). Active, elle garde cette donnée à jour, même sans page ouverte.",
  state: "État",
  noState: "Aucun module ne déclare d’état : un module de service en déclare (demandez-le à l’agent).",
  parameter: (name: string) => `Paramètre ${name}`,
  parameterDescription: "Vide : l’état sans ce paramètre.",
  cron: "Planning (cron)",
  cronHelp:
    "Minute, heure, jour, mois, jour de la semaine. 0 8 * * 1-5 : à 8 h du lundi au vendredi. */15 * * * * : tous les quarts d’heure.",
  enabledOnSave: "Active dès l’enregistrement",
  enabledDescription: "Sinon, elle attend en pause : vous l’activez depuis sa ligne.",
  // Étapes capacité et agent (A-21, A-22).
  stepCapabilityLabel: (capability: string) => `capacité ${capability}`,
  stepAgentLabel: (agent: string) => `agent ${agent}`,
  stepPageAgentLabel: (page: string) => `agent de la page ${page}`,
  validationStepAgent: (minutes: number, instruction: string) =>
    ` (${minutes} min au plus, consigne : « ${instruction} »)`,
  stepData: "Données de l’automatisation",
  stepKind: "Ce que lance l’étape",
  stepKindFunction: "Une fonction",
  stepKindCapability: "Une capacité d’Alfred",
  stepKindAgent: "Un agent",
  stepKindAgentLast: "Un agent se lance seulement à la dernière étape.",
  capability: "Capacité",
  capabilityDescription: "Un service d’Alfred, sans écrire de script.",
  capabilities: {
    "ai.decide": {
      label: "Décider oui ou non (ai.decide)",
      description:
        "Oui ou non sur un texte, en local. Rend answer (vrai ou faux) et probability : l’étape suivante teste « $prev.answer == true ».",
      example: `{\n  "text": "$prev.sujet",\n  "question": "Ce mail est-il important ?"\n}`,
    },
    "ai.oneShot": {
      label: "Demander au modèle (ai.oneShot)",
      description: "Une réponse du modèle des pages, conforme au schéma JSON donné : résumer, extraire, classer.",
      example: `{\n  "instruction": "Résume ce mail en une phrase.",\n  "context": "$prev",\n  "schema": { "type": "object", "properties": { "resume": { "type": "string" } } }\n}`,
    },
    "shell.notify": {
      label: "Notifier (shell.notify)",
      description: "Une notification d’Alfred, et du système quand Alfred est caché.",
      example: `{\n  "title": "Mail important",\n  "description": "$prev.sujet",\n  "tone": "info"\n}`,
    },
  },
  stepAgent: "Agent",
  stepAgentDescription:
    "Alfred, un de vos agents validés, ou l’agent d’une page. Personne ne regarde : mêmes limites qu’une action Agent.",
  stepPageAgentOption: (page: string) => `Agent de la page ${page}`,
  stepInstructionPlaceholder: "Lis ce mail et prépare une réponse en brouillon.",
  stepInstructionDescription:
    "L’agent reçoit aussi les données de l’étape. Il appelle les fonctions de l’espace et écrit dans son dossier, rien d’autre, et ne pose pas de question.",
  stepConversationDescription:
    "Une nouvelle conversation à chaque passage, ou une conversation existante de cet agent, dans son mode.",
  stepAgentData: "Données pour l’agent (JSON)",
  stepAgentDataDescription:
    'Elles partent en contexte. "$prev.mail" ou "$steps.1.items" est remplacé par la valeur lue. Vide : la sortie de l’étape précédente.',
  // Étape « Demander à l’utilisateur » (A-30).
  stepAskLabel: "question à l’utilisateur",
  stepKindAsk: "Une question à l’utilisateur",
  askQuestion: "Question",
  askQuestionPlaceholder: "Je crée le ticket Jira pour ce mail ?",
  askQuestionDescription:
    "Elle s’affiche dans la pastille, en 120 caractères au plus. « $prev.sujet » seul est remplacé par la valeur lue.",
  askChoices: "Choix, un par ligne",
  askChoicesDescription:
    "De 1 à 4 choix de 20 caractères au plus (2 avec un contenu à montrer). L’étape rend { answer, choice } : l’étape suivante teste « $prev.choice == 1 ».",
  askShowLabel: "Titre du contenu à montrer",
  askShowBody: "Contenu à montrer",
  askShowDescription:
    "Facultatif. « Montre-moi » l’ouvre en grand : un brouillon, un résumé. « $prev.brouillon » seul est remplacé par la valeur lue.",
  askMinutes: "Attente maximale",
  askMinutesDescription: "Sans réponse dans ce délai, le passage s’arrête et l’Historique le dit.",
  validationSupervised: (agent: string) => ` L’agent ${agent} est lancé sur exception ou pour la revue.`,
  validationAsk: (question: string) => ` (question : « ${question} »)`,
  // Agent responsable et supervision (A-27 à A-32).
  supervisionLegend: "Agent responsable",
  owner: "Responsable",
  ownerDescription:
    "Il reçoit le compte rendu de chaque passage, sans être lancé. L’automatisation apparaît dans son panneau. Par défaut : l’agent de l’étape agent, sinon Alfred.",
  agentsLoading: "Chargement des agents…",
  exceptions: (agent: string) => `Confier les exceptions à ${agent}`,
  exceptionsDescription:
    "Un échec, ou la condition ci-dessous, lance l’agent avec le compte rendu. Un passage normal ne lance rien.",
  exceptionIf: "Exception aussi si",
  exceptionIfPlaceholder: "$steps.1.confidence < 0.7",
  exceptionIfDescription: "Une comparaison lue après le passage : par exemple, une décision peu sûre.",
  review: "Revue par l’agent",
  reviewOptions: { never: "Jamais", daily: "Chaque jour", weekly: "Chaque semaine" },
  reviewDescription:
    "À 8 h 30 (le lundi pour chaque semaine), l’agent relit les comptes rendus. Il peut proposer une correction, qui attend votre accord.",
  notifyWhenActing: "Me prévenir quand elle agit",
  notifyWhenActingDescription: "Une notification à chaque passage qui va jusqu’au bout. Un échec prévient toujours.",
  supervision: {
    reportTitle: (name: string) => `Passage de « ${name} »`,
    resumeFailed: "Impossible de reprendre ce passage",
    resumeWith: (agent: string) => `Reprendre avec ${agent}`,
    resumeWithAgent: "Reprendre avec un agent",
    failedTitle: (name: string) => `« ${name} » a échoué`,
    actedTitle: (name: string) => `« ${name} » a agi`,
    open: "Ouvrir",
    proposal: (reason: string) => `Correction proposée : ${reason}`,
    applyProposal: "Appliquer la correction",
    declineProposal: "Refuser la correction",
    applyTitle: (name: string) => `Appliquer la correction de « ${name} » ?`,
    applyMessage: (reason: string, summary: string) =>
      `${reason} Nouvelle action : ${summary}. Elle sera validée et remplacera la version actuelle.`,
    proposalApplied: "Correction appliquée",
    proposalNotApplied: "Correction non appliquée",
    proposalNotDeclined: "Correction non refusée",
  },
};
