/**
 * Réglages › Voix › En réunion : ce que la réunion entend, par le micro virtuel (AP-13, `meetingMic.tsx`). Lu à part :
 * l’onglet s’affiche même si le reste de la voix attend ou tombe en panne. Le cœur pousse chaque changement.
 */
import { ExternalLink, Mic, Plug, Video, Volume2 } from "lucide-react";
import { Alert, Button, CopyCommand, LinkChain, type SettingsSection, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { openExternal } from "../../lib/native";
import { AlfredIcon } from "../../shell/AlfredIcon";
import type { RubricView } from "../../shell/types";
import { type MeetingMic, useMeetingMic } from "./meetingMic";
import { useVoiceRubric } from "./rubric";

/** Le micro virtuel de chaque système : son nom, son site, et la commande qui l’installe s’il y en a une. */
const VIRTUAL = {
  macos: {
    name: "BlackHole",
    site: "https://existential.audio/blackhole/",
    command: "brew install blackhole-2ch",
  },
  windows: { name: "VB-Cable", site: "https://vb-audio.com/Cable/", command: undefined },
} as const;

const virtualOf = (mic: MeetingMic | undefined) =>
  mic?.platform === "macos" || mic?.platform === "windows" ? VIRTUAL[mic.platform] : undefined;

function useMeetingSections(): SettingsSection[] {
  const { mic, error, reload, save } = useMeetingMic();
  const t = useT();
  const m = t.voice.meetingMic;

  const virtual = virtualOf(mic);
  const status = mic?.status;
  const isMissing = status?.state === "missing";
  const hasFailed = status?.state === "failed";
  const device = mic?.alfred.device ?? (status && "device" in status ? status.device : null);
  const sends = mic?.enabled ?? false;
  const speaks = mic?.alfred.enabled ?? false;
  const point = (on: boolean) => (on ? ("on" as const) : ("off" as const));
  const heard = isMissing || hasFailed ? "none" : sends && speaks ? "both" : sends ? "mic" : speaks ? "alfred" : "none";

  return [
    {
      id: "chain",
      content: (
        <LinkChain
          label={m.chain[heard]}
          isActive={status?.state === "active"}
          steps={[
            [
              { id: "mic", label: m.yourMic, icon: <Mic />, state: point(sends) },
              { id: "alfred", label: "Alfred", icon: <AlfredIcon />, state: point(speaks) },
            ],
            {
              id: "cable",
              label: isMissing || !virtual ? m.device : virtual.name,
              icon: <Plug />,
              state: isMissing ? "missing" : hasFailed ? "error" : point(Boolean(device)),
            },
            { id: "call", label: m.yourMeeting, icon: <Video /> },
          ]}
        />
      ),
    },
    // Sans micro virtuel, rien à allumer ; ce qui est resté allumé peut s’éteindre.
    ...(isMissing && !sends && !speaks
      ? []
      : [
          {
            id: "hears",
            settings: [
              {
                id: "meeting-alfred",
                type: "switch" as const,
                label: m.hears,
                icon: <Volume2 aria-hidden="true" />,
                value: speaks,
                isDisabled: !mic,
                onChange: (alfred: boolean) => save({ alfred }),
              },
              {
                id: "meeting-mic",
                type: "switch" as const,
                label: m.send,
                icon: <Mic aria-hidden="true" />,
                value: sends,
                isDisabled: !mic,
                onChange: (on: boolean) => save({ mic: on }),
              },
            ],
          },
        ]),
    ...(error
      ? [
          {
            id: "meeting-error",
            content: (
              <Alert tone="danger" title={m.notRead} action={{ label: t.common.retry, onPress: () => void reload() }}>
                {error}
              </Alert>
            ),
          },
        ]
      : []),
    ...(isMissing
      ? [
          {
            id: "meeting-install",
            content: virtual ? (
              <Stack gap={12} align="start">
                <Text as="p">{(virtual.command ? m.missing : m.missingRestart)(virtual.name)}</Text>
                <Stack direction="row" gap={12} wrap>
                  <Button
                    variant="primary"
                    icon={<ExternalLink size={16} aria-hidden="true" />}
                    onPress={() => openExternal(virtual.site)}
                  >
                    {m.site}
                  </Button>
                  {virtual.command ? <CopyCommand command={virtual.command} /> : null}
                </Stack>
              </Stack>
            ) : (
              <Alert tone="info">{m.installOther}</Alert>
            ),
          },
        ]
      : hasFailed
        ? [
            {
              id: "meeting-lost",
              content: (
                <Alert tone="danger" title={m.lostTitle}>
                  {`${status.error} ${m.lostHelp}`}
                </Alert>
              ),
            },
          ]
        : device && (sends || speaks)
          ? [{ id: "meeting-use", content: <Alert tone="info">{m.use(device)}</Alert> }]
          : []),
  ];
}

export function useMeetingTab(): RubricView {
  const { view } = useVoiceRubric();
  return view(useMeetingSections(), false);
}
