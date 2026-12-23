/**
 * Outils en ligne de commande d’un module (`"cli"` de `module.json` ou de son skill, `module_cli.rs`) : trouvés ou non
 * sur ce poste, leur version et celle attendue. La commande d’installation se copie, Alfred ne la lance jamais. Un
 * outil introuvable se choisit dans le sélecteur du système ; ce choix est gardé dans la base d’Alfred. La lecture
 * lance `--version` de chaque outil : elle se fait à l’ouverture, hors du fil principal du cœur.
 *
 * Deux usages : les Réglages du module (l’état seul, `useModuleCliUsageSection`) et sa création (l’état, plus la
 * déclaration à ajouter, modifier ou retirer, `useModuleCliSection`).
 */
import { FileSearch, Pencil, Plus, Trash2, Undo2 } from "lucide-react";
import { useEffect, useState } from "react";
import { Alert, Button, Modal, type SettingsSection, TextInput } from "socle-ui";
import { useT } from "../../../i18n";
import { Stack } from "../../../kit";
import { errorMessage } from "../../../lib/errors";
import { invoke, pickFile } from "../../../lib/native";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { type ModuleCli, moduleActions, useModules } from "../store";

const icon = { size: 16, "aria-hidden": true } as const;

/**
 * L’état d’un outil en une ligne de texte, sans pastille : sa version et son chemin quand tout va bien ; sinon ce qui
 * manque d’abord (« Trop ancien : 0.3.1, attendu >=0.4 », « Introuvable. Installation : … »). L’attente de version ne se
 * montre que si elle n’est pas satisfaite.
 */
export function stateText(m: ReturnType<typeof useT>["modules"]["settings"], tool: ModuleCli): string {
  const where = tool.path ?? "";
  switch (tool.state) {
    case "missing":
      return tool.install ? m.cliInstallWith(tool.install) : m.cliNotFound;
    case "outdated":
      return [m.cliOutdated(tool.version ?? "", tool.expected ?? ""), where].filter(Boolean).join(" · ");
    case "unknownVersion":
      return [m.cliState.unknownVersion, where].filter(Boolean).join(" · ");
    default:
      return [tool.version ?? "", where].filter(Boolean).join(" · ");
  }
}

/** Déclaration d’un outil telle que l’écrit `module.json`. */
interface CliDeclaration {
  command?: string;
  version?: string;
  install?: Record<string, string>;
  allow?: string[];
}

const declare = (module: string, name: string, decl: CliDeclaration | null) =>
  invoke("cli.declare", { module, name, decl });

function useCliSection(moduleId: string, edit: boolean): SettingsSection | null {
  const t = useT();
  const m = t.modules.settings;
  const tools = useModules((state) => state.cli[moduleId]);
  const failure = useModules((state) => state.failures.cli);
  const [editing, setEditing] = useState<ModuleCli | "new" | null>(null);
  useEffect(() => {
    void useModules.getState().loadCli(moduleId);
  }, [moduleId]);
  if (!edit && tools && tools.length === 0) return null;
  const reload = () => useModules.getState().loadCli(moduleId);
  const failed = (title: string) => (error: unknown) =>
    notify({ title, description: errorMessage(error), tone: "error" });
  const choose = async (tool: ModuleCli) => {
    const path = await pickFile(m.cliPick(tool.command));
    if (!path) return;
    await moduleActions.chooseCli(moduleId, tool.name, path).then(reload).catch(failed(m.cliNotChosen));
  };
  return {
    id: "cli",
    title: m.cliTitle,
    hint: m.cliHint,
    description: failure && !tools ? failure : undefined,
    isLoading: tools === undefined && !failure,
    emptyMessage: m.cliNone,
    actions: edit
      ? [{ id: "add", label: m.cliAdd, icon: <Plus {...icon} />, onPress: () => setEditing("new") }]
      : undefined,
    settings: (tools ?? []).map((tool) => ({
      id: `cli:${tool.name}`,
      type: "item" as const,
      label: tool.command,
      description: [stateText(m, tool), tool.fromSkill ? m.cliFromSkill : ""].filter(Boolean).join(" · "),
      actions: [
        ...(tool.install && tool.state !== "ok"
          ? [{ id: "install", kind: "copy" as const, label: m.cliCopyInstall, copyValue: tool.install }]
          : []),
        ...(tool.state === "missing" || tool.chosen
          ? [{ id: "choose", label: m.cliChoose, icon: <FileSearch {...icon} />, onPress: () => choose(tool) }]
          : []),
        ...(tool.chosen
          ? [
              {
                id: "forget",
                label: m.cliForget,
                icon: <Undo2 {...icon} />,
                onPress: () =>
                  moduleActions.chooseCli(moduleId, tool.name, null).then(reload).catch(failed(m.cliNotChosen)),
              },
            ]
          : []),
        ...(edit && !tool.fromSkill
          ? [
              { id: "edit", label: m.cliEdit, icon: <Pencil {...icon} />, onPress: () => setEditing(tool) },
              {
                id: "remove",
                label: m.cliRemove,
                icon: <Trash2 {...icon} />,
                onPress: () => declare(moduleId, tool.name, null).then(reload).catch(failed(m.cliNotSaved)),
              },
            ]
          : []),
      ],
    })),
    // La fenêtre de déclaration n’est montée qu’ouverte.
    content: editing ? (
      <CliDialog
        tool={editing === "new" ? null : editing}
        onClose={() => setEditing(null)}
        onSave={async (name, decl) => {
          await declare(moduleId, name, decl);
          setEditing(null);
          await reload();
        }}
      />
    ) : undefined,
  };
}

/** Réglages du module : l’état de ses outils ; sans outil, pas de section. */
export function useModuleCliUsageSection(moduleId: string): SettingsSection | null {
  return useCliSection(moduleId, false);
}

/**
 * Création du module : l’état de ses outils, et leur déclaration à ajouter, modifier ou retirer (`"cli"` de
 * `module.json`). Un outil du skill se montre sans se modifier. `null` pour un module en lecture seule sans outil.
 */
export function useModuleCliSection(module: string): SettingsSection | null {
  const readOnly = useShell((state) => state.snapshot?.modules.find((candidate) => candidate.id === module)?.readOnly);
  const section = useCliSection(module, !readOnly);
  return section;
}

const SYSTEMS = ["mac", "windows", "linux"] as const;

/** Ajout ou modification d’un outil : nom, programme, version attendue, installation par système, commandes permises. */
function CliDialog({
  tool,
  onClose,
  onSave,
}: {
  tool: ModuleCli | null;
  onClose: () => void;
  onSave: (name: string, decl: CliDeclaration) => Promise<void>;
}) {
  const t = useT();
  const m = t.modules.settings;
  const [name, setName] = useState(tool?.name ?? "");
  const [command, setCommand] = useState(tool && tool.command !== tool.name ? tool.command : "");
  const [version, setVersion] = useState(tool?.expected ?? "");
  const [install, setInstall] = useState<Record<string, string>>(tool?.installs ?? {});
  const [allow, setAllow] = useState((tool?.allow ?? []).join(" "));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async () => {
    setBusy(true);
    setError(null);
    const attempt = async () => {
      await onSave(name.trim(), {
        ...(command.trim() ? { command: command.trim() } : {}),
        ...(version.trim() ? { version: version.trim() } : {}),
        install: Object.fromEntries(
          Object.entries(install)
            .map(([system, text]) => [system, text.trim()])
            .filter(([, text]) => text),
        ),
        allow: allow.split(/[\s,]+/).filter(Boolean),
      });
    };
    await attempt().catch((failure) => {
      setError(errorMessage(failure));
      setBusy(false);
    });
  };
  return (
    <Modal
      isOpen
      title={tool ? m.cliEditTitle(tool.command) : m.cliAddTitle}
      isBusy={busy}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {t.common.cancel}
          </Button>
          <Button variant="primary" isPending={busy} isDisabled={!name.trim()} onPress={() => void save()}>
            {m.cliSave}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
        <TextInput
          label={m.cliName}
          description={m.cliNameHint}
          isRequired
          isDisabled={busy || tool !== null}
          placeholder="gws"
          value={name}
          onChange={setName}
        />
        <TextInput
          label={m.cliCommand}
          description={m.cliCommandHint}
          isDisabled={busy}
          placeholder={name || "gws"}
          value={command}
          onChange={setCommand}
        />
        <TextInput
          label={m.cliVersion}
          description={m.cliVersionHint}
          isDisabled={busy}
          placeholder=">=0.4"
          value={version}
          onChange={setVersion}
        />
        {SYSTEMS.map((system) => (
          <TextInput
            key={system}
            label={m.cliInstall[system]}
            isDisabled={busy}
            value={install[system] ?? ""}
            onChange={(value) => setInstall((current) => ({ ...current, [system]: value }))}
          />
        ))}
        <TextInput
          label={m.cliAllow}
          description={m.cliAllowHint}
          isDisabled={busy}
          placeholder="gmail drive"
          value={allow}
          onChange={setAllow}
        />
      </Stack>
    </Modal>
  );
}
