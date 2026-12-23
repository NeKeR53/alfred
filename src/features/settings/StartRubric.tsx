/**
 * Rubrique « Premiers pas », en tête des Réglages (parcours d’étapes de socle-ui, D-677) : les étapes qui font
 * qu’Alfred travaille pour vous, puis « Ce qui attend un geste ». Leur avancée se lit dans le menu
 * (`startProgress.ts`) ; quand tout est fait, l’entrée disparaît.
 *
 * Chaque étape se calcule depuis l’état d’Alfred ; aucune n’est supposée. Une étape dont l’état n’est pas encore connu
 * n’apparaît pas ; une lecture en échec reste à faire et le dit.
 *
 * Chemin de chargement :
 * - premier affichage : l’espace ouvert, les agents (dernière vérification gardée), et les dernières valeurs connues
 *   des modèles d’IA et des sauvegardes (`useLastKnown`, mêmes clés que leurs rubriques) ;
 * - arrière-plan : `ai.providers` et `backups.settings` en parallèle, une fois ; la fiche des modules et les comptes
 *   par le store des modules, s’il ne les a pas encore lus ;
 * - panne : l’étape concernée garde « à faire » et dit l’erreur ; les autres s’affichent.
 */
import { useEffect, useState } from "react";
import type { Setting, SettingStepState, SettingsSection } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { formatList } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { inTauri, invoke, pickFolder } from "../../lib/native";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useInstalledProviders } from "../agent/harness/installed";
import { PROVIDER_LABEL } from "../agent/harness/types";
import { type AiProviders, readProviders } from "../aiModels/api";
import { useModules } from "../modules/store";
import { openSettings } from "./open";
import { rememberStart } from "./startProgress";
import { todoRows } from "./TodoSettings";

interface BackupSettings {
  keep: number;
  copyDir?: string;
}

/** Une étape calculée : faite ou non, sa phrase et son bouton. */
interface Step {
  id: string;
  label: string;
  done: boolean;
  description: string;
  action: { label: string; onPress: () => unknown };
}

/** Dernier dossier d’un chemin : le nom que l’on reconnaît. */
function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** États des étapes : la première non faite est celle du moment, les suivantes restent à faire (D-677). */
export function stepStates(steps: readonly { done: boolean }[]): SettingStepState[] {
  const current = steps.findIndex((step) => !step.done);
  return steps.map((step, index) => (step.done ? "done" : index === current ? "current" : "todo"));
}

function aiDone(s: AlfredMessages["rubrics"]["start"], providers: AiProviders): string {
  const fallback = providers.default;
  if (fallback.effective === "local") return s.aiDoneLocal;
  const host = fallback.effective === "managed" ? (providers.service?.name ?? providers.service?.host) : fallback.host;
  return host ? s.aiDoneOnline(host) : s.aiDoneLocal;
}

export function useStartRubric(): SettingsSection[] {
  const t = useT();
  const s = t.rubrics.start;
  const snapshot = useShell((state) => state.snapshot);
  const installed = useInstalledProviders();
  const overview = useModules((state) => state.overview);
  const overviewFailure = useModules((state) => state.failures.overview);
  const accounts = useModules((state) => state.accounts);
  const accountsFailure = useModules((state) => state.failures.accounts);
  const [providers, setProviders] = useLastKnown<AiProviders | undefined>("ia/fournisseurs", undefined);
  const [backups, setBackups] = useLastKnown<BackupSettings | undefined>("sauvegardes/reglages", undefined);
  const [errors, setErrors] = useState<{ ai?: string; backups?: string }>({});
  const space = snapshot?.path;

  // Les lectures partent ensemble ; chacune remplit son étape dès qu’elle répond.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `space` relit l’état quand l’espace change.
  useEffect(() => {
    if (!space) return;
    let live = true;
    readProviders().then(
      (next) => {
        if (!live) return;
        setProviders(next);
        setErrors((current) => ({ ...current, ai: undefined }));
      },
      (failure) => {
        if (live) setErrors((current) => ({ ...current, ai: errorMessage(failure) }));
      },
    );
    invoke<BackupSettings>("backups.settings").then(
      (next) => {
        if (!live) return;
        setBackups(next);
        setErrors((current) => ({ ...current, backups: undefined }));
      },
      (failure) => {
        if (live) setErrors((current) => ({ ...current, backups: errorMessage(failure) }));
      },
    );
    const modules = useModules.getState();
    if (!modules.overview || !modules.accounts) void modules.reload();
    return () => {
      live = false;
    };
  }, [space]);

  const chooseCopyDir = async () => {
    if (!inTauri) return openSettings("sauvegardes");
    const dir = await pickFolder(t.backups.copyDirPick);
    if (!dir) return;
    try {
      setBackups(await invoke<BackupSettings>("backups.setSettings", { copyDir: dir }));
    } catch (failure) {
      notify({ title: t.backups.notChanged, description: errorMessage(failure), tone: "error" });
    }
  };

  const steps: Step[] = [
    {
      id: "space",
      label: s.space,
      done: Boolean(snapshot),
      description: snapshot ? s.spaceDone(snapshot.name) : s.spaceTodo,
      action: { label: s.spaceAction, onPress: () => openSettings("espaces") },
    },
  ];
  if (installed !== null)
    steps.push({
      id: "agent",
      label: s.agent,
      done: installed.length > 0,
      description:
        installed.length > 0
          ? s.agentDone(formatList(installed.map((id) => PROVIDER_LABEL[id])), installed.length)
          : s.agentTodo,
      action: { label: s.agentAction, onPress: () => openSettings("modeles") },
    });
  // Un réglage par défaut lu : l’utilisateur a choisi où tourne l’IA s’il n’est plus « automatique ».
  const fallback = providers?.default;
  if (fallback || errors.ai) {
    const chosen = Boolean(providers && fallback && fallback.mode !== "auto");
    steps.push({
      id: "ai",
      label: s.ai,
      done: chosen,
      description:
        providers && chosen ? aiDone(s, providers) : errors.ai && !fallback ? s.unreadable(errors.ai) : s.aiTodo,
      action: { label: s.aiAction, onPress: () => openSettings("modeles:autres") },
    });
  }
  if (snapshot) {
    const count = snapshot.modules.length;
    steps.push({
      id: "module",
      label: s.module,
      done: count > 0,
      description: count > 0 ? s.moduleDone(count) : s.moduleTodo,
      action: { label: s.moduleAction, onPress: () => openSettings("modules:decouvrir") },
    });
  }
  const clients = accounts?.clients.clients;
  if ((clients && clients.length > 0) || (accountsFailure && !accounts)) {
    const left = (clients ?? []).filter((client) => client.status !== "ready").length;
    steps.push({
      id: "accounts",
      label: s.accounts,
      done: Boolean(clients) && left === 0,
      description:
        !clients && accountsFailure
          ? s.unreadable(accountsFailure)
          : left === 0
            ? s.accountsDone
            : s.accountsTodo(left),
      action: { label: s.accountsAction, onPress: () => openSettings("comptes") },
    });
  }
  if (backups || errors.backups)
    steps.push({
      id: "backups",
      label: s.backups,
      done: Boolean(backups?.copyDir),
      description: backups?.copyDir
        ? s.backupsDone(folderName(backups.copyDir))
        : errors.backups && !backups
          ? s.unreadable(errors.backups)
          : s.backupsTodo,
      action: { label: s.backupsAction, onPress: chooseCopyDir },
    });

  const states = stepStates(steps);
  const stepRows: Setting[] = steps.map((step, index) => ({
    id: step.id,
    type: "step",
    label: step.label,
    description: step.description,
    state: states[index] ?? "todo",
    action: { id: step.id, label: step.action.label, onPress: step.action.onPress },
  }));

  // Rien n’attend : pas de section vide sous les étapes (AP-105). Une lecture en échec se dit.
  const rows = overview ? todoRows(overview, t.settings.todo) : [];
  const failure = overview ? undefined : overviewFailure;
  const waiting: SettingsSection[] =
    rows.length || failure
      ? [{ id: "waiting", title: s.waiting, emptyMessage: `${s.readFailed} : ${failure}`, settings: rows }]
      : [];

  // Une lecture sans réponse cache son étape ; la progression attend toutes les réponses, sinon « 3 sur 3 » se
  // lirait comme fini alors que des étapes manquent encore.
  const settled =
    installed !== null &&
    (providers !== undefined || errors.ai !== undefined) &&
    (backups !== undefined || errors.backups !== undefined) &&
    (accounts !== undefined || accountsFailure !== undefined);

  const done = steps.filter((step) => step.done).length;
  const total = steps.length;
  useEffect(() => {
    if (settled && space) rememberStart({ space, done, total });
  }, [settled, space, done, total]);

  return [{ id: "steps", settings: stepRows }, ...waiting];
}
