import { type Key, useState } from "react";
import { ChatOptionButton, DropdownMenu } from "socle-ui";
import { messages, useT } from "../../../i18n";
import { effortLabel } from "../effort";
import { ALL_PROVIDERS, type LaunchedModel, PROVIDER_LABEL, type Provider, useInstalledProviders } from "../harness";
import {
  type ModelChoice,
  modelNameOf,
  modelOptionLabel,
  shownModelsOf,
  useHarnessCatalog,
  usePreferences,
} from "./agentPreferences";

/** Clé de « Par défaut » dans le menu de l’effort : une clé vide n’est pas un choix. */
const DEFAULT_EFFORT = "__defaut";

/** Clé d’un modèle dans le menu : le harnais, puis le modèle (vide : son modèle par défaut). */
const keyOf = (provider: Provider, model?: string) => `${provider}|${model ?? ""}`;

function parseKey(key: Key): { provider: Provider; model?: string } {
  const [provider, model] = String(key).split("|") as [Provider, string];
  return { provider, model: model || undefined };
}

/** « Élevé » ; au défaut, « Effort par défaut » (D-450). */
function effortChipLabel(effort: string | undefined): string {
  return effort ? effortLabel(effort) : messages().agent.choice.defaultEffort;
}

/**
 * Catalogues des harnais proposés, lus en parallèle. Les crochets tournent pour les trois harnais, dans un ordre fixe ;
 * un harnais non proposé n’est pas lu. Claude Code a ses alias sans lecture : sa liste, qui lance le CLI, attend
 * `claudeNeeded` (menu ouvert, ou modèle de Claude Code à nommer avec sa version).
 */
function useCatalogs(cwd: string, providers: readonly Provider[], claudeNeeded: boolean) {
  const claude = useHarnessCatalog("claude", cwd, claudeNeeded && providers.includes("claude"));
  const codex = useHarnessCatalog("codex", cwd, providers.includes("codex"));
  const opencode = useHarnessCatalog("opencode", cwd, providers.includes("opencode"));
  return { claude, codex, opencode } satisfies Record<Provider, ReturnType<typeof useHarnessCatalog>>;
}

/**
 * Choix du modèle de l’agent, assemblé selon D-450 : deux `ChatOptionButton` sans chevron, chacun ouvre un
 * `DropdownMenu` à choix coché, au-dessus (`top end`), sur le modèle de `ChoicePicker`.
 *
 * - Pastille du modèle : une section par harnais installé, « Par défaut » puis ses modèles affichés ; le harnais se
 *   déduit du modèle. Harnais fixé : sa section seule, puis « Autres harnais » avec une ligne inactive par harnais.
 *   En pied, « Choisir les modèles affichés… ».
 * - Pastille d’effort : « Par défaut » puis les seuls niveaux du modèle ; absente quand le modèle n’en a qu’un.
 *
 * Changer de modèle garde l’effort s’il existe pour le nouveau modèle, sinon revient à « Par défaut ».
 */
export function AgentChoice({
  value,
  launched,
  cwd,
  providerLocked,
  disabled,
  onChange,
  onChooseShown,
}: {
  value: ModelChoice;
  /** Modèle que le harnais a déclaré avoir lancé dans cette conversation. */
  launched?: LaunchedModel;
  cwd: string;
  /** Harnais fixé : les autres harnais restent visibles, inactifs, avec leur raison. */
  providerLocked?: boolean;
  disabled?: boolean;
  onChange: (choice: ModelChoice) => void;
  /** « Choisir les modèles affichés… », en pied du menu des modèles. */
  onChooseShown?: () => void;
}) {
  const t = useT();
  const c = t.agent.choice;
  const { shownModels } = usePreferences();
  // Seuls les harnais installés sont proposés ; celui du choix reste affiché même s’il ne l’est plus.
  const installed = useInstalledProviders();
  const providers = ALL_PROVIDERS.filter(
    (provider) => provider === value.provider || installed === null || installed.includes(provider),
  );
  // Harnais fixé : les autres ne se choisissent pas, leurs modèles ne se lisent pas.
  const [opened, setOpened] = useState(false);
  const catalogs = useCatalogs(
    cwd,
    providerLocked ? [value.provider] : providers,
    opened || (value.provider === "claude" && Boolean(value.model)),
  );
  const own = catalogs[value.provider];
  const current = own.models.find((model) => model.id === value.model);
  // Le modèle avec sa version, ou le harnais pour son modèle par défaut (D-450).
  const name = modelNameOf(value, own.models, launched) ?? PROVIDER_LABEL[value.provider];
  const efforts = current?.efforts ?? [];

  const pick = (key: Key) => {
    const next = parseKey(key);
    if (next.provider === value.provider && next.model === value.model) return;
    const levels = next.model
      ? (catalogs[next.provider].models.find(({ id }) => id === next.model)?.efforts ?? [])
      : [];
    const effort = value.effort && levels.includes(value.effort) ? value.effort : undefined;
    onChange({ provider: next.provider, ...(next.model ? { model: next.model } : {}), ...(effort ? { effort } : {}) });
  };

  const section = (provider: Provider) => {
    const { models, error } = catalogs[provider];
    const selected = provider === value.provider ? value.model : undefined;
    const choices = shownModelsOf(models, shownModels[provider], selected);
    // Un modèle choisi absent du catalogue (renommé, liste en erreur) reste coché.
    const missing = selected && !choices.some((model) => model.id === selected);
    return (
      <DropdownMenu.Section
        key={provider}
        title={PROVIDER_LABEL[provider]}
        selectionMode="single"
        selectedKeys={[keyOf(value.provider, value.model)]}
        onSelectionChange={(keys) => {
          const [next] = [...keys];
          if (next !== undefined) pick(next);
        }}
      >
        <DropdownMenu.Item id={keyOf(provider)} label={c.byDefault} />
        {missing ? <DropdownMenu.Item id={keyOf(provider, selected)} label={selected} /> : null}
        {choices.map((model) => (
          <DropdownMenu.Item key={model.id} id={keyOf(provider, model.id)} label={modelOptionLabel(model)} />
        ))}
        {error ? <DropdownMenu.Item id={`${provider}#erreur`} label={c.modelList} disabledReason={error} /> : null}
      </DropdownMenu.Section>
    );
  };

  const others = providers.filter((provider) => provider !== value.provider);
  return (
    <>
      <DropdownMenu
        label={c.model}
        placement="top end"
        onOpenChange={(open) => {
          if (open) setOpened(true);
        }}
        trigger={<ChatOptionButton label={name} aria-label={c.modelLabel(name)} isDisabled={disabled} />}
      >
        {providerLocked ? section(value.provider) : providers.map(section)}
        {providerLocked && others.length ? (
          <DropdownMenu.Section title={c.otherHarnesses}>
            {others.map((provider) => (
              <DropdownMenu.Item
                key={provider}
                id={`${provider}#fixe`}
                label={PROVIDER_LABEL[provider]}
                disabledReason={c.harnessLocked}
              />
            ))}
          </DropdownMenu.Section>
        ) : null}
        {onChooseShown ? <DropdownMenu.Separator /> : null}
        {onChooseShown ? <DropdownMenu.Item label={c.chooseShown} onAction={onChooseShown} /> : null}
      </DropdownMenu>
      {efforts.length ? (
        <DropdownMenu
          label={c.effort}
          placement="top end"
          trigger={
            <ChatOptionButton
              label={effortChipLabel(value.effort)}
              aria-label={c.effortLabel(effortChipLabel(value.effort))}
              isDisabled={disabled}
            />
          }
        >
          <DropdownMenu.Section
            title={c.effort}
            selectionMode="single"
            selectedKeys={[value.effort ?? DEFAULT_EFFORT]}
            onSelectionChange={(keys) => {
              const [next] = [...keys];
              if (next === undefined || String(next) === (value.effort ?? DEFAULT_EFFORT)) return;
              const { effort: _previous, ...rest } = value;
              onChange(next === DEFAULT_EFFORT ? rest : { ...rest, effort: String(next) });
            }}
          >
            <DropdownMenu.Item id={DEFAULT_EFFORT} label={c.byDefault} />
            {efforts.map((effort) => (
              <DropdownMenu.Item key={effort} id={effort} label={effortLabel(effort)} />
            ))}
          </DropdownMenu.Section>
        </DropdownMenu>
      ) : null}
    </>
  );
}
