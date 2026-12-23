/** Meeting labels. */
export const meetings = {
  untitled: "Meeting",
  gone: "This meeting has been deleted.",
  micSilent: "Your microphone gives no sound: what you say is not written down",
  othersHeard: "The others are still heard and written down",
  live: "Live",
  transcript: "Transcript",
  summary: "Summary",
  notEnlarged: "The meeting could not be shown full size",
  notAsked: "The summary was not requested",
  recording: (title: string) => `Meeting: ${title}`,
  askSummary: (title: string) => `Write the summary of the meeting “${title}”, then show it.`,
};
