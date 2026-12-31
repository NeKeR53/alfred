/**
 * Réglages › Menu : le vrai menu, à prendre en main. À gauche ce qu’il montre, dans son ordre ; à droite ce qui est
 * masqué. Chaque ligne se tire, change d’icône et de nom sur place, montre ses onglets, se masque ou revient. Tout vient
 * du snapshot de l’espace, déjà en mémoire ; un geste se voit tout de suite et revient si le cœur le refuse.
 */
import { ChevronDown, ChevronRight, Eye, EyeOff, Package, SquareArrowOutUpRight } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Button, EmptyState, IconButton, InlineEdit, type SettingsSection, SortableList, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import type { ModuleSummary, ResolvedPage, ResolvedSection, Snapshot } from "../../lib/types";
import { isImageIcon, SectionIcon } from "../../shell/icons";
import { moduleHue } from "../../shell/moduleTile";
import {
  findSection,
  isModuleHidden,
  isTabHidden,
  pagesOf,
  renamePage,
  renameSection,
  reorderSections,
  reorderTabs,
  SETTINGS_SECTION,
  setPageHidden,
  setSectionHidden,
  setSectionIcon,
} from "../../shell/navigationLayout";
import { openModules } from "../../shell/openModules";
import { openSettings } from "../../shell/openSettings";
import { useShell } from "../../shell/store";
import { applyLayoutChange, IconDialog } from "./navigationEditing";

/** Un nom vidé rend celui du module ; au-delà, il ne tient plus dans le menu. */
const NAME_MAX = 120;

/** Module désactivé qui emporte la section : il se réactive seulement dans sa fiche, où la ligne mène. */
const disabledModule = (snapshot: Snapshot, module: string): ModuleSummary | undefined =>
  isModuleHidden(snapshot, module) ? snapshot.modules.find((candidate) => candidate.id === module) : undefined;

/** Une section d’une seule page tient sur une ligne : la section et sa page s’affichent et se masquent ensemble. */
const onlyPage = (section: ResolvedSection) => (section.pages.length === 1 ? section.pages[0] : undefined);
const isHidden = (section: ResolvedSection) => section.hidden || Boolean(onlyPage(section)?.hidden);

/** L’ordre complet : une section masquée garde sa place, et la retrouve quand elle revient dans le menu. */
function withHidden(snapshot: Snapshot, shown: string[]): string[] {
  const next = shown.values();
  const moved = new Set(shown);
  return snapshot.sections.map(({ id }) => (moved.has(id) ? (next.next().value ?? id) : id));
}

function showSection(section: ResolvedSection, shown: boolean) {
  void applyLayoutChange((current) => setSectionHidden(current, section.id, !shown));
  const only = onlyPage(section);
  if (shown && only?.hidden) void applyLayoutChange((current) => setPageHidden(current, only.reference, false));
}

const showPage = (page: ResolvedPage, shown: boolean) =>
  void applyLayoutChange((current) => setPageHidden(current, page.reference, !shown));

/** Le nom sur place, puis les boutons de la ligne. */
function NamedLine({
  start,
  name,
  onRename,
  note,
  children,
}: {
  start?: ReactNode;
  name: string;
  onRename: (name: string) => void;
  note?: string;
  children: ReactNode;
}) {
  const t = useT();
  return (
    <Stack direction="row" gap={8} justify="between">
      <Stack direction="row" gap={8}>
        {start}
        <Stack>
          <InlineEdit value={name} label={t.navigationSettings.nameOf(name)} maxLength={NAME_MAX} onSave={onRename} />
          {note ? (
            <Text size="meta" tone="muted" truncate>
              {note}
            </Text>
          ) : null}
        </Stack>
      </Stack>
      <Stack direction="row" gap={8}>
        {children}
      </Stack>
    </Stack>
  );
}

function EyeButton({ name, shown, onChange }: { name: string; shown: boolean; onChange: (shown: boolean) => void }) {
  const t = useT();
  return (
    <IconButton
      icon={shown ? <Eye size={16} aria-hidden="true" /> : <EyeOff size={16} aria-hidden="true" />}
      label={shown ? t.navigationSettings.hide(name) : t.navigationSettings.show(name)}
      onPress={() => onChange(!shown)}
    />
  );
}

/** Les onglets d’une section, dépliés sous sa ligne. */
function SectionTabs({ snapshot, section }: { snapshot: Snapshot; section: ResolvedSection }) {
  const t = useT();
  return (
    <SortableList
      nested
      divided={false}
      label={t.navigationSettings.tabsTitle(section.label)}
      items={section.pages.map((page) => ({ id: page.reference, page }))}
      itemLabel={({ page }) => page.title}
      onReorder={(order, moved) => void applyLayoutChange((current) => reorderTabs(current, section.id, order, moved))}
      renderItem={({ page }, { handle }) => (
        <NamedLine
          start={handle}
          name={page.title}
          onRename={(name) => void applyLayoutChange((current) => renamePage(current, page.reference, name))}
        >
          <EyeButton
            name={page.title}
            shown={!isTabHidden(snapshot, page)}
            onChange={(shown) => showPage(page, shown)}
          />
        </NamedLine>
      )}
    />
  );
}

/** Une ligne du menu : poignée, icône, nom, onglets, œil. */
function SectionLine({
  snapshot,
  section,
  handle,
  isOpen,
  onOpen,
  onIcon,
}: {
  snapshot: Snapshot;
  section: ResolvedSection;
  handle?: ReactNode;
  isOpen: boolean;
  onOpen: (id: string) => void;
  onIcon: (id: string) => void;
}) {
  const t = useT();
  const owner = disabledModule(snapshot, section.module);
  const { label } = section;
  return (
    <Stack>
      <NamedLine
        start={
          <>
            {handle}
            <IconButton
              icon={<SectionIcon section={section} size={16} />}
              // Un logo garde ses propres couleurs.
              {...(section.iconUrl ? {} : { hue: moduleHue(section.module ?? section.id, section.color) })}
              label={t.navigationSettings.iconOf(label)}
              onPress={() => onIcon(section.id)}
            />
          </>
        }
        name={label}
        note={owner ? t.navigationSettings.moduleDisabled(owner.name || owner.id) : undefined}
        onRename={(name) => void applyLayoutChange((current) => renameSection(current, section.id, name))}
      >
        {section.pages.length > 1 ? (
          <IconButton
            icon={isOpen ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
            label={isOpen ? t.navigationSettings.closeTabs(label) : t.navigationSettings.openTabs(label)}
            onPress={() => onOpen(section.id)}
          />
        ) : null}
        {owner ? (
          <IconButton
            icon={<SquareArrowOutUpRight size={16} aria-hidden="true" />}
            label={t.navigationSettings.openModule(owner.name || owner.id)}
            onPress={() => openModules({ module: owner.id })}
          />
        ) : (
          <EyeButton name={label} shown={!isHidden(section)} onChange={(shown) => showSection(section, shown)} />
        )}
      </NamedLine>
      {isOpen && section.pages.length > 1 ? <SectionTabs snapshot={snapshot} section={section} /> : null}
    </Stack>
  );
}

function SectionIconDialog({ section, onClose }: { section: ResolvedSection; onClose: () => void }) {
  return (
    <IconDialog
      section={section.label}
      initial={isImageIcon(section.icon) ? "" : (section.icon ?? "")}
      logo={section.iconUrl}
      onSubmit={(value) => {
        // « Par défaut » garde le logo en place : rien à enregistrer.
        if (value === "" && isImageIcon(section.icon)) return;
        void applyLayoutChange((current) => setSectionIcon(current, section.id, value));
      }}
      onClose={onClose}
    />
  );
}

export function useNavigationSections(): SettingsSection[] {
  const t = useT();
  const text = t.navigationSettings;
  const snapshot = useShell((state) => state.snapshot);
  const [open, setOpen] = useState<string[]>([]);
  const [iconOf, setIconOf] = useState<string>();
  if (!snapshot) return [];

  const shown = snapshot.sections.filter((section) => !isHidden(section));
  const hidden = snapshot.sections.filter(isHidden);
  // Une page placée dans les Réglages puis masquée ne se retrouve qu’ici.
  const hiddenPages = pagesOf(snapshot, SETTINGS_SECTION).filter((page) => isTabHidden(snapshot, page));
  if (!snapshot.sections.length && !hiddenPages.length)
    return [
      {
        id: "sections",
        content: (
          <EmptyState
            title={text.empty}
            action={
              <Button variant="primary" icon={<Package size={16} />} onPress={() => openSettings("modules:decouvrir")}>
                {text.chooseModule}
              </Button>
            }
          />
        ),
      },
    ];

  const toggle = (id: string) =>
    setOpen((current) => (current.includes(id) ? current.filter((one) => one !== id) : [...current, id]));
  const line = (section: ResolvedSection, handle?: ReactNode) => (
    <SectionLine
      snapshot={snapshot}
      section={section}
      handle={handle}
      isOpen={open.includes(section.id)}
      onOpen={toggle}
      onIcon={setIconOf}
    />
  );
  const edited = iconOf ? findSection(snapshot, iconOf) : undefined;

  return [
    {
      id: "sections",
      title: text.shownTitle,
      width: "half",
      emptyMessage: shown.length ? undefined : text.allHidden,
      content: (
        <>
          {shown.length ? (
            <SortableList
              label={text.shownTitle}
              items={shown}
              itemLabel={(section) => section.label}
              onReorder={(order, moved) =>
                void applyLayoutChange((current) => reorderSections(current, withHidden(current, order), moved))
              }
              renderItem={(section, { handle }) => line(section, handle)}
            />
          ) : null}
          {edited ? <SectionIconDialog section={edited} onClose={() => setIconOf(undefined)} /> : null}
        </>
      ),
    },
    {
      id: "hidden",
      title: text.hiddenTitle,
      width: "half",
      emptyMessage: hidden.length + hiddenPages.length ? undefined : text.nothingHidden,
      content:
        hidden.length + hiddenPages.length ? (
          <Stack divided>
            {hidden.map((section) => (
              <Stack key={section.id}>{line(section)}</Stack>
            ))}
            {hiddenPages.map((page) => (
              <NamedLine
                key={page.reference}
                name={page.title}
                note={text.inSettings}
                onRename={(name) => void applyLayoutChange((current) => renamePage(current, page.reference, name))}
              >
                <EyeButton name={page.title} shown={false} onChange={(visible) => showPage(page, visible)} />
              </NamedLine>
            ))}
          </Stack>
        ) : undefined,
    },
  ];
}
