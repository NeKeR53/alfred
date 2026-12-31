/** Contrat de `pill` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { type ActivitiesView, asView, NO_ACTIVITIES, stopActivity, stopTask } from "./activities";
export { openAnnounced } from "./announced";
export { bindBell, readInPill } from "./bell";
export { enlargeMeeting, forgetQuestion, PILL_SHORTCUT_IDS, revealQuestion } from "./core";
export {
  changedPillShortcuts,
  type PillKeys,
  pillShortcutOwner,
  usePillShortcutSection,
  usePillShortcuts,
} from "./shortcutSection";
export { WORKER_AGENT } from "./team";
export { pillViewStore, threadTarget, type WaitingQuestion } from "./waiting";
