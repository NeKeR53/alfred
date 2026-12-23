/**
 * Réglages › Système : où vit Alfred (Windows), ce que fait Alfred quand la fenêtre se ferme et quand l’ordinateur démarre, et à quoi il sert.
 *
 * Chargement : la dernière valeur connue s’affiche, puis `background.settings` la remplace. Une valeur que le système
 * n’a pas su dire ne se montre pas choisie. Un refus du cœur rend le choix d’avant et le dit (SettingsPage, D-204).
 */
import { ChartColumn, Code, Hammer, Play, ReceiptText, ShieldCheck, Users } from "lucide-react";
import { Alert, Button, ChoiceDrawing, type SettingsSection, Stack, Text } from "socle-ui";
import { useT } from "../../../i18n";
import { AlfredIcon } from "../../../shell/AlfredIcon";
import { creationBlocked } from "../../../shell/creatorAccess";
import { listIcon } from "../../../shell/icons";
import { useShell } from "../../../shell/store";
import { startWelcome } from "../../../shell/welcome/store";
import { type BackgroundPatch, useBackgroundSettings } from "../../background/settings";
import { useProfile } from "../../profile/profile";

/** Deux choix dessinés pour un réglage vrai ou faux ; `null` : inconnu, rien n’est choisi. */
type YesNo = { label: string; yes: string; no: string };

export function useSystemRubric(): SettingsSection[] {
  const t = useT();
  const b = t.rubrics.background;
  const { settings, error, reload, update } = useBackgroundSettings();
  const profile = useProfile();
  const setProfile = useShell((state) => state.setProfile);
  const access = useShell((state) => state.creatorAccess);
  const checkAccess = useShell((state) => state.checkCreatorAccess);
  const p = t.settings.profile;
  // Déjà créateur pendant la première vérification : le choix reste tel quel jusqu’à la réponse.
  const canCreate = access?.allowed === true || profile === "creator";
  const loginError = settings?.launchAtLoginError ?? null;
  const retry = { label: t.common.retry, onPress: () => void reload() };

  const choice = (
    id: "keepOnClose" | "launchAtLogin",
    { label, yes, no }: YesNo,
    [open, closed]: ["open" | "closed", "closed" | "none"],
  ) => ({
    id,
    type: "choice" as const,
    display: "tiles" as const,
    label,
    value: settings?.[id] == null ? null : settings[id] ? "yes" : "no",
    isDisabled: settings?.[id] == null,
    options: [
      { id: "yes", label: yes, visual: <ChoiceDrawing type="window" window={open} mark={<AlfredIcon />} /> },
      { id: "no", label: no, visual: <ChoiceDrawing type="window" window={closed} /> },
    ],
    onChange: (value: string) => update({ [id]: value === "yes" }),
  });

  // Seul Windows a une barre où il peut vivre (AP-126) : ailleurs, le cœur ne donne pas ce choix.
  const homes: SettingsSection["settings"] = settings?.home
    ? [
        {
          id: "home",
          type: "choice",
          display: "tiles",
          label: b.lives,
          value: settings.home,
          options: [
            {
              id: "clock",
              label: b.byTheClock,
              visual: <ChoiceDrawing type="taskbar" mark={<AlfredIcon />} markAt="clock" />,
            },
            {
              id: "bar",
              label: b.withMyApps,
              visual: <ChoiceDrawing type="taskbar" mark={<AlfredIcon />} markAt="apps" />,
            },
          ],
          onChange: (value: string) => update({ home: value === "bar" ? "bar" : "clock" }),
        },
      ]
    : [];

  return [
    {
      id: "background",
      settings: [
        ...homes,
        choice("keepOnClose", { label: b.whenClosed, yes: b.staysThere, no: b.stops }, ["closed", "closed"]),
        choice("launchAtLogin", { label: b.whenStarting, yes: b.startsToo, no: b.byMyself }, ["open", "none"]),
      ],
      content: error ? (
        <Alert tone="danger" title={b.notRead} action={retry}>
          {error}
        </Alert>
      ) : loginError ? (
        <Alert tone="danger" title={b.loginNotRead} action={retry}>
          {loginError}
        </Alert>
      ) : undefined,
    },
    {
      id: "profile",
      settings: [
        {
          id: "profile",
          type: "choice",
          display: "tiles",
          label: p.title,
          value: profile,
          options: [
            {
              id: "user",
              label: p.user,
              visual: (
                <ChoiceDrawing
                  type="icons"
                  icons={[<ReceiptText key="a" />, <ChartColumn key="b" />, <Users key="c" />]}
                />
              ),
            },
            {
              id: "creator",
              label: p.creator,
              isDisabled: !canCreate,
              visual: (
                <ChoiceDrawing
                  type="icons"
                  icons={[<ReceiptText key="a" />, <ChartColumn key="b" />, <Hammer key="c" />, <Code key="d" />]}
                />
              ),
            },
          ],
          onChange: (value) => {
            if (value === "user" || value === "creator") setProfile(value);
          },
        },
      ],
      // Sans le droit d’écrire dans une source, le choix dit pourquoi, et se vérifie ici.
      content:
        access?.allowed === true ? undefined : (
          <Stack direction="row" gap={12} wrap>
            <Text tone="muted">{creationBlocked(access, t) ?? p.checking}</Text>
            <Button icon={listIcon(ShieldCheck)} onPress={() => void checkAccess()}>
              {p.recheck}
            </Button>
          </Stack>
        ),
    },
    {
      id: "welcome",
      content: (
        <Stack direction="row">
          <Button icon={listIcon(Play)} onPress={() => startWelcome(true)}>
            {t.rubrics.background.welcome}
          </Button>
        </Stack>
      ),
    },
  ];
}
