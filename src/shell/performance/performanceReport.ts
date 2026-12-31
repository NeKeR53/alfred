import { messages } from "../../i18n";
import { inTauri, pickSaveFile } from "../../lib/native";
import { settingsCore } from "../core/settings";
import type { MonitorSnapshot } from "./performanceMonitor";
import { graphicsRenderer, type RenderingAudit } from "./renderingAudit";

/** Poste et build, pour comparer deux rapports (Mac et Windows, debug et release). */
function performanceEnvironment(version: string) {
  const nav = navigator as Navigator & { deviceMemory?: number };
  return {
    version,
    mode: import.meta.env.MODE,
    reactProfiling: import.meta.env.VITE_REACT_PROFILING === "1" || import.meta.env.DEV,
    desktop: inTauri,
    userAgent: nav.userAgent,
    platform: nav.platform,
    processors: nav.hardwareConcurrency,
    memoryGb: nav.deviceMemory,
    scale: window.devicePixelRatio,
    gpu: graphicsRenderer(),
    window: { width: window.innerWidth, height: window.innerHeight },
    screen: { width: window.screen.width, height: window.screen.height },
  };
}

const round = (value: number) => Math.round(value * 10) / 10;

/**
 * Rapport exportable : l’environnement, les relevés et les événements tels que les montre la page, les temps arrondis
 * au dixième de ms et rapportés au début de la mesure.
 */
export function buildPerformanceReport(snapshot: MonitorSnapshot, version: string, audit?: RenderingAudit) {
  const at = (t: number) => round(t - snapshot.startedAt);
  return {
    format: "alfred-performance/1",
    createdAt: new Date().toISOString(),
    environment: performanceEnvironment(version),
    capabilities: snapshot.capabilities,
    durationS: round((performance.now() - snapshot.startedAt) / 1000),
    samples: snapshot.samples.map((sample) => ({
      ...sample,
      t: at(sample.t),
      renderMs: round(sample.renderMs),
      blockedMs: round(sample.blockedMs),
    })),
    events: snapshot.events.map((event) => ({ ...event, t: at(event.t), durationMs: round(event.durationMs) })),
    slowCommits: snapshot.commits.map((commit) => ({
      ...commit,
      t: at(commit.t),
      durationMs: round(commit.durationMs),
      top: commit.top.map((item) => ({ ...item, selfMs: round(item.selfMs) })),
    })),
    longFrames: snapshot.frames.map((frame) => ({
      ...frame,
      t: at(frame.t),
      durationMs: round(frame.durationMs),
      blockingMs: round(frame.blockingMs),
      styleLayoutMs: round(frame.styleLayoutMs),
      forcedLayoutMs: round(frame.forcedLayoutMs),
      scripts: frame.scripts.map((script) => ({ ...script, durationMs: round(script.durationMs) })),
    })),
    slowInteractions: snapshot.interactions.map((interaction) => ({
      ...interaction,
      t: at(interaction.t),
      durationMs: round(interaction.durationMs),
      inputDelayMs: round(interaction.inputDelayMs),
      processingMs: round(interaction.processingMs),
      presentationMs: round(interaction.presentationMs),
    })),
    components: [...snapshot.components]
      .sort((a, b) => b.selfMs - a.selfMs || b.renders - a.renders)
      .map((stats) => ({ ...stats, selfMs: round(stats.selfMs), maxSelfMs: round(stats.maxSelfMs) })),
    listeners: { total: snapshot.listenerTotal, byType: snapshot.listenerTypes },
    failures: snapshot.failures.map((failure) => ({ ...failure, t: at(failure.t) })),
    rendering: audit,
  };
}

/** Enregistre le rapport à l’emplacement choisi ; faux si l’enregistrement est annulé. */
export async function savePerformanceReport(contents: string, filename: string): Promise<boolean> {
  if (!inTauri) {
    // Navigateur de test : un lien de téléchargement en adresse data, sans objet à libérer ensuite.
    const link = document.createElement("a");
    link.href = `data:application/json;charset=utf-8,${encodeURIComponent(contents)}`;
    link.download = filename;
    link.hidden = true;
    document.body.append(link);
    link.click();
    link.remove();
    return true;
  }
  const path = await pickSaveFile(messages().performance.saveReport, filename);
  if (!path) return false;
  const bytes = new TextEncoder().encode(contents);
  let binary = "";
  for (let index = 0; index < bytes.length; index += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(index, index + 0x8000));
  await settingsCore.filesSaveCopy({ destination: path, base64: btoa(binary) });
  return true;
}
