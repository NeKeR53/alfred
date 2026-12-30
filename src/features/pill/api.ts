/** Contrat de `pill` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { type ActivitiesView, asView, NO_ACTIVITIES, stopActivity, stopTask } from "./activities";
export { bindBell, readInPill } from "./bell";
export { enlargeMeeting, forgetQuestion, openAnnounced, PILL_SHORTCUT_IDS, revealQuestion } from "./core";
export { LIVE_DEFAULTS, useLiveSettings } from "./liveSettings";
export {
  changedPillShortcuts,
  type PillKeys,
  pillShortcutOwner,
  usePillShortcutSection,
  usePillShortcuts,
} from "./shortcutSection";
export { WORKER_AGENT } from "./team";
export { pillViewStore, threadTarget, type WaitingQuestion } from "./waiting";
