/** Libellés de la rubrique `automations`, en français : la référence des autres langues (`../<langue>/automations.ts`). */
export const automations = {
  // Déclencheur et action, en clair (`api.ts`).
  triggerCron: (cron: string) => `Planning ${cron}`,
  triggerDaily: (time: string) => `Chaque jour à ${time}`,
  triggerDays: (days: string, time: string) => `${days} à ${time}`,
  triggerWebhook: "Appel HTTP local",
  triggerScript: "Script",
  triggerContinuous: "En continu",
  /** « 14:02 », ou le jour et l’heure. */
  listeningSince: (at: string) => `À l’écoute depuis ${at}`,
  triggerState: (state: string, params: string) => `Quand ${state} change${params ? ` (${params})` : ""}`,
  // Une fois (A-37) et selon l’agenda (A-38), en clair (`timed.ts`).
  timed: {
    once: (at: string) => `Une fois, ${at}`,
    onChange: "Quand un rendez-vous change",
    rule: (minutes: number, offset: string, end: boolean, meeting: boolean, one: boolean) => {
      const what = one
        ? meeting
          ? "la réunion"
          : "le rendez-vous"
        : meeting
          ? "chaque réunion"
          : "chaque rendez-vous";
      if (minutes === 0) return end ? `À la fin de ${what}` : `Au début de ${what}`;
      if (minutes < 0) return `${offset} avant ${end ? "la fin de " : ""}${what}`;
      return `${offset} après ${end ? "la fin de" : "le début de"} ${what}`;
    },
    next: (at: string, side: "before" | "after" | "at", title: string) =>
      `Prochaine : ${at}, ${side === "before" ? "avant " : side === "after" ? "après " : ""}« ${title} »`,
    finished: {
      ok: (at: string) => `Faite le ${at}`,
      error: (at: string) => `En échec le ${at}`,
      stopped: (at: string) => `Arrêtée le ${at}`,
      dropped: (at: string) => `Abandonnée le ${at}`,
      cancelled: (at: string) => `Rendez-vous annulé, le ${at}`,
      running: (at: string) => `Partie le ${at}`,
    },
    done: "Faite",
    group: "Faites",
    upcoming: "Rappels et agenda",
    onceOption: "Une seule fois",
    onceDescription: "À une date et une heure précises.",
    calendarOption: "Selon l’agenda",
    calendarDescription: "Avant ou après un rendez-vous, ou quand il change.",
    onceAt: "Date et heure",
    source: "Source d’agenda",
    sourceDescription: "Le script d’un agent qui lit les rendez-vous. Demandez-le à l’agent qui gère l’agenda.",
    noSource: "Aucun script d’agent. Demandez à l’agent qui gère l’agenda d’en écrire un.",
    on: "Elle part",
    onTime: "Avant ou après un rendez-vous",
    minutes: "Minutes",
    side: "Avant ou après",
    before: "Avant",
    after: "Après",
    anchor: "Par rapport à",
    start: "Le début",
    end: "La fin",
    title: "Titre contenant",
    withGuests: "Avec invités seulement",
    allDay: "Journées entières aussi",
  },
  actionFunction: (name: string) => `fonction ${name}`,
  actionSteps: (count: number, functions: string) => `${count} étapes : ${functions}`,
  actionScript: (name: string) => `script ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `agent de la page ${page}${existing ? " dans une conversation existante" : ""}, ${minutes} min au plus`,
  notSecretModel: (model: string) => `${model} n’est pas un modèle secret.`,
  pageDocument: "Document de la page",
  pageDocumentText: (title: string, id: string) =>
    `Cette conversation porte sur le document « ${title} » de la page (identifiant : ${id}).`,
  actionAgent: (existing: boolean, minutes: number) =>
    `agent${existing ? " dans une conversation existante" : ""}, ${minutes} min au plus`,

  // Modèle unique (`model.ts`).
  functionMissingRuns: "Fonction introuvable : les exécutions échoueront.",
  onEachCall: "À chaque appel de son adresse",
  functionMissingCalls: "Fonction introuvable : les appels échoueront.",
  lastCallFailed: "Le dernier appel a échoué : voir l’historique.",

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
    "Des fonctions et des capacités d’Alfred. Un agent ne part que si un script le demande par « launch ».",
  scriptOption: "Script",
  scriptDescription: "Une fonction qui enchaîne les autres avec sa propre logique (Python ou TypeScript).",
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
  convertDraft: (name: string, id: string) =>
    `L’automatisation « ${name} » (id : ${id}) lance un agent directement. Convertis-la en script, sans changer son id.`,
  askAlfred: "Demander à Alfred",
  alfredNotOpened: "Alfred ne s’est pas ouvert",
  minutesUnit: "minutes",
  maxDurationExisting:
    "Attente de son tour comprise. Au-delà, le message sort de la file ou le tour est arrêté, et le passage compte comme un échec.",
  maxDurationNew: "Au-delà, la conversation est arrêtée et le passage compte comme un échec.",
  newConversationOption: "Une nouvelle conversation à chaque passage",
  existingConversationOption: "Une conversation existante",
  choose: "Choisir…",
  loading: "Chargement…",
  targetDescription:
    "Une conversation existante : le passage prend son mode. « Toujours demander » ne convient pas, personne n’y répond.",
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
  continuousOption: "En continu",
  continuousDescription:
    "Tant qu’Alfred est ouvert, elle repart dès qu’elle finit. Pour écouter un service qui garde la connexion ouverte.",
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
  stepData: "Données de l’automatisation",
  stepKind: "Ce que lance l’étape",
  stepKindFunction: "Une fonction",
  stepKindCapability: "Une capacité d’Alfred",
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
  stepAgentDescription:
    "Alfred, un de vos agents, ou l’agent d’une page. Personne ne regarde : mêmes limites qu’une action Agent.",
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
  // Agent responsable et supervision (A-27 à A-32).
  supervisionLegend: "Agent responsable",
  owner: "Responsable",
  ownerDescription:
    "Il relance et corrige cette automatisation. Par défaut : l’agent de la source d’agenda ou l’auteur de son script, sinon Alfred.",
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
    "À 8 h 30 (le lundi pour chaque semaine), l’agent relit les comptes rendus. Il peut appliquer une correction ; la version d’avant reste au Journal.",
  notifyWhenActing: "Me prévenir quand elle agit",
  notifyWhenActingDescription: "Une notification à chaque passage qui va jusqu’au bout. Un échec prévient toujours.",
  supervision: {
    stoppedTitle: (n: number) => (n === 1 ? "1 automatisation arrêtée" : `${n} automatisations arrêtées`),
    stoppedDescription: (names: string, n: number) =>
      n === 1
        ? `Elle lançait un agent directement : ${names}. Rien n’est effacé. Alfred peut la convertir en script.`
        : `Elles lançaient un agent directement : ${names}. Rien n’est effacé. Alfred peut les convertir en scripts.`,
    handToAlfred: "Confier à Alfred",
    handDraft: (names: string) =>
      `Ces automatisations lancent un agent directement : ${names}. Convertis-les en scripts, sans changer leurs id.`,
    reportTitle: (name: string) => `Passage de « ${name} »`,
    resumeFailed: "Impossible de reprendre ce passage",
    resumeWith: (agent: string) => `Reprendre avec ${agent}`,
    resumeWithAgent: "Reprendre avec un agent",
    failedTitle: (name: string) => `« ${name} » a échoué`,
    actedTitle: (name: string) => `« ${name} » a agi`,
    recoveredTitle: (name: string) => `« ${name} » a repris`,
    stuckTitle: (name: string, since: string) => `« ${name} » n’a pas été fait depuis ${since}`,
    open: "Ouvrir",
  },
};
