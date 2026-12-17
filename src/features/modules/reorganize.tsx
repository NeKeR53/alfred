/**
 * Fusionner deux modules locaux, ou scinder un module en déplaçant des pages choisies vers un nouveau module. Le
 * backend vérifie que l’opération est sûre (identifiants en double, webhooks, tables partagées…) et, sinon, la
 * refuse en disant pourquoi ; chaque opération est un commit de l’espace, annulable par l’historique.
 */

import { useEffect, useState } from "react";
import { Alert, Button, Checkbox, CheckboxGroup, Modal, ProgressBar, Select, TextInput } from "socle-ui";
import { useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { ModuleSummary, ResolvedPage, Snapshot } from "../../lib/types";
import { Bullets, Facts } from "./lists";

const closeOn = (onClose: () => void) => (open: boolean) => {
  if (!open) onClose();
};

export interface SplitPlan {
  pages: string[];
  functions: string[];
  sharedFunctions: string[];
  sections: string[];
  tables: string[];
  problems: string[];
}

const reorganizeApi = {
  merge: (source: string, target: string) =>
    invoke<{ module: string; commit: string | null }>("modules.merge", { source, target }),
  splitPlan: (module: string, pages: string[]) => invoke<SplitPlan>("modules.splitPlan", { module, pages }),
  split: (module: string, pages: string[], name: string) =>
    invoke<{ module: string; commit: string | null }>("modules.split", { module, pages, name }),
};

/** Pages d’un module : onglets, panneaux de droite et pages des Réglages. */
export function modulePages(snapshot: Snapshot | null | undefined, module: string): ResolvedPage[] {
  const pages = [
    ...(snapshot?.sections.flatMap((section) =>
      section.pages.flatMap((page) => [page, ...(page.panel ? [page.panel] : [])]),
    ) ?? []),
    ...(snapshot?.settingsPages ?? []),
  ];
  const seen = new Set<string>();
  return pages.filter((page) => {
    if (page.module !== module || seen.has(page.reference)) return false;
    seen.add(page.reference);
    return true;
  });
}

function isLocal(module: ModuleSummary) {
  return module.origin === null || module.origin.detached;
}

/** Fusion : le module choisi rejoint un autre module local, qui garde son nom. */
export function MergeDialog({
  module,
  modules,
  onClose,
  onMerged,
}: {
  module: ModuleSummary;
  modules: ModuleSummary[];
  onClose: () => void;
  onMerged: (target: ModuleSummary) => void;
}) {
  const t = useT();
  const targets = modules.filter((candidate) => candidate.id !== module.id && isLocal(candidate));
  const [target, setTarget] = useState(targets[0]?.id ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const chosen = targets.find((candidate) => candidate.id === target);

  const apply = async () => {
    if (!chosen) return;
    setBusy(true);
    setError(null);
    try {
      await reorganizeApi.merge(module.id, chosen.id);
      onMerged(chosen);
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  };

  return (
    <Modal
      isOpen
      title={t.modules.reorganize.mergeTitle(module.name)}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {t.common.cancel}
          </Button>
          <Button variant="primary" isPending={busy} isDisabled={!chosen} onPress={() => void apply()}>
            {t.modules.reorganize.merge}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {targets.length === 0 ? (
          <Text>{t.modules.reorganize.noTarget}</Text>
        ) : (
          <>
            <Select
              label={t.modules.reorganize.target}
              isDisabled={busy}
              value={target || null}
              options={targets.map((candidate) => ({ id: candidate.id, label: candidate.name }))}
              onChange={(id) => setTarget(id ?? "")}
            />
            <Text>{t.modules.reorganize.mergeHint(module.name, chosen?.name ?? "…")}</Text>
          </>
        )}
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
      </Stack>
    </Modal>
  );
}

/** Scission : les pages cochées partent dans un nouveau module, avec ce qu’elles seules utilisent. */
export function SplitDialog({
  module,
  pages,
  onClose,
  onSplit,
}: {
  module: ModuleSummary;
  pages: ResolvedPage[];
  onClose: () => void;
  onSplit: (created: string, name: string) => void;
}) {
  const t = useT();
  const [selected, setSelected] = useState<string[]>([]);
  const [name, setName] = useState("");
  const [plan, setPlan] = useState<SplitPlan | null>(null);
  const [planning, setPlanning] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (selected.length === 0) {
      setPlan(null);
      return;
    }
    let active = true;
    setPlanning(true);
    reorganizeApi.splitPlan(module.id, selected).then(
      (next) => {
        if (!active) return;
        setPlan(next);
        setPlanning(false);
      },
      (failure: unknown) => {
        if (!active) return;
        setError(errorMessage(failure));
        setPlanning(false);
      },
    );
    return () => {
      active = false;
    };
  }, [module.id, selected]);

  const ready = plan !== null && plan.problems.length === 0 && name.trim() !== "" && !planning;

  const apply = async () => {
    setBusy(true);
    setError(null);
    try {
      const result = await reorganizeApi.split(module.id, selected, name.trim());
      onSplit(result.module, name.trim());
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  };

  return (
    <Modal
      isOpen
      title={t.modules.reorganize.splitTitle(module.name)}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {t.common.cancel}
          </Button>
          <Button variant="primary" isPending={busy} isDisabled={!ready} onPress={() => void apply()}>
            {t.modules.reorganize.create}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <TextInput label={t.modules.reorganize.name} isRequired isDisabled={busy} value={name} onChange={setName} />
        <CheckboxGroup label={t.modules.reorganize.pages} isDisabled={busy} value={selected} onChange={setSelected}>
          {pages.map((page) => (
            <Checkbox key={page.reference} value={page.id}>
              {page.title}
            </Checkbox>
          ))}
        </CheckboxGroup>
        {planning ? <ProgressBar label={t.modules.reorganize.planning} /> : null}
        {plan && !planning ? (
          <>
            <Facts
              title={t.modules.reorganize.alsoMoving}
              items={[
                ...plan.functions.map(t.modules.reorganize.function),
                ...plan.sections.map(t.modules.reorganize.section),
                ...plan.tables.map(t.modules.reorganize.table),
              ]}
            />
            <Facts
              title={t.modules.reorganize.staying}
              items={plan.sharedFunctions.map(t.modules.reorganize.function)}
            />
            {plan.problems.length ? (
              <Alert tone="warning" title={t.modules.reorganize.impossible}>
                <Bullets items={plan.problems.map((problem) => ({ key: problem, content: problem }))} />
              </Alert>
            ) : null}
          </>
        ) : null}
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
      </Stack>
    </Modal>
  );
}
