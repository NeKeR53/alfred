/** Beschriftungen der Meetings. */
export const meetings = {
  untitled: "Meeting",
  gone: "Dieses Meeting wurde gelöscht.",
  micSilent: "Ihr Mikrofon liefert keinen Ton: Was Sie sagen, wird nicht mitgeschrieben",
  othersHeard: "Die anderen sind weiterhin zu hören und werden mitgeschrieben",
  live: "Live",
  transcript: "Transkript",
  summary: "Protokoll",
  notEnlarged: "Das Meeting konnte nicht groß angezeigt werden",
  notAsked: "Das Protokoll wurde nicht angefordert",
  recording: (title: string) => `Meeting: ${title}`,
  askSummary: (title: string) => `Schreib das Protokoll des Meetings „${title}“ und zeig es dann.`,
};
