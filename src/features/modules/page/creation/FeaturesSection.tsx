/**
 * Section « Fonctionnalités » : une ligne par fonctionnalité d’Alfred. Utilisée : comment le module s’en sert, et son
 * réglage. Non utilisée : une ligne discrète et un « + » qui demande à l’agent du module de l’ajouter. Chaque ligne a
 * son aide « ? ». Chemin de chargement : voir `features.ts`.
 */
import { Boxes, Plus, SlidersHorizontal } from "lucide-react";
import { useEffect, useState } from "react";
import {
  Button,
  DetailPage,
  List,
  type ListGroup,
  type ListItemData,
  Modal,
  Select,
  type SelectOption,
  type SelectSection,
  type SettingSelectPart,
} from "socle-ui";
import { useT } from "../../../../i18n";
import { Stack } from "../../../../kit";
import { errorMessage } from "../../../../lib/errors";
import type { ModuleSummary } from "../../../../lib/types";
import { notify } from "../../../../shell/notifications";
import { openActivity } from "../../../activity/open";
import { openModuleSettings, openSettings } from "../../../settings/open";
import { useImposedAgentSection } from "../ModuleCreation";
import { FEATURE_ICONS } from "./featureIcons";
import {
  askToBuild,
  FEATURE_GROUPS,
  FEATURES,
  type FeatureId,
  type FeatureSetting,
  featureText,
  knownFeatures,
  mergeFeatures,
  usageLine,
  useModuleFeatures,
} from "./features";

const icon = { size: 16, "aria-hidden": true } as const;

/** Les menus d’un réglage, tels que `Select` les prend : une section sans titre reçoit un titre vide. */
function selectOptions(options: SettingSelectPart["options"]): SelectOption[] | SelectSection[] {
  if (options.every((option) => "options" in option)) {
    return options.map((section) => ({ title: section.title ?? "", options: section.options }));
  }
  return options.filter((option) => !("options" in option));
}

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
            options={selectOptions(part.options)}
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
    const item = featureText(t, id);
    askToBuild(t.ask(item.label, item.what, module.name, module.id)).catch((failure: unknown) =>
      notify({ title: t.add(item.label), description: errorMessage(failure), tone: "error" }),
    );
  };

  const groups: ListGroup[] = FEATURE_GROUPS.map((group) => ({
    id: group,
    title: t.groups[group],
    items: FEATURES.filter((feature) => feature.group === group).map((feature): ListItemData => {
      const item = featureText(t, feature.id);
      const Icon = FEATURE_ICONS[feature.id] ?? Boxes;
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
      joined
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
          const label = featureText(t, feature.id).label;
          if (feature.id === "agent" || used[feature.id]) {
            const setting = feature.setting;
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
