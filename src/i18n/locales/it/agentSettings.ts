import type { agentSettings as reference } from "../fr/agentSettings";

/** Libellés de la rubrique `agentSettings` en italien. Mêmes clés et arguments que `../fr/agentSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const agentSettings: typeof reference = {
  autonomyLevels: {
    ask: {
      label: "Chiedere fuori dalle sue cartelle",
      description:
        "L’agente legge e scrive senza chiedere nella cartella dello spazio di lavoro e nella cartella di lavoro. Ti mostra una scheda di consenso per eseguire un comando, scrivere altrove o accedere alla rete. Le funzioni dei tuoi moduli, invii compresi, partono senza scheda.",
    },
    auto: {
      label: "Non chiedere mai",
      description: "L’agente non chiede mai: comandi, scritture e rete, ovunque gli sia permesso.",
    },
    strict: {
      label: "Chiedere sempre",
      description:
        "L’agente chiede il tuo consenso prima di ogni scrittura e di ogni comando, anche nello spazio di lavoro.",
    },
  },
  /** Une fenêtre sans aucun modèle coché. */
  keepOneModel: "Conserva almeno un modello",
  readsSecrets: "Può leggere i dati segreti",
  readsSecretsWith: (names: string) => `Può leggere i dati segreti: ${names}`,
  answers: "Per risponderti",
  titles: "Per dare un titolo",
  forModules: "Per i tuoi moduli",
  /** Ce qu’un agent fait sans demander. */
  rights: {
    title: "Un nuovo agente è",
    description: "Anche Alfred, e ogni agente che segue Alfred.",
    strict: "Chiede tutto",
    ask: "Libero nelle sue cartelle",
    auto: "Libero ovunque",
  },
  pause: "Riparte da zero, con la sua memoria, dopo una pausa di",
  hours: (count: number) => `${count} h`,
  editor: {
    missingCommand: "Inserisci il comando che avvia l’editor.",
    missingPlaceholder: (placeholder: string) => `Aggiungi ${placeholder} per passare la cartella all’editor.`,
    unclosedQuote: "Chiudi le virgolette del comando dell’editor.",
    title: "Editor di testo",
    description: "Apre la cartella di lavoro di una conversazione dalla barra della pagina Agente.",
    enable: "Attiva l’editor di testo",
    command: "Comando di avvio",
    commandDescription: (placeholder: string) =>
      `Inserisci ${placeholder} dove la cartella deve essere passata. Le virgolette servono se il percorso contiene spazi.`,
  },
  model: {
    notSecret: "Non è un modello segreto: contrassegnalo in Impostazioni › Modelli.",
    notInstalled: (label: string) => `${label} (non installato)`,
    default: "Modello predefinito",
    list: "Elenco dei modelli",
    label: "Modello",
    listUnavailable: (error: string) =>
      `Elenco dei modelli non disponibile: ${error} Verifica che l’harness sia installato e connesso.`,
  },
  effort: { label: "Ragionamento", default: "Ragionamento predefinito" },
  shownModels: {
    title: (provider: string) => `Modelli ${provider}`,
    description: (shown: number, total: number) =>
      `${shown} ${plural(shown, "mostrato", "mostrati")} su ${total}. Un modello nascosto resta utilizzabile se è già scelto.`,
    search: (provider: string) => `i modelli ${provider}`,
    defaultReasoning: "ragionamento predefinito",
    emptyTitle: "Nessun modello trovato",
    emptyDescription: "Modifica la ricerca.",
    showAll: "Mostra tutto",
    hideAll: "Nascondi tutto",
  },
  shownCount: (shown: number, total: number) =>
    `${shown} ${plural(shown, "modello mostrato", "modelli mostrati")} su ${total}`,
  chooseShownOf: (provider: string) => `Scegli i modelli mostrati di ${provider}`,
  harnesses: "Harness",
  checkAgain: "Verifica di nuovo gli harness",
  notSaved: "L’impostazione degli agenti non è stata salvata",
  sameAsConversations: "Come le conversazioni",
  archived: {
    resume: "Riprendi",
    title: "Conversazioni archiviate",
    actionFailed: "L’azione non è riuscita.",
    restored: "Conversazione ripristinata",
    restoredDescription: (title: string) => `${title} è di nuovo nella pagina Agente.`,
    deleteTitle: (title: string) => `Eliminare definitivamente «${title}»?`,
    deleteMessage:
      "Il suo registro e i suoi file di scambio vengono cancellati e non potranno essere ripristinati. Ciò che l’agente ha creato nello spazio di lavoro resta al suo posto.",
    deleteConfirm: "Elimina definitivamente",
    deleted: "Conversazione eliminata",
    deletedAll: "Conversazioni eliminate",
    deletedCount: (count: number) =>
      `${count} ${plural(count, "conversazione cancellata", "conversazioni cancellate")}.`,
    deleteAll: "Elimina tutto",
    deleteAllTitle: (count: number) => `Eliminare le ${count} conversazioni archiviate?`,
    deleteAllMessage:
      "I loro registri e i loro file di scambio vengono cancellati e non potranno essere ripristinati. Ciò che gli agenti hanno creato nello spazio di lavoro resta al suo posto.",
  },
};
