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
      entry("socle-theme", appearance.createTheme),
      entry("socle-theme", appearance.importTheme),
    ],
    menu: [
      entry("menu/sections", t.navigationSettings.shownTitle, keywords.menu),
      entry("menu/hidden", t.navigationSettings.hiddenTitle),
    ],
    voix: [
      ...inTab("parle", [
        entry("speaker", voice.name, [voice.voices.own.label, voice.voices.computer.label]),
        entry("voix/aloud", voice.aloud),
        entry("read-replies", `${voice.aloud} ${voice.spoken}`),
        entry("read-pill-typed", `${voice.aloud} ${voice.typed}`),
        entry("read-notifications", `${voice.aloud} ${voice.news}`),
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
      entry("autonomy", agents.autonomyDefault, keywords.agents),
      entry("session-hours", agents.sessions.after, [agents.sessions.title]),
      entry("agents/archived", agents.archived.title),
    ],
    modeles: [
      ...inTab("repondre", [
        ...Object.entries(PROVIDER_LABEL).map(([id, label]) => entry(`harness-${id}`, label)),
        entry("conversations", agents.conversations, [agents.defaults]),
        entry("titling", agents.titling),
        entry("page-model", agents.pageModel),
        entry("modeles/secret", aiModels.secret.title),
      ]),
      ...inTab("autres", [
        entry("modeles/default", aiModels.defaultTitle),
        ...Object.entries(aiModels.features).map(([id, label]) => entry(`feature-${id}`, label)),
        entry("space", aiModels.downloads.space, [aiModels.free.title]),
        entry("source", aiModels.downloads.source, ["Hugging Face", "Artifactory"]),
        entry("modeles/modules", aiModels.modulesTitle),
      ]),
    ],
    memoire: [
      entry("enabled", memory.enabled),
      entry("paused", memory.paused),
      entry("folder", memory.folder),
      entry("rawDays", memory.rawDays),
      entry("status", memory.consolidateNow),
      entry("memoire/memory-sources", memory.sourcesTitle),
      entry("memoire/memory-sources", memory.forgetAction),
      entry("model", memory.model),
    ],
    autos: [
      entry("autos/attention", t.settings.activity.attention),
      entry("autos/automatic", t.settings.activity.automatic),
    ],
    modules: [
      ...inTab("installes", [entry("export", rubrics.transfer.export), entry("import", rubrics.transfer.import)]),
      ...inTab("decouvrir", [
        entry("modules/discover", rubrics.modules.discover),
        entry("modules/market-modules", t.modules.marketplaces.modulesTitle),
        entry("modules/market-skills", t.modules.marketplaces.skillsTitle),
      ]),
    ],
    acces: [entry("acces/grants", access.grantsTitle), entry("acces/folders", access.foldersTitle)],
    sauvegardes: [entry("sauvegardes/backups", backups.now), entry("keep", backups.keep), entry("copy", backups.copy)],
    espaces: [
      entry("espaces/spaces", t.space.create),
      entry("espaces/spaces", t.space.openOther),
      entry("close", t.space.close),
      entry("welcome", rubrics.spaces.welcome),
    ],
    systeme: [
      entry("keepOnClose", rubrics.background.keepOnClose),
      entry("launchAtLogin", rubrics.background.launchAtLogin),
      entry("systeme/profile", rubrics.labels.profile),
    ],
    atelier: [
      entry("atelier/text-editor", agents.editor.title),
      entry("monitor", rubrics.diagnostic.monitor),
      entry("atelier/history", t.space.historyTitle),
    ],
  };
}
