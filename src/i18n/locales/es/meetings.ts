/** Textos de las reuniones. */
export const meetings = {
  untitled: "Reunión",
  gone: "Esta reunión se ha eliminado.",
  micSilent: "Su micrófono no da sonido: lo que dice no se escribe",
  othersHeard: "A los demás se les sigue oyendo y escribiendo",
  live: "En directo",
  transcript: "Transcripción",
  summary: "Acta",
  notEnlarged: "La reunión no se muestra en grande",
  notAsked: "No se ha pedido el acta",
  recording: (title: string) => `Reunión: ${title}`,
  askSummary: (title: string) => `Escribe el acta de la reunión «${title}» y luego muéstrala.`,
};
