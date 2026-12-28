/**
 * Réglages que la recherche trouve sans ouvrir leur rubrique (socle-ui, D-826) : une liste fixe, faite des libellés
 * mêmes des réglages, dans la langue de l’interface. Elle ne lance aucune commande et ne monte aucune rubrique.
 *
 * `id` est celui de la ligne, ou `<rubrique>/<section>` pour une section entière. `tests/settingsSearch.test.tsx` ouvre
 * chaque rubrique et vérifie que chaque réglage promis y est.
 */
import type { SettingsSearchEntry } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { SHORTCUT_IDS } from "../../shell/shortcuts";
import { PROVIDER_LABEL } from "../agent/harness/types";
import { PILL_SHORTCUT_IDS } from "../pill/api";

const entry = (id: string, label: string, keywords?: string[]): SettingsSearchEntry => ({
  id,
  label,
  ...(keywords ? { keywords } : {}),
});
const inTab = (tab: string, entries: SettingsSearchEntry[]) => entries.map((one) => ({ ...one, tab }));

export function settingsEntries(t: AlfredMessages): Record<string, SettingsSearchEntry[]> {
  const { appearance, voice, memory, backups, rubrics, access, aiModels } = t;
  const agents = t.agentSettings;
  const { keywords } = t.settings;
  const live = t.pill.settings;
  return {
    apparence: [
      entry("language", appearance.language),
      entry("theme", appearance.mode),
      entry("socle-theme", appearance.theme),
      entry("density", appearance.density),
      entry("apparence/accent", appearance.accent),
      entry("text-scale", appearance.textScale),
      entry("agents-near-clock", appearance.agentsLayout, [appearance.agentsLine, appearance.agentsArc]),
      entry("keep-notifications", appearance.keepNotifications),
      entry("socle-theme", appearance.createTheme),
      entry("socle-theme", appearance.importTheme),
    ],
    menu: [
      entry("menu/sections", t.navigationSettings.shownTitle, keywords.menu),
      entry("menu/hidden", t.navigationSettings.hiddenTitle),
    ],
    voix: [
      ...inTab("parle", [
        entry("voice-alfred", voice.library.title, [voice.library.addVoice, voice.voices.computer.label]),
        entry("voix/aloud", voice.aloud),
        entry("read-replies", `${voice.aloud} ${voice.spoken}`),
        entry("read-pill-typed", `${voice.aloud} ${voice.typed}`),
      ]),
      ...inTab("vous", [
        entry("allow", voice.dictation),
        entry("allow", voice.spokenLanguage),
        entry("transcription", aiModels.works.transcription.label),
        entry("voix/pause", voice.sends),
        entry("voix/talk", live.live),
        entry("liveBargeIn", live.liveBargeIn),
        entry("liveIdle", live.liveIdle),
      ]),
      ...inTab("reunion", [
        entry("voix/chain", voice.meetingMic.hears),
        entry("voix/chain", voice.meetingMic.send, [voice.meetingMic.device]),
      ]),
    ],
    raccourcis: [
      ...PILL_SHORTCUT_IDS.map((id) => entry(`pill-${id}`, t.pill.shortcuts.actions[id])),
      ...SHORTCUT_IDS.map((id) => entry(id, t.shortcuts.actions[id])),
      ...Object.entries(t.shortcuts.fixed).map(([id, label]) => entry(`fixed-${id}`, label)),
    ],
    agents: [
      entry("agents/roster", t.roster.settings.title),
      entry("autonomy", agents.rights.title, keywords.agents),
      entry("session-hours", agents.pause),
      entry("agents/archived", agents.archived.title),
    ],
    modeles: [
      ...inTab("repondre", [
        ...Object.values(PROVIDER_LABEL).map((label) => entry("modeles/harnesses", label)),
        entry("modeles/harnesses", agents.readsSecrets),
        entry("conversations", agents.answers, [agents.effort.label]),
        entry("titling", agents.titles),
        entry("page-model", agents.forModules),
        entry("modeles/secret", aiModels.secret.title),
      ]),
      ...inTab("autres", [
        ...Object.entries(aiModels.works).map(([id, { label, description }]) =>
          entry(`work-${id}`, label, [description]),
        ),
        entry("source", aiModels.source.from, ["Hugging Face", "Artifactory"]),
      ]),
    ],
    memoire: [
      entry("memoire/keep", memory.rawKept, [memory.recentKept]),
      entry("noted", memory.notedFrom),
      entry("memoire/facts", memory.facts.title),
      entry("tidy", memory.consolidateNow),
      entry("folder", memory.showFolder),
      entry("model", memory.model),
      entry("forget", memory.forgetTitle),
      entry("place", memory.folder, [memory.defaultFolder]),
    ],
    autos: [
      entry("autos/jobs", t.settings.activity.name),
      entry("autos/jobs", t.settings.activity.pause),
      entry("autos/jobs", t.settings.activity.stop),
    ],
    modules: [
      ...inTab("installes", [entry("modules/installed", rubrics.modules.installed)]),
      ...inTab("decouvrir", [entry("modules/sources", rubrics.sources.add, [t.modules.marketplaces.modulesTitle])]),
    ],
    skills: [
      ...inTab("espace", [entry("skills/space", rubrics.tabs.skillsHere)]),
      ...inTab("poste", [entry("skills/computer", rubrics.skills.importFolder)]),
      ...inTab("decouvrir", [entry("skills/sources", rubrics.sources.add, [t.modules.marketplaces.skillsTitle])]),
    ],
    comptes: [entry("comptes/accounts", t.modules.accounts.addKey)],
    acces: [entry("acces/access", access.grantsTitle), entry("acces/access", access.foldersTitle)],
    sauvegardes: [
      entry("sauvegardes/backups", backups.now),
      entry("keep", rubrics.backups.keep),
      entry("sauvegardes/copy", rubrics.backups.addDisk),
    ],
    espaces: [
      entry("espaces/spaces", rubrics.spaces.create),
      entry("espaces/spaces", rubrics.spaces.openFolder),
      entry("espaces/spaces", rubrics.spaces.yours),
    ],
    systeme: [
      entry("keepOnClose", rubrics.background.whenClosed),
      entry("launchAtLogin", rubrics.background.whenStarting),
      entry("profile", t.settings.profile.title, [t.settings.profile.creator]),
      entry("systeme/welcome", rubrics.background.welcome),
    ],
    atelier: [
      entry("editor", agents.editor.title),
      entry("atelier/history", rubrics.workshop.changes, [t.space.historyTitle]),
      entry("atelier/text-editor", rubrics.diagnostic.monitor),
      entry("atelier/text-editor", rubrics.diagnostic.copy),
    ],
  };
}
