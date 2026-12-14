/**
 * Fonctions d’un module, dans sa fiche (Réglages → Modules), une section par groupe : ce que le module fait avec chacun de ses
 * services, puis ses autres fonctions ; chaque groupe dit ses lectures, ses écritures et l’état de ses tests, et
 * « Vérifier… » lance ses tests fonction par fonction sous les yeux de l’utilisateur.
 */
import { ShieldCheck } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import {
  Accordion,
  Alert,
  Badge,
  Button,
  Code,
  Modal,
  type SettingsSection,
  Stack as SocleStack,
  TextInput,
  useConfirm,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { invoke } from "../../lib/native";
import type { ModuleSummary, ResolvedFunction } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { functionRow, stateOf, TryDialog } from "./FunctionParts";
import { type FunctionTests, functionTestsApi, type TestResult } from "./tests";

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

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

function ResultLine({ item, live, children }: { item: Case; live: Live | undefined; children?: ReactNode }) {
  const t = useT().functions;
  const badge =
    live?.status === "running" ? (
      <Badge tone="pending">{t.badges.running}</Badge>
    ) : live?.status === "passed" ? (
      <Badge tone="success">{t.badges.passed}</Badge>
    ) : live?.status === "failed" ? (
      <Badge tone="danger">{t.badges.failed}</Badge>
    ) : live?.status === "skipped" || item.blocked ? (
      <Badge>{t.badges.skipped}</Badge>
    ) : (
      <Badge>{t.badges.waiting}</Badge>
    );
  const note = item.blocked ?? (live && live.status !== "running" && live.status !== "passed" ? live.message : "");
  return (
    <SocleStack as="li" gap={4} data-test={item.key}>
      <Row gap="sm" wrap>
        <Text as="span" weight="medium">
          {item.fn.id}
        </Text>
        <Text as="span" tone="muted">
          {item.name}
        </Text>
        {badge}
      </Row>
      {note ? (
        <Text size="meta" tone={live?.status === "failed" ? "danger" : "muted"}>
          {note}
        </Text>
      ) : null}
      {live && live.status === "failed" && live.output ? (
        <Accordion title={t.outputReceived}>
          <Code block label={t.outputReceived}>
            {live.output}
          </Code>
        </Accordion>
      ) : null}
      {children}
    </SocleStack>
  );
}

/**
 * Checklist « Tout vérifier » : les tests de lecture partent à l’ouverture, l’un après l’autre ; ceux d’écriture
 * attendent que l’utilisateur ait choisi leur cible et donné son accord.
 */
function VerifyDialog({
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
      try {
        const result = await functionTestsApi.run(item.fn.reference, item.name, {
          approved,
          target: item.target ? targets[item.key]?.trim() || undefined : undefined,
        });
        setLive((current) => ({ ...current, [item.key]: result }));
      } catch (failure) {
        setLive((current) => ({
          ...current,
          [item.key]: { status: "failed", message: errorMessage(failure), output: "" },
        }));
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

  const missingTarget = writes.some((item) => !item.blocked && item.target && !targets[item.key]?.trim());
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
      <Stack gap="md">
        <div aria-live="polite">
          <Text tone="muted">
            {running
              ? t.progress(passed, failed)
              : done.length > 0
                ? t.result(passed, failed, cases.length)
                : t.declared(cases.length)}
          </Text>
        </div>
        {reads.length > 0 ? (
          <section aria-label={t.readTests}>
            <Text weight="medium">{t.reads}</Text>
            <SocleStack as="ul" divided>
              {reads.map((item) => (
                <ResultLine key={item.key} item={item} live={live[item.key]} />
              ))}
            </SocleStack>
          </section>
        ) : null}
        {writes.length > 0 ? (
          <section aria-label={t.writeTests}>
            <Stack gap="sm">
              <Text weight="medium">{t.writes}</Text>
              {writesStarted ? null : <Alert tone="warning">{t.writesWarning}</Alert>}
              <SocleStack as="ul" divided>
                {writes.map((item) => (
                  <ResultLine key={item.key} item={item} live={live[item.key]}>
                    {item.target && !writesStarted && !item.blocked ? (
                      <TextInput
                        label={t.targetFor(item.target.label, item.name)}
                        isRequired
                        description={item.target.label}
                        placeholder={item.target.hint || item.target.label}
                        value={targets[item.key] ?? ""}
                        onChange={(value) => setTargets((current) => ({ ...current, [item.key]: value }))}
                      />
                    ) : null}
                  </ResultLine>
                ))}
              </SocleStack>
            </Stack>
          </section>
        ) : null}
      </Stack>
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
    const reads = functions.filter((fn) => fn.effect === "read").length;
    const testCount = functions.reduce((total, fn) => total + (fn.tests?.length ?? 0), 0);
    return {
      id: `functions:${group.key}`,
      title: `${label} (${functions.length})`,
      description: [
        reads ? t.readCount(reads) : null,
        functions.length - reads ? t.writeCount(functions.length - reads) : null,
        summaryOf(functions, tests),
      ]
        .filter(Boolean)
        .join(" · "),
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
          onTry: () => setTrying(fn),
          onRemove: () => remove(fn),
        }),
      ),
      content: index === shown.length - 1 ? dialogs : undefined,
    };
  });
}
