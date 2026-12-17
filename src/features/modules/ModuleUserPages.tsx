/**
 * « Pages », dans la fiche d’un module (Réglages → Modules) : les pages de l’utilisateur qui viennent de ce module,
 * une ligne chacune, avec ses onglets en retrait, et sur chaque onglet le compte choisi pour chacun de ses besoins.
 * Le module fournit les modèles ; l’utilisateur ajoute des pages et des onglets à partir d’eux (le même modèle autant
 * de fois qu’il veut, avec d’autres comptes), les range au glisser, les renomme, change leurs comptes et les retire
 * depuis leur menu « ⋯ ». Un compte se choisit parmi tous ceux de l’espace qui sont du bon type, quel que soit le
 * module qui les a créés ; rien n’est deviné quand il y en a plusieurs.
 */
import { Boxes, MoreHorizontal } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import {
  Button,
  DropdownMenu,
  IconButton,
  Modal,
  RadioButtonGroup,
  Select,
  Stack as SocleStack,
  Text as SocleText,
  SortableList,
  TextInput,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import type {
  ModuleSummary,
  NewTab,
  PageTemplate,
  ResolvedPage,
  ResolvedSection,
  SectionTemplate,
  Snapshot,
} from "../../lib/types";
import { IconPicker } from "../../shell/IconPicker";
import { NamedIcon, SectionIcon } from "../../shell/icons";
import { applyLayoutChange, IconDialog, RenameDialog } from "../../shell/navigationEditing";
import { reorderSections, reorderTabs, setPageHidden, setSectionHidden } from "../../shell/navigationLayout";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { ClientInstanceItem, ClientItem, ClientNeedItem } from "../clients/api";
import type { ServiceEditing } from "../clients/ServiceEditor";
import { type ClientsController, STATUS } from "../clients/useClients";
import { templateOfPage, userPages } from "./menuApi";

/** Clé `module/besoin` d’un besoin (`jira`, ou `autre-module/jira` pour une dépendance). */
export const needKey = (module: string, need: string) => (need.includes("/") ? need : `${module}/${need}`);

const NEW_ACCOUNT = "__nouveau__";

/** Un compte qu’on peut choisir pour un besoin : la valeur enregistrée, et de quoi le reconnaître. */
interface AccountOption {
  /** `instance` pour un compte du service du besoin, `client/instance` pour celui d’un autre service du même type. */
  value: string;
  client: ClientItem;
  instance: ClientInstanceItem;
}

interface Lookup {
  overview: ClientsController["overview"];
  needOf: (module: string, need: string) => ClientNeedItem | undefined;
  clientOf: (module: string, need: string) => ClientItem | undefined;
  helpOf: (module: string, need: string) => string | undefined;
  /** Comptes de l’espace du type voulu par le besoin : ceux de son service, puis ceux des services compatibles. */
  optionsOf: (module: string, need: string) => AccountOption[];
}

function useLookup(services: ClientsController, modules: ModuleSummary[], snapshot: Snapshot): Lookup {
  const overview = services.overview;
  const compatible = snapshot.compatibleClients;
  return useMemo(() => {
    const needOf = (module: string, need: string) =>
      overview?.needs.find((candidate) => candidate.key === needKey(module, need));
    const clientOf = (module: string, need: string) => {
      const found = needOf(module, need);
      return found?.client ? overview?.clients.find((client) => client.id === found.client) : undefined;
    };
    const helpOf = (module: string, need: string) => {
      const found = needOf(module, need);
      return (
        modules.find((candidate) => candidate.id === found?.module)?.clients.find((item) => item.id === found?.id)
          ?.help || undefined
      );
    };
    const optionsOf = (module: string, need: string) => {
      const own = clientOf(module, need);
      const ids = compatible?.[needKey(module, need)] ?? (own ? [own.id] : []);
      return ids.flatMap((id) => {
        const client = overview?.clients.find((candidate) => candidate.id === id);
        if (!client || client.simple) return [];
        return client.instances.map((instance) => ({
          value: client.id === own?.id ? instance.id : `${client.id}/${instance.id}`,
          client,
          instance,
        }));
      });
    };
    return { overview, needOf, clientOf, helpOf, optionsOf };
  }, [overview, modules, compatible]);
}

/** « Prod · Prefect · testé » : le compte, son service et son état. */
/** Ce qu’on sait d’un onglet, en une ligne : masqué, avec un panneau, en attente. */
function tabFacts(t: AlfredMessages, page: ResolvedPage): string {
  return [
    page.hidden ? t.modules.userPages.tabHidden : null,
    page.panel ? t.modules.userPages.withPanel(page.panel.title) : null,
    page.waiting ?? null,
  ]
    .filter(Boolean)
    .join(" ");
}

function optionLabel(t: AlfredMessages, { client, instance }: AccountOption): string {
  const state =
    instance.status === "ready"
      ? instance.lastTest?.ok
        ? t.modules.userPages.tested
        : instance.lastTest
          ? t.modules.userPages.testFailed
          : t.modules.userPages.connected
      : (STATUS[instance.status]?.label ?? instance.status).toLowerCase();
  return `${instance.label} · ${client.label} · ${state}`;
}

/** Titre d’une page de l’utilisateur : son icône, et son nom. */
function EntryTitle({ section }: { section: ResolvedSection }) {
  return (
    <SocleStack as="span" direction="row" gap={8}>
      <SocleText as="span" tone="muted">
        {section.icon || section.iconUrl ? (
          <SectionIcon section={section} size={16} />
        ) : (
          <Boxes size={16} aria-hidden="true" />
        )}
      </SocleText>
      <SocleText as="span" weight="medium" truncate>
        {section.label}
      </SocleText>
    </SocleStack>
  );
}

function TabTitle({ page }: { page: ResolvedPage }) {
  return (
    <SocleStack as="span" direction="row" gap={8}>
      {page.icon ? (
        <SocleText as="span" tone="subtle">
          <NamedIcon name={page.icon} size={14} />
        </SocleText>
      ) : null}
      <SocleText as="span" truncate>
        {page.title}
      </SocleText>
    </SocleStack>
  );
}

const DEFAULT_ACCOUNT = "__defaut__";

/** Un rangement refusé (la coquille a déjà remis la navigation et prévenu) remet aussi l’ordre de la liste. */
async function applied(change: Promise<boolean>): Promise<void> {
  if (!(await change)) throw new Error("Rangement refusé");
}

/**
 * Choix d’un compte pour un besoin, parmi tous ceux de l’espace qui sont du bon type. Sans choix : « Choisir un
 * compte… » pour un besoin que la page suit, « Par défaut » sinon. « Ajouter un compte… » reste en bas de la liste.
 */
function AccountPicker({
  options,
  value,
  follows,
  label,
  onChange,
  disabled,
  hideLabel = true,
}: {
  options: AccountOption[];
  value: string;
  follows: boolean;
  label: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  hideLabel?: boolean;
}) {
  const t = useT();
  const fallback = options.find((option) => !option.value.includes("/") && option.instance.default);
  return (
    <Select
      label={label}
      hideLabel={hideLabel}
      width={hideLabel ? "md" : "full"}
      isDisabled={disabled}
      placeholder={t.modules.userPages.chooseAccount}
      value={value || (follows ? null : DEFAULT_ACCOUNT)}
      onChange={(id) => onChange(!id || id === DEFAULT_ACCOUNT ? "" : id)}
      options={[
        ...(follows
          ? []
          : [{ id: DEFAULT_ACCOUNT, label: t.modules.userPages.defaultAccount(fallback?.instance.label) }]),
        ...options.map((option) => ({ id: option.value, label: optionLabel(t, option) })),
        { id: NEW_ACCOUNT, label: t.modules.userPages.addAccount },
      ]}
    />
  );
}

/** Besoins d’un modèle qui se choisissent : ceux d’un service à plusieurs comptes possibles. */
function choosableNeeds(template: PageTemplate | undefined, lookup: Lookup) {
  return (template?.needs ?? []).filter((need) => !lookup.clientOf(template?.module ?? "", need)?.simple);
}

/**
 * Ajouter une page (`mode: "page"`) ou un onglet (`mode: "tab"`) : choisir le modèle, le nom, éventuellement
 * l’icône, puis un compte pour chaque besoin, toujours explicitement. « Ajouter un compte… » en crée un qui devient
 * celui de l’onglet.
 */
function AddDialog({
  mode,
  module,
  snapshot,
  lookup,
  target,
  onClose,
  onNewAccount,
}: {
  mode: "page" | "tab";
  module: ModuleSummary;
  snapshot: Snapshot;
  lookup: Lookup;
  /** Pour un onglet : la page qui le reçoit. */
  target?: ResolvedSection;
  onClose: () => void;
  /** Un compte à créer pour un besoin de l’onglet créé (sa référence). */
  onNewAccount: (tab: string, module: string, need: string, accounts: Record<string, string>) => void;
}) {
  const t = useT();
  const templates = (snapshot.templates ?? []).filter((template) => template.module === module.id);
  const sections = (snapshot.sectionTemplates ?? []).filter((section) =>
    templates.some((template) => template.section === section.id),
  );
  /** Choix proposés : une section entière (tous ses modèles), ou un seul modèle. */
  const choices = useMemo(() => {
    const list: Array<{
      key: string;
      section: SectionTemplate;
      templates: PageTemplate[];
      label: string;
      hint?: string;
    }> = [];
    for (const section of sections) {
      const own = section.pages
        .map((reference) => templates.find((template) => template.reference === reference))
        .filter((template): template is PageTemplate => Boolean(template));
      if (mode === "page" && own.length > 0) {
        list.push({
          key: `section:${section.id}`,
          section,
          templates: own,
          label: section.label,
          hint:
            own.length > 1 ? t.modules.userPages.tabsHint(own.map((template) => template.title).join(", ")) : undefined,
        });
      }
      if (mode === "tab" || own.length > 1) {
        for (const template of own)
          list.push({
            key: `page:${template.reference}`,
            section,
            templates: [template],
            label: mode === "page" ? t.modules.userPages.templateAlone(section.label, template.title) : template.title,
            hint: template.description || undefined,
          });
      }
    }
    return list;
  }, [mode, sections, templates, t]);
  const [choice, setChoice] = useState(choices[0]?.key ?? "");
  const chosen = choices.find((candidate) => candidate.key === choice);
  const needs = [...new Set((chosen?.templates ?? []).flatMap((template) => choosableNeeds(template, lookup)))];
  const [accounts, setAccounts] = useState<Record<string, string>>({});
  const follows = (need: string) => Boolean(chosen?.templates.some((template) => template.perInstance === need));
  /** Un besoin attend un choix tant qu’on n’a rien choisi : « Par défaut » est un choix, pas l’absence de choix. */
  const missing = needs.filter(
    (need) => lookup.clientOf(module.id, need) && (follows(need) ? !accounts[need] : !(need in accounts)),
  );
  const accountLabel = (need: string) =>
    lookup.optionsOf(module.id, need).find((option) => option.value === accounts[need])?.instance.label;
  // Nom proposé : celui du modèle ; s’il existe déjà au menu, avec le compte choisi.
  const baseName = mode === "page" ? (chosen?.section.label ?? "") : (chosen?.templates[0]?.title ?? "");
  const taken =
    mode === "page"
      ? snapshot.sections.some((section) => section.label === baseName)
      : Boolean(target?.pages.some((page) => page.title === baseName));
  const firstAccount = needs.map(accountLabel).find(Boolean);
  const suggested = taken && firstAccount ? `${baseName} ${firstAccount}` : baseName;
  const [name, setName] = useState<string>();
  const [icon, setIcon] = useState("");
  const [pending, setPending] = useState(false);
  const shownName = name ?? suggested;

  const confirm = async () => {
    if (!chosen || missing.length > 0) return;
    const fresh = needs.filter((need) => accounts[need] === NEW_ACCOUNT);
    const chosenAccounts: Record<string, string> = {};
    for (const need of needs) {
      const value = accounts[need];
      if (value && value !== NEW_ACCOUNT) chosenAccounts[need] = value;
    }
    const tabs: NewTab[] = chosen.templates.map((template) => ({
      page: template.reference,
      ...(mode === "tab" ? { label: shownName.trim() || undefined } : {}),
      accounts: Object.fromEntries(Object.entries(chosenAccounts).filter(([need]) => template.needs.includes(need))),
    }));
    setPending(true);
    const attempt = async () => {
      let created: string | undefined;
      if (mode === "page") {
        const id = await userPages.addPage(chosen.section.id, tabs, shownName.trim() || undefined, icon.trim());
        created = firstTabOf(id);
      } else if (target) {
        created = await userPages.addTab(target.id, tabs[0]);
      }
      notify({
        title: mode === "page" ? t.modules.userPages.pageAdded(shownName) : t.modules.userPages.tabAdded(shownName),
        tone: "success",
      });
      onClose();
      if (created && fresh[0]) onNewAccount(created, module.id, fresh[0], chosenAccounts);
    };
    await attempt().catch((failure) => {
      notify({
        title: mode === "page" ? t.modules.userPages.pageNotAdded : t.modules.userPages.tabNotAdded,
        description: errorMessage(failure),
        tone: "error",
      });
      setPending(false);
    });
  };

  return (
    <Modal
      isOpen
      isBusy={pending}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={
        mode === "page"
          ? t.modules.userPages.addPageTitle(module.name)
          : t.modules.userPages.addTabTitle(target?.label ?? "")
      }
      description={mode === "page" ? t.modules.userPages.addPageHint : t.modules.userPages.addTabHint}
      footer={
        <>
          <Button onPress={onClose} isDisabled={pending}>
            {t.common.cancel}
          </Button>
          <Button
            variant="primary"
            isPending={pending}
            isDisabled={!chosen || missing.length > 0}
            onPress={() => void confirm()}
          >
            {mode === "page" ? t.modules.userPages.addPageButton : t.modules.userPages.addTabButton}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <RadioButtonGroup
          label={t.modules.userPages.template}
          value={choice}
          onChange={(value) => {
            setChoice(value);
            setName(undefined);
          }}
        >
          {choices.map((candidate) => (
            <RadioButtonGroup.Option key={candidate.key} value={candidate.key} description={candidate.hint}>
              {candidate.label}
            </RadioButtonGroup.Option>
          ))}
        </RadioButtonGroup>
        <TextInput label={t.modules.userPages.name} autoComplete="off" value={shownName} onChange={setName} />
        {mode === "page" && chosen ? <IconPicker value={icon} onChange={setIcon} fallback={chosen.section} /> : null}
        {needs.map((need) => {
          const label = lookup.needOf(module.id, need)?.label ?? need;
          if (!lookup.clientOf(module.id, need))
            return (
              <Text key={need} size="meta" tone="muted">
                {t.modules.userPages.serviceNotReady(label)}
              </Text>
            );
          return (
            <AccountPicker
              key={need}
              hideLabel={false}
              options={lookup.optionsOf(module.id, need)}
              value={accounts[need] ?? ""}
              follows={follows(need)}
              label={t.modules.userPages.account(label)}
              onChange={(value) => setAccounts((current) => ({ ...current, [need]: value }))}
            />
          );
        })}
      </Stack>
    </Modal>
  );
}

/** Premier onglet d’une page qui vient d’être créée (pour lui donner un compte nouveau) : la vue est déjà à jour. */
function firstTabOf(id: string | undefined): string | undefined {
  if (!id) return undefined;
  return useShell.getState().snapshot?.sections.find((section) => section.id === id)?.pages[0]?.reference;
}

type Opened =
  | { kind: "add-page" }
  | { kind: "add-tab"; section: ResolvedSection }
  | { kind: "rename"; target: string; initial: string; what: "page" | "tab" }
  | { kind: "icon"; section: ResolvedSection };

interface RowItem {
  label: string;
  run: () => void;
  disabled?: boolean;
}

/** Menu « … » d’une page ou d’un onglet. */
function RowMenu({ label, items }: { label: string; items: RowItem[] }) {
  return (
    <DropdownMenu
      label={label}
      trigger={<IconButton icon={<MoreHorizontal size={16} aria-hidden="true" />} label={label} />}
    >
      {items.map((item) => (
        <DropdownMenu.Item key={item.label} label={item.label} isDisabled={item.disabled} onAction={item.run} />
      ))}
    </DropdownMenu>
  );
}

/** Une ligne de la liste des pages : titre et description à gauche, contrôles à droite. */
function PageLine({ title, description, children }: { title: ReactNode; description?: string; children: ReactNode }) {
  return (
    <SocleStack direction="row" gap={12} padding={{ y: 8 }}>
      <SocleStack fill gap={4}>
        {title}
        {description ? (
          <SocleText size="meta" tone="muted">
            {description}
          </SocleText>
        ) : null}
      </SocleStack>
      <SocleStack direction="row" gap={8}>
        {children}
      </SocleStack>
    </SocleStack>
  );
}

export function ModuleUserPages({
  module,
  modules,
  snapshot,
  entries,
  services,
  onEdit,
  loading,
}: {
  module: ModuleSummary;
  modules: ModuleSummary[];
  snapshot: Snapshot;
  /** Pages du menu qui viennent du module. */
  entries: ResolvedSection[];
  services: ClientsController;
  onEdit: (editing: ServiceEditing) => void;
  /** Module désactivé : ses pages ne s’affichent pas, quel que soit leur réglage. */
  disabled?: boolean;
  /** Comptes pas encore lus (ou illisibles) : ce qui s’affiche à la place des choix de compte. */
  loading?: ReactNode;
}) {
  const t = useT();
  const lookup = useLookup(services, modules, snapshot);
  const [dialog, setDialog] = useState<Opened>();
  const templates = snapshot.templates ?? [];
  const templateOf = (page: ResolvedPage) => templates.find((template) => template.reference === templateOfPage(page));
  const offered = templates.some((template) => template.module === module.id);

  const act = async (title: string, work: () => Promise<unknown>) => {
    try {
      await work();
    } catch (failure) {
      notify({ title, description: errorMessage(failure), tone: "error" });
    }
  };
  const newAccount = (tab: string, owner: string, need: string, accounts: Record<string, string>) => {
    const client = lookup.clientOf(owner, need);
    if (client) onEdit({ kind: "account", client, help: lookup.helpOf(owner, need), assign: { tab, need, accounts } });
  };
  const setAccount = (page: ResolvedPage, need: string, value: string) => {
    if (value === NEW_ACCOUNT) {
      newAccount(page.reference, page.module, need, page.accounts ?? {});
      return;
    }
    const accounts = { ...(page.accounts ?? {}) };
    if (value) accounts[need] = value;
    else delete accounts[need];
    void act(t.modules.userPages.accountNotChanged, () => userPages.configure(page.reference, { accounts }));
  };

  /** Comptes d’un onglet : un choix par besoin, ou ce qu’il manque. */
  const accountsOf = (page: ResolvedPage) => {
    const template = templateOf(page);
    const needs = choosableNeeds(template, lookup);
    if (needs.length === 0) return null;
    if (loading)
      return (
        <Text size="meta" tone="muted">
          {loading}
        </Text>
      );
    return needs.map((need) => {
      const label = lookup.needOf(page.module, need)?.label ?? need;
      const options = lookup.optionsOf(page.module, need);
      if (!lookup.clientOf(page.module, need) && options.length === 0)
        return (
          <Text key={need} size="meta" tone="muted">
            {t.modules.userPages.serviceToConfigure(label)}
          </Text>
        );
      return (
        <AccountPicker
          key={need}
          options={options}
          value={page.accounts?.[need] ?? ""}
          follows={template?.perInstance === need}
          label={t.modules.userPages.accountOf(label, page.title)}
          onChange={(value) => setAccount(page, need, value)}
        />
      );
    });
  };

  // Ranger les pages au glisser : elles prennent, dans l’ordre du menu, les places qu’occupaient celles du module.
  const items = entries.map((section) => ({ id: section.id, section }));
  const reorder = (order: string[], moved: string) =>
    applied(
      applyLayoutChange((current) => {
        const mine = new Set(order);
        const queue = [...order];
        const full = current.sections.map((section) =>
          mine.has(section.id) ? (queue.shift() ?? section.id) : section.id,
        );
        return reorderSections(current, full, moved);
      }),
    );

  return (
    <Stack gap="sm">
      {entries.length === 0 ? (
        <Text size="meta" tone="muted">
          {t.modules.userPages.noPage}
        </Text>
      ) : (
        <SortableList
          label={t.modules.userPages.pagesOf(module.name)}
          items={items}
          itemLabel={({ section }) => t.modules.userPages.pageItem(section.label)}
          onReorder={reorder}
          renderItem={({ section }, { handle, index }) => (
            <EntryRows
              section={section}
              module={module}
              first={index === 0}
              last={index === items.length - 1}
              offered={offered}
              accountsOf={accountsOf}
              onDialog={setDialog}
              act={act}
              handle={handle}
            />
          )}
        />
      )}
      {offered ? (
        <SocleStack align="start">
          <Button size="sm" onPress={() => setDialog({ kind: "add-page" })}>
            {t.modules.userPages.addPage}
          </Button>
        </SocleStack>
      ) : null}
      {dialog?.kind === "add-page" || dialog?.kind === "add-tab" ? (
        <AddDialog
          mode={dialog.kind === "add-page" ? "page" : "tab"}
          module={module}
          snapshot={snapshot}
          lookup={lookup}
          target={dialog.kind === "add-tab" ? dialog.section : undefined}
          onClose={() => setDialog(undefined)}
          onNewAccount={newAccount}
        />
      ) : null}
      {dialog?.kind === "rename" ? (
        <RenameDialog
          title={
            dialog.what === "page"
              ? t.modules.userPages.renamePage(dialog.initial)
              : t.modules.userPages.renameTab(dialog.initial)
          }
          initial={dialog.initial}
          onClose={() => setDialog(undefined)}
          onSubmit={(value) =>
            void act(t.modules.userPages.nameNotChanged, () => userPages.configure(dialog.target, { label: value }))
          }
        />
      ) : null}
      {dialog?.kind === "icon" ? (
        <IconDialog
          section={dialog.section.label}
          initial={dialog.section.iconUrl ? "" : (dialog.section.icon ?? "")}
          logo={
            snapshot.sectionTemplates?.find((known) => known.id === (dialog.section.instanceOf ?? dialog.section.id))
              ?.iconUrl
          }
          fallbackIcon={
            snapshot.sectionTemplates?.find((known) => known.id === (dialog.section.instanceOf ?? dialog.section.id))
              ?.icon
          }
          onClose={() => setDialog(undefined)}
          onSubmit={(value) =>
            void act(t.modules.userPages.iconNotChanged, () => userPages.configure(dialog.section.id, { icon: value }))
          }
        />
      ) : null}
    </Stack>
  );
}

/** Une page de l’utilisateur : sa ligne, puis ses onglets en retrait, qui se rangent au glisser entre eux. */
function EntryRows({
  section,
  module,
  first,
  last,
  offered,
  accountsOf,
  onDialog,
  act,
  handle,
}: {
  section: ResolvedSection;
  module: ModuleSummary;
  first: boolean;
  last: boolean;
  offered: boolean;
  accountsOf: (page: ResolvedPage) => ReactNode;
  onDialog: (dialog: Opened) => void;
  act: (title: string, work: () => Promise<unknown>) => Promise<void>;
  handle: ReactNode;
}) {
  const t = useT();
  const items = useMemo(() => section.pages.map((page) => ({ id: page.reference, page })), [section.pages]);
  const removable = !section.pages.some((page) => page.module !== module.id);
  // Une page à un seul onglet tient sur une ligne : l’onglet porte le même nom, le répéter dessous ferait doublon.
  const only = section.pages.length === 1 ? section.pages[0] : undefined;
  const facts = [
    section.hidden ? t.modules.userPages.pageHidden : null,
    only?.panel ? t.modules.userPages.withPanel(only.panel.title) : null,
    only?.waiting ?? null,
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <SocleStack as="section" aria-label={t.modules.userPages.page(section.label)}>
      <PageLine
        title={
          <SocleStack as="span" direction="row" gap={4}>
            {handle}
            <EntryTitle section={section} />
          </SocleStack>
        }
        description={facts || undefined}
      >
        {only ? accountsOf(only) : null}
        <RowMenu
          label={t.modules.userPages.pageActions(section.label)}
          items={[
            {
              label: t.modules.userPages.rename,
              run: () => onDialog({ kind: "rename", target: section.id, initial: section.label, what: "page" }),
            },
            { label: t.modules.userPages.changeIcon, run: () => onDialog({ kind: "icon", section }) },
            ...(offered
              ? [{ label: t.modules.userPages.addTab, run: () => onDialog({ kind: "add-tab", section }) }]
              : []),
            {
              label: section.hidden ? t.modules.userPages.show : t.modules.userPages.hide,
              run: () => void applyLayoutChange((current) => setSectionHidden(current, section.id, !section.hidden)),
            },
            {
              label: t.modules.userPages.moveUp,
              disabled: first,
              run: () => void act(t.modules.userPages.pageNotMoved, () => userPages.move(section.id, -1)),
            },
            {
              label: t.modules.userPages.moveDown,
              disabled: last,
              run: () => void act(t.modules.userPages.pageNotMoved, () => userPages.move(section.id, 1)),
            },
            ...(removable
              ? [
                  {
                    label: t.modules.userPages.removePage,
                    run: () =>
                      void act(t.modules.userPages.pageNotRemoved, async () => {
                        await userPages.remove(section.id);
                        notify({ title: t.modules.userPages.pageRemoved(section.label), tone: "success" });
                      }),
                  },
                ]
              : []),
          ]}
        />
      </PageLine>
      {only ? null : (
        <SortableList
          nested
          divided={false}
          label={t.modules.userPages.tabsOf(section.label)}
          items={items}
          itemLabel={({ page }) => t.modules.userPages.tabItem(page.title)}
          onReorder={(order, moved) =>
            applied(applyLayoutChange((current) => reorderTabs(current, section.id, order, moved)))
          }
          renderItem={({ page }, { handle, index: position }) => (
            <PageLine
              title={
                <SocleStack as="span" direction="row" gap={4}>
                  {handle}
                  <TabTitle page={page} />
                </SocleStack>
              }
              description={tabFacts(t, page) || undefined}
            >
              {accountsOf(page)}
              <RowMenu
                label={t.modules.userPages.tabActions(page.title)}
                items={[
                  {
                    label: t.modules.userPages.rename,
                    run: () => onDialog({ kind: "rename", target: page.reference, initial: page.title, what: "tab" }),
                  },
                  {
                    label: page.hidden ? t.modules.userPages.show : t.modules.userPages.hide,
                    run: () =>
                      void applyLayoutChange((current) => setPageHidden(current, page.reference, !page.hidden)),
                  },
                  {
                    label: t.modules.userPages.moveUp,
                    disabled: position === 0,
                    run: () => void act(t.modules.userPages.tabNotMoved, () => userPages.move(page.reference, -1)),
                  },
                  {
                    label: t.modules.userPages.moveDown,
                    disabled: position === section.pages.length - 1,
                    run: () => void act(t.modules.userPages.tabNotMoved, () => userPages.move(page.reference, 1)),
                  },
                  ...(page.module === module.id
                    ? [
                        {
                          label: t.modules.userPages.removeTab,
                          run: () =>
                            void act(t.modules.userPages.tabNotRemoved, async () => {
                              await userPages.remove(page.reference);
                              notify({ title: t.modules.userPages.tabRemoved(page.title), tone: "success" });
                            }),
                        },
                      ]
                    : []),
                ]}
              />
            </PageLine>
          )}
        />
      )}
    </SocleStack>
  );
}
