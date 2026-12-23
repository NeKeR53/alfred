/** Testi delle riunioni. */
export const meetings = {
  untitled: "Riunione",
  gone: "Questa riunione è stata eliminata.",
  micSilent: "Il suo microfono non dà alcun suono: ciò che dice non viene scritto",
  othersHeard: "Gli altri si sentono e vengono sempre scritti",
  live: "In diretta",
  transcript: "Trascrizione",
  summary: "Resoconto",
  notEnlarged: "La riunione non si apre a schermo intero",
  notAsked: "Il resoconto non è stato richiesto",
  recording: (title: string) => `Riunione: ${title}`,
  askSummary: (title: string) => `Scrivi il resoconto della riunione «${title}», poi mostralo.`,
};
