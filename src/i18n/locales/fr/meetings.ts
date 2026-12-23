/** Libellés des réunions, en français : la référence des autres langues (`../<langue>/meetings.ts`). */
export const meetings = {
  untitled: "Réunion",
  gone: "Cette réunion a été supprimée.",
  micSilent: "Votre micro ne donne aucun son : ce que vous dites ne s’écrit pas",
  othersHeard: "Les autres s’entendent et s’écrivent toujours",
  live: "En direct",
  transcript: "Transcription",
  summary: "Compte rendu",
  notEnlarged: "La réunion ne s’affiche pas en grand",
  notAsked: "Le compte rendu n’a pas été demandé",
  recording: (title: string) => `Réunion : ${title}`,
  askSummary: (title: string) => `Écris le compte rendu de la réunion « ${title} », puis montre-le.`,
};
