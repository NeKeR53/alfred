/**
 * Fonctions d’un module, dans sa vue Création, une section par groupe : ce que le module fait avec chacun de ses
 * services, puis ses autres fonctions ; chaque groupe dit ses lectures, ses écritures et l’état de ses tests, et
 * « Vérifier… » lance ses tests fonction par fonction sous les yeux de l’utilisateur.
 */
import { ShieldCheck } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import {
  Accordion,
  Button,
  Code,
  List,
  type ListItemData,
  Modal,
  ProgressBar,
  type SettingsSection,
  Stack as SocleStack,
  type StatusTone,
  TextInput,
  useConfirm,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { ModuleSummary, ResolvedFunction } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { functionRow, stateOf, TryDialog } from "./FunctionParts";
import { type FunctionTests, functionTestsApi, type TestResult } from "./tests";

/** Un test de la checklist : la fonction, le test, et ce qu’il faut pour le lancer. */
interface Case {
  key: string;
  fn: ResolvedFunction;
  name: string;
  read: boolean;
  target: { field: string; label: string; hint?: string } | null;
  /** La fonction ne peut pas tourner : pas encore écrite, ou ne compile pas. */
  blocked?: string;
}

type Live = { status: "running" } | (TestResult & { status: TestResult["status"] });

function casesOf(functions: ResolvedFunction[]): Case[] {
  const t = messages().functions;
  return functions.flatMap((fn) =>
    (fn.tests ?? []).map((test, index) => {
      const name = test.name.trim() || `#${index + 1}`;
      const state = stateOf(fn);
      return {
        key: `${fn.reference}::${name}`,
        fn,
        name,
        read: fn.effect === "read",
        target: test.target ?? null,
        blocked: state === "missing" ? t.blockedMissing : state === "broken" ? t.blockedBroken : undefined,
      };
    }),
  );
}

/** État d’un test, pour la colonne de droite de la liste. */
function statusOf(item: Case, live: Live | undefined): { label: string; tone: StatusTone } {
  const t = messages().functions.badges;
  if (live?.status === "running") return { label: t.running, tone: "pending" };
  if (live?.status === "passed") return { label: t.passed, tone: "success" };
  if (live?.status === "failed") return { label: t.failed, tone: "danger" };
  if (live?.status === "skipped" || item.blocked) return { label: t.skipped, tone: "neutral" };
  return { label: t.waiting, tone: "neutral" };
}

/** Une ligne par test : la fonction, puis le test et ce qui l’empêche ou ce qui a échoué. */
function TestList({ label, items, live }: { label: string; items: Case[]; live: Record<string, Live> }) {
  const rows: ListItemData[] = items.map((item) => {
    const result = live[item.key];
    const note =
      item.blocked ?? (result && result.status !== "running" && result.status !== "passed" ? result.message : "");
    return {
      id: item.key,
      title: item.fn.id,
      subtitle: note ? `${item.name} · ${note}` : item.name,
      status: statusOf(item, result),
    };
  });
  return <List label={label} items={rows} selectionMode="none" />;
}

/** Un bloc de la vérification : son titre, une phrase qui dit ce qui s’y passe, puis son contenu. */
function Part({ title, hint, children }: { title: string; hint: string; children: ReactNode }) {
  return (
    <SocleStack as="section" aria-label={title} gap={8}>
      <Text weight="medium">{title}</Text>
      <Text size="meta" tone="muted">
        {hint}
      </Text>
      {children}
    </SocleStack>
  );
}

/**
 * Vérification d’un groupe de fonctions, pour qui fabrique le module : une consigne en tête (ce qui est testé, ce
 * qu’il faut faire), l’avancement, puis les lectures (lancées à l’ouverture, l’une après l’autre) et les écritures,
 * qui attendent leur cible et l’accord de l’utilisateur. La sortie d’un test en échec se lit en bas.
 */
export function VerifyDialog({
  module,
  functions,
  onClose,
}: {
  module: ModuleSummary;
  functions: ResolvedFunction[];
  onClose: () => void;
}) {
  const cases = useMemo(() => casesOf(functions), [functions]);
  const reads = cases.filter((item) => item.read);
  const writes = cases.filter((item) => !item.read);
  const [live, setLive] = useState<Record<string, Live>>({});
  const [running, setRunning] = useState(false);
  const [targets, setTargets] = useState<Record<string, string>>({});
  const [writesStarted, setWritesStarted] = useState(false);
  const confirm = useConfirm();
  const t = useT().functions;
  const cancelled = useRef(false);

  const runAll = async (items: Case[], approved: boolean) => {
    setRunning(true);
    for (const item of items) {
      if (cancelled.current) break;
      if (item.blocked) continue;
      setLive((current) => ({ ...current, [item.key]: { status: "running" } }));
      const target = item.target ? targets[item.key]?.trim() || undefined : undefined;
      try {
        const result = await functionTestsApi.run(item.fn.reference, item.name, { approved, target });
        setLive((current) => ({ ...current, [item.key]: result }));
      } catch (failure) {
        // Le message est lu hors de la fonction de mise à jour : React Compiler 1.0 refuse une variable de `catch`
        // reprise dans une fonction.
        const message = errorMessage(failure);
        setLive((current) => ({ ...current, [item.key]: { status: "failed", message, output: "" } }));
      }
    }
    setRunning(false);
  };

  // Les lectures partent dès l’ouverture : elles ne changent rien chez le service.
  const started = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: une seule série par ouverture.
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void runAll(reads, false);
  }, []);

  const needTarget = writes.filter((item) => !item.blocked && item.target);
  const missingTarget = needTarget.some((item) => !targets[item.key]?.trim());
  const launchWrites = async () => {
    const confirmed = await confirm({
      title: t.launchWritesTitle(writes.length),
      message: t.launchWritesMessage,
      confirmLabel: t.launch,
    });
    if (!confirmed) return;
    setWritesStarted(true);
    await runAll(writes, true);
  };

  const done = Object.values(live).filter((result) => result.status !== "running");
  const failed = done.filter((result) => result.status === "failed").length;
  const passed = done.filter((result) => result.status === "passed").length;
  const outputs = cases.filter((item) => {
    const result = live[item.key];
    return result?.status === "failed" && result.output;
  });

  const close = () => {
    cancelled.current = true;
    onClose();
  };

  return (
    <Modal
      isOpen
      size="lg"
      title={t.verifyTitle(module.name)}
      isBusy={running}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button isDisabled={running} onPress={close}>
            {t.close}
          </Button>
          {writes.length > 0 && !writesStarted ? (
            <Button variant="primary" isDisabled={running || missingTarget} onPress={() => void launchWrites()}>
              {t.launchWrites}
            </Button>
          ) : null}
        </>
      }
    >
      <SocleStack gap={24}>
        <SocleStack gap={12}>
          <Text>{writes.length > 0 ? t.verifyIntroWrites(cases.length) : t.verifyIntro(cases.length)}</Text>
          <SocleStack role="status">
            <ProgressBar
              label={t.verifyProgress}
              value={done.length}
              max={Math.max(cases.length, 1)}
              tone={running ? "running" : failed > 0 ? "danger" : "accent"}
              valueText={
                running
                  ? t.progress(passed, failed)
                  : done.length > 0
                    ? t.result(passed, failed, cases.length)
                    : t.declared(cases.length)
              }
            />
          </SocleStack>
        </SocleStack>
        {reads.length > 0 ? (
          <Part title={t.reads} hint={t.readsHint}>
            <TestList label={t.readTests} items={reads} live={live} />
          </Part>
        ) : null}
        {writes.length > 0 ? (
          <Part title={t.writes} hint={writesStarted ? t.writesStartedHint : t.writesWarning}>
            {!writesStarted && needTarget.length > 0 ? (
              <SocleStack gap={12}>
                {needTarget.map((item) => (
                  <TextInput
                    key={item.key}
                    label={t.targetFor(item.target?.label ?? "", item.name)}
                    isRequired
                    description={item.fn.id}
                    placeholder={item.target?.hint || item.target?.label}
                    value={targets[item.key] ?? ""}
                    onChange={(value) => setTargets((current) => ({ ...current, [item.key]: value }))}
                  />
                ))}
              </SocleStack>
            ) : null}
            <TestList label={t.writeTests} items={writes} live={live} />
          </Part>
        ) : null}
        {outputs.length > 0 ? (
          <Part title={t.outputReceived} hint={t.outputsHint}>
            {outputs.map((item) => {
              const result = live[item.key];
              return (
                <Accordion key={item.key} title={`${item.fn.id} · ${item.name}`}>
                  <Code block label={t.outputReceived}>
                    {result && result.status !== "running" ? result.output : ""}
                  </Code>
                </Accordion>
              );
            })}
          </Part>
        ) : null}
      </SocleStack>
    </Modal>
  );
}

/** État des tests d’un groupe de fonctions, en mots : « 3 vérifiées, 4 à vérifier ». */
function summaryOf(functions: ResolvedFunction[], tests: FunctionTests[] | undefined) {
  if (!tests) return null;
  const t = messages().functions;
  const mine = functions.map((fn) => tests.find((item) => item.function === fn.reference));
  const withTests = mine.filter((item): item is FunctionTests => item !== undefined && item.state !== "none");
  if (withTests.length === 0) return t.noTestDeclared;
  const count = (state: FunctionTests["state"]) => withTests.filter((item) => item.state === state).length;
  return [
    count("passed") ? t.verified(count("passed")) : null,
    count("failed") ? t.failing(count("failed")) : null,
    count("toVerify") + count("partial") ? t.toVerify(count("toVerify") + count("partial")) : null,
    functions.length - withTests.length ? t.withoutTest(functions.length - withTests.length) : null,
  ]
    .filter(Boolean)
    .join(", ");
}

/** Un groupe de fonctions de la fiche : ce que le module fait avec un service, ou ses autres fonctions. */
export interface FunctionGroupSpec {
  key: string;
  label: string;
  functions: ResolvedFunction[];
}

/**
 * Sections « Fonctions » de la fiche d’un module : une par groupe, avec une ligne de bilan (lectures, écritures, état
 * des tests), « Vérifier… » qui lance les tests du groupe, puis une ligne par fonction. Les modales (essai,
 * vérification) vont dans le contenu libre de la dernière section.
 */
export function useFunctionSections(
  module: ModuleSummary | undefined,
  groups: FunctionGroupSpec[],
  tests: FunctionTests[] | undefined,
  /** Une page du module appelle-t-elle cette fonction ? Sans réponse, rien n’est dit. */
  usedBy?: (fn: ResolvedFunction) => boolean,
): SettingsSection[] {
  const [trying, setTrying] = useState<ResolvedFunction>();
  const [verifying, setVerifying] = useState<FunctionGroupSpec>();
  const t = useT().functions;
  const shown = groups.filter((group) => group.functions.length > 0);
  if (!module || shown.length === 0) return [];

  const testsOf = (fn: ResolvedFunction) => tests?.find((item) => item.function === fn.reference);
  const remove = async (fn: ResolvedFunction) => {
    try {
      await invoke("functions.remove", { reference: fn.reference });
      await useShell.getState().refresh();
    } catch (failure) {
      notify({ title: t.removeFailed, description: errorMessage(failure), tone: "error" });
    }
  };

  const dialogs = (
    <>
      {verifying ? (
        <VerifyDialog module={module} functions={verifying.functions} onClose={() => setVerifying(undefined)} />
      ) : null}
      {trying ? <TryDialog key={trying.reference} fn={trying} onClose={() => setTrying(undefined)} /> : null}
    </>
  );

  return shown.map((group, index) => {
    const { functions, label } = group;
    const testCount = functions.reduce((total, fn) => total + (fn.tests?.length ?? 0), 0);
    return {
      id: `functions:${group.key}`,
      title: label,
      description: summaryOf(functions, tests) ?? undefined,
      actions:
        testCount > 0
          ? [
              {
                id: "verify",
                label: t.verify(label),
                icon: <ShieldCheck size={16} aria-hidden="true" />,
                onPress: () => setVerifying(group),
              },
            ]
          : undefined,
      settings: functions.map((fn) =>
        functionRow(fn, {
          readOnly: module.readOnly,
          tests: testsOf(fn),
          unused: usedBy ? !usedBy(fn) : undefined,
          onTry: () => setTrying(fn),
          onRemove: () => remove(fn),
        }),
      ),
      content: index === shown.length - 1 ? dialogs : undefined,
    };
  });
}
