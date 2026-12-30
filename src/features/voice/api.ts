/** Contrat de `voice` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadSpeaksTab = () => import("./SpeaksTab");
export const loadListensTab = () => import("./ListensTab");
export const loadMeetingTab = () => import("./MeetingTab");
export { getVoiceSettings, hush, replaySaid, saveVoiceSettings, speakReply } from "./core";
export { DictationButton } from "./DictationButton";
export { useHeard } from "./heard";
export { isSpokenRequest, spokenContext } from "./spokenRequest";
export { useVoice } from "./store";
