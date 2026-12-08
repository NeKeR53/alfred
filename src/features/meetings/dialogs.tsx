/** Fenêtres de la page Réunions : renommer, nommer un locuteur, réglages (modèles, langue, son, voix connues). */
import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Alert, Button, Checkbox, List, Modal, ProgressBar, Select, Stack, Text, TextInput, Toggle } from "socle-ui";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { api, type Models, type Settings, type Speaker } from "./api";
import { modelsStore, voicesStore } from "./store";

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Un nom à saisir : réunion ou locuteur. `remember` ajoute la case « Reconnaître cette voix ». */
export function NameDialog({
  title,
  label,
  initial,
  remember,
  onSave,
  onClose,
}: {
  title: string;
  label: string;
  initial: string;
  remember?: boolean;
  onSave: (name: string, remember: boolean) => Promise<unknown>;
  onClose: () => void;
}) {
  const [name, setName] = useState(initial);
  const [keep, setKeep] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const save = async () => {
    if (!name.trim()) return;
    setBusy(true);
    setError(undefined);
    try {
      await onSave(name.trim(), keep);
      onClose();
    } catch (failure) {
      setError(message(failure));
      setBusy(false);
    }
  };
  return (
    <Modal
      isOpen
      size="sm"
      title={title}
      isBusy={busy}
      onOpenChange={(open) => (open ? undefined : onClose())}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            Annuler
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            onPress={() => void save()}
            {...(name.trim() ? {} : { disabledReason: "Saisissez un nom." })}
          >
            Enregistrer
          </Button>
        </>
      }
    >
      <Stack gap={12}>
        <TextInput
          label={label}
          isRequired
          value={name}
          onChange={setName}
          autoFocus
          onKeyDown={(event) => {
            if (event.key === "Enter") void save();
          }}
        />
        {remember ? (
          <Checkbox
            isSelected={keep}
            onChange={setKeep}
            description="Alfred nommera cette voix tout seul dans les prochaines réunions."
          >
            Reconnaître cette voix
          </Checkbox>
        ) : null}
        {error ? <Alert tone="danger">{error}</Alert> : null}
      </Stack>
    </Modal>
  );
}

export function SpeakerDialog({
  meeting,
  speaker,
  onClose,
}: {
  meeting: string;
  speaker: Speaker;
  onClose: () => void;
}) {
  return (
    <NameDialog
      title={`Nommer ${speaker.name}`}
      label="Nom"
      initial={speaker.named ? speaker.name : ""}
      remember
      onSave={(name, remember) => api.nameSpeaker(meeting, speaker.speaker, name, remember)}
      onClose={onClose}
    />
  );
}

const LANGUAGES = [
  { id: "fr", label: "Français" },
  { id: "en", label: "Anglais" },
  { id: "de", label: "Allemand" },
  { id: "es", label: "Espagnol" },
  { id: "it", label: "Italien" },
  { id: "nl", label: "Néerlandais" },
  { id: "pt", label: "Portugais" },
];

const gigabytes = (bytes: number) => `${(bytes / 1e9).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} Go`;
const megabytes = (size: number) => `${Math.round(size)} Mo`;
const percent = (received: number | null, total: number | null) =>
  received !== null && total ? Math.round((received / total) * 100) : undefined;

function TranscriptionModel({ models }: { models: Models }) {
  const { transcription, settings } = models;
  const chosen = transcription.levels.find((level) => level.id === settings.model);
  const downloading = transcription.downloading?.level === settings.model ? transcription.downloading : null;
  const failed = transcription.error?.level === settings.model ? transcription.error.message : null;
  const download = () =>
    api
      .downloadModel(settings.model)
      .then((next) => modelsStore.set(next))
      .catch((error) => notify({ title: "Téléchargement impossible", description: message(error), tone: "error" }));
  return (
    <Stack gap={8}>
      <Select
        label="Modèle de transcription"
        isRequired
        description={chosen?.summary}
        value={settings.model}
        options={transcription.levels.map((level) => ({
          id: level.id,
          label: `${level.label}${level.installed ? "" : ` (à télécharger, ${gigabytes(level.bytes)})`}${
            level.id === transcription.recommended ? " · conseillé" : ""
          }`,
        }))}
        onChange={(model) => (model ? saveSettings({ ...settings, model }) : undefined)}
      />
      {downloading ? (
        <ProgressBar label="Téléchargement du modèle" value={percent(downloading.received, downloading.total)} />
      ) : chosen && !chosen.installed ? (
        <Stack direction="row" gap={8} align="center">
          <Text tone="muted" size="meta">
            Ce modèle n’est pas encore sur ce poste.
          </Text>
          <Button size="sm" onPress={() => void download()}>
            {`Télécharger (${gigabytes(chosen.bytes)})`}
          </Button>
        </Stack>
      ) : null}
      {failed ? <Alert tone="danger">{failed}</Alert> : null}
    </Stack>
  );
}

function DiarizationModel({ models }: { models: Models }) {
  const model = models.diarization;
  const download = () =>
    api
      .downloadDiarization()
      .then(() => modelsStore.refresh())
      .catch((error) => notify({ title: "Téléchargement impossible", description: message(error), tone: "error" }));
  return (
    <Stack gap={8}>
      <Text weight="medium">Séparation des voix</Text>
      {model.status === "ready" ? (
        <Text tone="muted" size="meta">
          Modèle installé sur ce poste.
        </Text>
      ) : model.status === "downloading" ? (
        <ProgressBar label="Téléchargement du modèle" value={percent(model.received, model.total)} />
      ) : (
        <Stack direction="row" gap={8} align="center">
          <Text tone="muted" size="meta">
            {model.status === "damaged" ? "Modèle abîmé : à télécharger de nouveau." : "Modèle pas encore installé."}
          </Text>
          <Button size="sm" onPress={() => void download()}>
            {`Télécharger (${megabytes(model.sizeMb)})`}
          </Button>
        </Stack>
      )}
      {model.error ? <Alert tone="danger">{model.error}</Alert> : null}
    </Stack>
  );
}

function saveSettings(settings: Settings) {
  const undo = modelsStore.patch((models) => ({ ...models, settings }));
  return api
    .saveSettings(settings)
    .then((next) => modelsStore.set(next))
    .catch((error) => {
      undo();
      notify({ title: "Réglage non enregistré", description: message(error), tone: "error" });
    });
}

function KnownVoices() {
  const voices = voicesStore.useStore((state) => state.data);
  const error = voicesStore.useStore((state) => state.error);
  const forget = (id: string) => {
    const undo = voicesStore.patch((list) => list.filter((voice) => voice.id !== id));
    api
      .forgetVoice(id)
      .then((next) => voicesStore.set(next))
      .catch((failure) => {
        undo();
        notify({ title: "Voix non oubliée", description: message(failure), tone: "error" });
      });
  };
  return (
    <Stack gap={8}>
      <Text weight="medium">Voix connues</Text>
      {error && !voices ? <Alert tone="danger">{error}</Alert> : null}
      {voices === undefined ? (
        error ? null : (
          <Text tone="muted" size="meta">
            Chargement des voix…
          </Text>
        )
      ) : voices.length === 0 ? (
        <Text tone="muted" size="meta">
          Aucune voix connue. Nommez un locuteur dans une réunion pour qu’Alfred le reconnaisse ensuite.
        </Text>
      ) : (
        <List
          label="Voix connues"
          dividers={false}
          selectionMode="none"
          items={voices.map((voice) => ({
            id: voice.id,
            title: voice.name,
            meta: voice.samples > 1 ? `${voice.samples} réunions` : "1 réunion",
          }))}
          itemActions={(item) => [
            {
              icon: <Trash2 size={16} aria-hidden="true" />,
              label: `Oublier ${item.title}`,
              onPress: () => forget(item.id),
            },
          ]}
        />
      )}
    </Stack>
  );
}

export function SettingsDialog({ onClose }: { onClose: () => void }) {
  useRetain(modelsStore, voicesStore);
  const models = modelsStore.useStore((state) => state.data);
  const error = modelsStore.useStore((state) => state.error);
  return (
    <Modal
      isOpen
      title="Réglages des réunions"
      description="La transcription et la séparation des voix tournent sur ce poste, ou sur le service choisi dans les réglages de l’IA."
      onOpenChange={(open) => (open ? undefined : onClose())}
      footer={<Button onPress={onClose}>Fermer</Button>}
    >
      <Stack gap={16}>
        {error ? (
          <Alert tone="danger" action={{ label: "Réessayer", onPress: () => void modelsStore.refresh() }}>
            {error}
          </Alert>
        ) : null}
        {models ? (
          <>
            <TranscriptionModel models={models} />
            <Select
              label="Langue des réunions"
              isRequired
              value={models.settings.language}
              options={LANGUAGES}
              onChange={(language) => (language ? saveSettings({ ...models.settings, language }) : undefined)}
            />
            <Toggle
              isSelected={models.settings.systemAudio}
              onChange={(systemAudio) => void saveSettings({ ...models.settings, systemAudio })}
              description="Les voix des autres participants d’une visioconférence. macOS demande l’accord la première fois."
            >
              Enregistrer aussi le son de l’ordinateur
            </Toggle>
            <DiarizationModel models={models} />
          </>
        ) : error ? null : (
          <ProgressBar label="Chargement des réglages" />
        )}
        <KnownVoices />
      </Stack>
    </Modal>
  );
}
