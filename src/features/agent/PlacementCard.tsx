import { type FormEvent, useMemo, useState } from "react";
import { Button, RadioButtonGroup, Select, Text as SocleText, TextInput } from "socle-ui";
import { useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { PANEL_ROLES, type PanelRole, type PlaceTarget, SECTION_COLORS } from "../../lib/types";
import { useShell } from "../../shell/store";

type Kind = PlaceTarget["kind"];

/**
 * Carte posée dans la conversation quand l’agent a une page à créer : l’utilisateur choisit où elle ira (menu,
 * onglet, panneau de droite, Réglages) et ajuste son nom. Rien n’est placé avant sa réponse.
 */
export function PlacementCard({
  payload,
  onSubmit,
  onCancel,
}: {
  payload: Record<string, unknown>;
  onSubmit: (result: { title: string; icon?: string; target: PlaceTarget }) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const p = t.agent.placement;
  const snapshot = useShell((state) => state.snapshot);
  const sections = useMemo(() => snapshot?.sections ?? [], [snapshot]);
  const hosts = useMemo(
    () => sections.flatMap((section) => section.pages.filter((page) => !page.panel).map((page) => ({ page, section }))),
    [sections],
  );
  const suggestion = (payload.suggestion ?? {}) as Partial<PlaceTarget> & Record<string, unknown>;
  const initialKind: Kind =
    suggestion.kind === "tab" && sections.length
      ? "tab"
      : suggestion.kind === "panel" && hosts.length
        ? "panel"
        : suggestion.kind === "settings"
          ? "settings"
          : "menu";
  const [kind, setKind] = useState<Kind>(initialKind);
  const [title, setTitle] = useState(String(payload.title ?? ""));
  const [label, setLabel] = useState(String(suggestion.label ?? payload.title ?? ""));
  const [icon, setIcon] = useState(String(suggestion.icon ?? payload.icon ?? ""));
  const [color, setColor] = useState(String(suggestion.color ?? "steel"));
  const [section, setSection] = useState(String(suggestion.section ?? sections[0]?.id ?? ""));
  const [host, setHost] = useState(String(suggestion.page ?? hosts[0]?.page.reference ?? ""));
  // L’usage proposé par l’agent est gardé : sans lui, le panneau retombait toujours en « détail ».
  const [role, setRole] = useState<PanelRole>(
    PANEL_ROLES.includes(suggestion.role as PanelRole) ? (suggestion.role as PanelRole) : "detail",
  );

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const target: PlaceTarget =
      kind === "menu"
        ? { kind, label: label.trim() || title.trim(), ...(icon.trim() ? { icon: icon.trim() } : {}), color }
        : kind === "tab"
          ? { kind, section }
          : kind === "panel"
            ? { kind, page: host, role }
            : { kind: "settings" };
    onSubmit({ title: title.trim(), target });
  };

  return (
    <Stack gap="sm">
      <SocleText as="h3">{p.title}</SocleText>
      <form aria-label={p.formLabel} onSubmit={submit}>
        <Stack gap="sm">
          {typeof payload.description === "string" && payload.description ? (
            <Text tone="muted" size="meta">
              {payload.description}
            </Text>
          ) : null}
          <TextInput label={p.pageTitle} value={title} onChange={setTitle} isRequired />
          <RadioButtonGroup label={p.location} value={kind} onChange={(value) => setKind(value as Kind)}>
            <RadioButtonGroup.Option value="menu">{p.menu}</RadioButtonGroup.Option>
            <RadioButtonGroup.Option value="tab" isDisabled={!sections.length}>
              {p.tab}
            </RadioButtonGroup.Option>
            <RadioButtonGroup.Option value="panel" isDisabled={!hosts.length}>
              {p.panel}
            </RadioButtonGroup.Option>
            <RadioButtonGroup.Option value="settings">{p.settings}</RadioButtonGroup.Option>
          </RadioButtonGroup>
          {kind === "menu" ? (
            <>
              <TextInput label={p.menuName} value={label} onChange={setLabel} isRequired />
              <TextInput label={p.icon} description={p.iconDescription} value={icon} onChange={setIcon} />
              <Select
                label={p.color}
                value={color}
                onChange={(value) => value && setColor(value)}
                options={SECTION_COLORS.map((name) => ({ id: name, label: p.colors[name] }))}
              />
            </>
          ) : kind === "tab" ? (
            <Select
              label={p.section}
              value={section}
              onChange={(value) => value && setSection(value)}
              options={sections.map((candidate) => ({ id: candidate.id, label: candidate.label }))}
            />
          ) : kind === "panel" ? (
            <Select
              label={p.page}
              value={host}
              onChange={(value) => value && setHost(value)}
              options={hosts.map(({ page, section: owner }) => ({
                id: page.reference,
                label: `${owner.label} · ${page.title}`,
              }))}
            />
          ) : null}
          {kind === "panel" ? (
            <Select
              label={p.panelRole}
              value={role}
              onChange={(value) => value && setRole(value as PanelRole)}
              options={PANEL_ROLES.map((id) => ({ id, label: p.panelRoles[id] }))}
            />
          ) : null}
          <Row gap="sm" justify="end">
            <Button onPress={onCancel}>{t.common.cancel}</Button>
            <Button type="submit" variant="primary" isDisabled={!title.trim()}>
              {p.submit}
            </Button>
          </Row>
        </Stack>
      </form>
    </Stack>
  );
}
