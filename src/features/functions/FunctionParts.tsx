import { type FormEvent, useState } from "react";
import { Button, Code, type ItemSetting, Modal, type SettingTag, TextArea } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { FunctionRuntime, ResolvedFunction } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { type FunctionTests, TEST_STATE_LABELS } from "./tests";

type Schema = {
  type?: string | string[];
  properties?: Record<string, Schema>;
  required?: string[];
  items?: Schema;
  enum?: unknown[];
  const?: unknown;
  default?: unknown;
  examples?: unknown[];
};

/** Valeur d’exemple tirée d’un schéma JSON : défaut, exemple ou valeur vide du bon type. */
export function skeleton(schema: unknown, depth = 0): unknown {
  if (!schema || typeof schema !== "object" || depth > 6) return {};
  const node = schema as Schema;
  if (node.default !== undefined) return node.default;
  if (node.const !== undefined) return node.const;
  if (Array.isArray(node.examples) && node.examples.length > 0) return node.examples[0];
  if (Array.isArray(node.enum) && node.enum.length > 0) return node.enum[0];
  const type = Array.isArray(node.type) ? node.type.find((candidate) => candidate !== "null") : node.type;
  switch (type) {
    case "string":
      return "";
    case "number":
    case "integer":
      return 0;
    case "boolean":
      return false;
    case "array":
      return [];
    case "null":
      return null;
    default: {
      if (!node.properties) return {};
      return Object.fromEntries(
        Object.entries(node.properties).map(([key, value]) => [key, skeleton(value, depth + 1)]),
      );
    }
  }
}

type FunctionState = "ready" | "missing" | "broken";

export function stateOf(fn: ResolvedFunction): FunctionState {
  if (fn.missing) return "missing";
  if (fn.errors.length > 0) return "broken";
  return "ready";
}

const RUNTIME_LABELS: Record<FunctionRuntime, string> = {
  ts: "TypeScript",
  bash: "bash",
  pwsh: "PowerShell",
  python: "Python",
};

function isScript(fn: ResolvedFunction): boolean {
  return (fn.runtime ?? "ts") !== "ts";
}

/** Étiquettes d’une fonction : sa provenance, puis ce qui mérite l’attention (langage d’un script, écriture, tests, état). */
function tagsOf(fn: ResolvedFunction, tests: FunctionTests | undefined, unused?: boolean): SettingTag[] {
  const t = messages().functions.tags;
  // D’où vient la fonction : le module.json, le skill du module, ou un script gardé par l’agent.
  const tags: SettingTag[] = [
    { label: fn.kept ? t.fromAgent : fn.skill ? t.fromSkill(fn.skill) : t.fromModule, tone: "neutral" },
  ];
  if (fn.kept === "toValidate") tags.push({ label: t.toValidate, tone: "warning" });
  // Indicateur léger : aucune page du module ne l’appelle (elle reste offerte à l’agent).
  if (unused) tags.push({ label: t.unused, tone: "neutral" });
  if (isScript(fn)) tags.push({ label: RUNTIME_LABELS[fn.runtime], tone: "neutral" });
  if (fn.effect !== "read") tags.push({ label: fn.draft ? t.draft : t.write, tone: "neutral" });
  const state = stateOf(fn);
  if (state === "missing") tags.push({ label: t.missing, tone: "pending" });
  else if (state === "broken") tags.push({ label: isScript(fn) ? t.noInterpreter : t.noCompile, tone: "danger" });
  else if (tests && tests.state !== "none" && tests.state !== "passed") tags.push(TEST_STATE_LABELS[tests.state]);
  return tags;
}

/** Accepte un script gardé par l’agent dans son état actuel : il peut alors tourner. */
async function acceptKept(fn: ResolvedFunction) {
  try {
    await invoke("functions.acceptKept", { reference: fn.reference });
    await useShell.getState().refresh();
    notify({ title: messages().functions.accepted(fn.id), tone: "success" });
  } catch (failure) {
    notify({ title: messages().functions.acceptFailed, description: errorMessage(failure), tone: "error" });
  }
}

/**
 * Une fonction sur une ligne de la fiche d’un module : nom, description, puis ce qui mérite l’attention. Accepter (un script gardé), essayer et supprimer sont dans le menu « … » de la ligne ; les erreurs s’ajoutent à la description.
 */
export function functionRow(
  fn: ResolvedFunction,
  {
    readOnly,
    tests,
    onTry,
    onRemove,
    unused,
  }: {
    readOnly: boolean;
    tests?: FunctionTests;
    /** Aucune page du module ne l’appelle. */
    unused?: boolean;
    onTry: () => void;
    onRemove: () => Promise<void>;
  },
): ItemSetting {
  const t = messages().functions;
  const errors = fn.errors.map((error) =>
    error.line
      ? t.errorAt(`${t.errorLine(error.line)}${error.column ? t.errorColumn(error.column) : ""}`, error.message)
      : error.message,
  );
  return {
    type: "item",
    id: fn.reference,
    label: fn.id,
    description: [
      fn.description || t.noDescription,
      fn.missing ? t.missingHint : null,
      fn.kept === "toValidate" ? t.keptHint : null,
      ...errors,
    ]
      .filter(Boolean)
      .join(" "),
    tags: tagsOf(fn, tests, unused),
    actions: [
      ...(fn.kept === "toValidate"
        ? [{ id: "accept", label: t.accept, isDisabled: stateOf(fn) !== "ready", onPress: () => void acceptKept(fn) }]
        : []),
      { id: "try", label: t.try, isDisabled: stateOf(fn) !== "ready", onPress: onTry },
      {
        id: "remove",
        label: t.remove,
        isDisabled: readOnly,
        danger: true,
        confirm: {
          title: t.removeTitle(fn.id),
          message: t.removeMessage,
          confirmLabel: t.delete,
        },
        onPress: onRemove,
      },
    ],
  };
}

/** Entrée de l’essai : vide, elle vaut `{}` ; sinon du JSON. */
function parseInput(input: string): { ok: true; value: unknown } | { ok: false; failure: unknown } {
  try {
    return { ok: true, value: input.trim() === "" ? {} : JSON.parse(input) };
  } catch (failure) {
    return { ok: false, failure };
  }
}

export function TryDialog({ fn, onClose }: { fn: ResolvedFunction; onClose: () => void }) {
  const [input, setInput] = useState(() => JSON.stringify(skeleton(fn.input), null, 2));
  const [inputError, setInputError] = useState<string>();
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<{ ok: true; output: unknown } | { ok: false; message: string }>();
  const t = useT().functions;
  const formId = `essai-${fn.reference.replace(/[^a-z0-9]/gi, "-")}`;

  const run = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const parsed = parseInput(input);
    if (!parsed.ok) {
      setInputError(t.jsonInvalid(errorMessage(parsed.failure)));
      return;
    }
    setInputError(undefined);
    setRunning(true);
    setResult(undefined);
    try {
      const output = await invoke("functions.call", { function: fn.reference, input: parsed.value });
      setResult({ ok: true, output });
    } catch (failure) {
      setResult({ ok: false, message: errorMessage(failure) });
    }
    setRunning(false);
  };

  return (
    <Modal
      isOpen
      size="lg"
      title={t.tryTitle(fn.id)}
      isBusy={running}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose} isDisabled={running}>
            {t.close}
          </Button>
          <Button type="submit" form={formId} variant="primary" isPending={running}>
            {t.run}
          </Button>
        </>
      }
    >
      <form id={formId} noValidate onSubmit={run}>
        <Stack gap="md">
          <Text tone="muted">{t.realCall}</Text>
          <TextArea
            label={t.input}
            description={fn.input ? t.inputPrefilled : t.inputUndescribed}
            error={inputError}
            minRows={8}
            value={input}
            onChange={(value) => {
              setInput(value);
              setInputError(undefined);
            }}
          />
          {running ? (
            <Text tone="muted">{t.running}</Text>
          ) : result?.ok ? (
            <Stack gap="xs">
              <Text weight="medium">{t.output}</Text>
              <Code block label={t.output}>
                {result.output === undefined ? t.noOutput : JSON.stringify(result.output, null, 2)}
              </Code>
            </Stack>
          ) : result ? (
            <Stack gap="xs">
              <Text tone="danger" weight="strong">
                {t.runFailed}
              </Text>
              <Code block label={t.error}>
                {result.message}
              </Code>
            </Stack>
          ) : null}
        </Stack>
      </form>
    </Modal>
  );
}
