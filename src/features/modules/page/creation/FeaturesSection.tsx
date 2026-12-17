/**
 * Section « Fonctionnalités » : une ligne par fonctionnalité d’Alfred. Utilisée : comment le module s’en sert, et son
 * réglage. Non utilisée : une ligne discrète et un « + » qui demande à l’agent du module de l’ajouter. Chaque ligne a
 * son aide « ? ». Chemin de chargement : voir `features.ts`.
 */
import {
  AudioLines,
  Bell,
  BookOpen,
  Bot,
  Boxes,
  Brain,
  Clock,
  Database,
  Eye,
  FileCode,
  FileText,
  FolderOpen,
  GitBranch,
  History,
  KeyRound,
  Layers,
  ListChecks,
  MessageSquareText,
  Mic,
  Plug,
  Plus,
  Radio,
  Scale,
  ScanSearch,
  Search,
  SlidersHorizontal,
  SquareTerminal,
  Terminal,
  Users,
  Webhook,
  Workflow,
} from "lucide-react";
import { type ComponentType, useEffect, useState } from "react";
import {
  Button,
  DetailPage,
  List,
  type ListGroup,
  type ListItemData,
  Modal,
  Select,
  type SettingSelectPart,
} from "socle-ui";
import { useT } from "../../../../i18n";
import { Stack } from "../../../../kit";
import type { ModuleSummary } from "../../../../lib/types";
import { notify } from "../../../../shell/notifications";
import { openActivity } from "../../../activity/open";
import { openModuleSettings, openSettings } from "../../../settings/open";
import { errorMessage } from "../../api";
import { useImposedAgentSection } from "../ModuleCreation";
import {
  askModuleAgent,
  FEATURE_GROUPS,
  FEATURES,
  type FeatureId,
  type FeatureSetting,
  knownFeatures,
  mergeFeatures,
  usageLine,
  useModuleFeatures,
} from "./features";

const ICONS: Record<FeatureId, ComponentType<{ size?: number; "aria-hidden"?: boolean }>> = {
  db: Database,
  states: Layers,
  files: FolderOpen,
  documents: FileText,
  history: History,
  sync: Users,
  git: GitBranch,
  search: Search,
  semantic: ScanSearch,
  memory: Brain,
  agent: Bot,
  llm: MessageSquareText,
  decide: Scale,
  voice: Mic,
  vision: Eye,
  meetings: AudioLines,
  clients: Plug,
  secrets: KeyRound,
  cli: SquareTerminal,
  commands: Terminal,
  python: FileCode,
  skills: BookOpen,
  requires: Boxes,
  schedules: Clock,
  webhooks: Webhook,
  automations: Workflow,
  jobs: ListChecks,
  events: Radio,
  notifications: Bell,
};

const icon = { size: 16, "aria-hidden": true } as const;

/** Agent imposé : les mêmes menus que Réglages → Agent ; l’autonomie totale ne s’impose pas. */
function AgentDialog({ module, onClose }: { module: ModuleSummary; onClose: () => void }) {
  const t = useT();
  const a = t.creation.agent;
  const section = useImposedAgentSection(module);
  const parts: SettingSelectPart[] = (section.settings ?? []).flatMap((setting) =>
    setting.type === "selects"
      ? setting.selects.map((part) => ({ ...part, id: `${setting.id}:${part.id}` }))
      : setting.type === "select"
        ? [
            {
              id: setting.id,
              label: setting.label,
              value: setting.value,
              options: setting.options,
              onChange: setting.onChange,
            },
          ]
        : [],
  );
  const failed = (error: unknown) => notify({ title: a.title, description: errorMessage(error), tone: "error" });
  return (
    <Modal
      isOpen
      title={a.title}
      description={a.description}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={<Button onPress={onClose}>{t.common.close}</Button>}
    >
      <Stack gap="md">
        {parts.map((part) => (
          <Select
            key={part.id}
            label={part.label}
            width="full"
            isDisabled={module.readOnly}
            options={part.options}
            value={part.value}
            onChange={(id) => {
              if (id && id !== part.value) void Promise.resolve(part.onChange(id)).catch(failed);
            }}
          />
        ))}
      </Stack>
    </Modal>
  );
}

export function FeaturesSection({ module, skills }: { module: ModuleSummary; skills?: string[] }) {
  const t = useT().creation.features;
  const read = useModuleFeatures((state) => state.read[module.id]);
  const error = useModuleFeatures((state) => state.errors[module.id]);
  const [agentOpen, setAgentOpen] = useState(false);

  useEffect(() => {
    void useModuleFeatures.getState().load(module.id);
  }, [module.id]);

  const used = mergeFeatures(knownFeatures(module, skills), read);
  // Sans lecture du module, une fonctionnalité non vue n’est pas « non utilisée » : ni « + » ni « Pas utilisé ».
  const settled = read !== undefined;
  const imposed = module.agent ?? {};
  const imposedParts = [imposed.provider, imposed.model, imposed.effort, imposed.autonomy].filter(Boolean).join(", ");

  const tune = (setting: FeatureSetting) => {
    if (setting === "agent") setAgentOpen(true);
    else if (setting === "module") openModuleSettings(module.id);
    else if (setting === "activity") openActivity({ module: module.id });
    else if (setting === "history") openActivity({ tab: "history", module: module.id });
    else openSettings("plugins:skills");
  };
  const ask = (id: FeatureId) => {
    const item = t.items[id];
    askModuleAgent(module.id, t.ask(item.label, item.what)).catch((failure: unknown) =>
      notify({ title: t.add(item.label), description: errorMessage(failure), tone: "error" }),
    );
  };

  const groups: ListGroup[] = FEATURE_GROUPS.map((group) => ({
    id: group,
    title: t.groups[group],
    items: FEATURES.filter((feature) => feature.group === group).map((feature): ListItemData => {
      const item = t.items[feature.id];
      const Icon = ICONS[feature.id];
      const evidence = used[feature.id];
      // L’agent du module existe toujours : son réglage remplace l’ancienne rubrique « Agent imposé ».
      const active = feature.id === "agent" || evidence !== undefined;
      const subtitle =
        feature.id === "agent"
          ? imposedParts
            ? t.agentImposed(imposedParts)
            : t.agentDefault
          : evidence
            ? usageLine(t, evidence)
            : error
              ? t.readFailed
              : settled
                ? t.notUsed
                : t.reading;
      return {
        id: feature.id,
        title: item.label,
        subtitle,
        help: item.help,
        visual: <Icon {...icon} />,
        ...(active ? {} : { muted: true }),
      };
    }),
  }));

  return (
    <DetailPage.Section
      title={t.title}
      description={t.description}
      actions={
        error
          ? [
              {
                id: "retry",
                label: t.retry,
                primary: true,
                onPress: () => useModuleFeatures.getState().load(module.id),
              },
            ]
          : undefined
      }
    >
      <List
        label={t.label}
        selectionMode="none"
        leading="icon"
        groups={groups}
        itemAction={(entry) => {
          const feature = FEATURES.find((candidate) => candidate.id === entry.id);
          if (!feature) return undefined;
          const label = t.items[feature.id].label;
          if (feature.id === "agent" || used[feature.id]) {
            const setting = "setting" in feature ? feature.setting : undefined;
            return setting
              ? { icon: <SlidersHorizontal {...icon} />, label: t.tune(label), onPress: () => tune(setting) }
              : undefined;
          }
          if (!settled || error || module.readOnly) return undefined;
          return { icon: <Plus {...icon} />, label: t.add(label), onPress: () => ask(feature.id) };
        }}
      />
      {agentOpen ? <AgentDialog module={module} onClose={() => setAgentOpen(false)} /> : null}
    </DetailPage.Section>
  );
}
