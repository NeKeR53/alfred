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
  sessions: {
    title: "Sessioni degli agenti",
    description:
      "Ogni agente tiene un solo filo con te. Dietro questo filo, riparte da una sessione nuova quando l’ultimo scambio è vecchio, con i suoi riassunti e la sua memoria.",
    after: "Nuova sessione dopo",
    afterDescription: "Tempo senza scambi oltre il quale l’agente non riprende la vecchia sessione.",
    hours: (count: number) => `${count} h`,
    byDefault: (label: string) => `${label} (predefinito)`,
  },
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
  harness: {
    checking: "Verifica…",
    unknown: "Stato sconosciuto",
    checkFailed: (label: string, error: string) => `Non è stato possibile verificare lo stato di ${label}: ${error}`,
    notInstalled: "Non installato",
    notInstalledDescription: (label: string) =>
      `Non trovato su questo computer. Installa ${label}, poi accedi da un terminale; Alfred lo rileva alla prossima verifica.`,
    notLoggedIn: "Non connesso",
    notLoggedInDescription: (label: string) => `Accedi a ${label} in un terminale perché Alfred possa usarlo.`,
    loggedIn: "Connesso",
    installed: "Installato",
  },
  model: {
    notSecret: "Non è un modello segreto: contrassegnalo in Impostazioni → Modelli di IA.",
    notInstalled: (label: string) => `${label} (non installato)`,
    default: "Modello predefinito",
    list: "Elenco dei modelli",
    label: "Modello",
    chooseShown: "Scegli i modelli mostrati…",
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
  harnessesDescription:
    "I programmi che fanno funzionare i tuoi agenti: Claude Code, Codex, OpenCode. Installazione e accesso si fanno in un terminale.",
  checkAgain: "Verifica di nuovo gli harness",
  noAgentTitle: "Nessun harness installato",
  noAgentDescription:
    "Installa Claude Code, Codex o OpenCode su questo computer, poi accedi da un terminale. Verifica di nuovo: l’harness comparirà qui e nel menu.",
  notSaved: "L’impostazione degli agenti non è stata salvata",
  defaults: "Predefiniti",
  defaultsDescription: "Il modello e il ragionamento di partenza. Ogni conversazione può cambiarli.",
  conversations: "Conversazioni",
  conversationsDescription: "L’harness e il modello che rispondono quando apri una conversazione.",
  titling: "Titolo delle conversazioni",
  titlingDescription: "Il modello che dà un titolo a ogni conversazione.",
  pageModel: "Pagine e funzioni",
  pageModelDescription: "Per riassumere, classificare o redigere dalle tue pagine e dalle tue funzioni.",
  sameAsConversations: "Come le conversazioni",
  autonomy: "Autonomia",
  autonomyDefault: "Autonomia predefinita",
  autonomyDescription: "Ciò che l’agente può fare senza chiederti. Ogni conversazione può cambiarla.",
  archived: {
    title: "Conversazioni archiviate",
    titleWithCount: (count: number) => `Conversazioni archiviate · ${count}`,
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
    description: "Nascoste dalla pagina Agente, senza cancellare nulla. Ripristinarle le rimette nell’elenco.",
    deleteAll: "Elimina tutto",
    deleteAllTitle: (count: number) => `Eliminare le ${count} conversazioni archiviate?`,
    deleteAllMessage:
      "I loro registri e i loro file di scambio vengono cancellati e non potranno essere ripristinati. Ciò che gli agenti hanno creato nello spazio di lavoro resta al suo posto.",
    empty: "Nessuna conversazione archiviata. Archivia una conversazione dalla pagina Agente.",
    subtitle: (provider: string, date: string) => `${provider} · archiviata il ${date}`,
    unarchive: (title: string) => `Ripristina ${title}`,
    deleteOne: (title: string) => `Elimina definitivamente ${title}`,
  },
};
