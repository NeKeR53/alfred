/**
 * Le volet « Icône » de la fiche d’un agent (AP-164, maquette A) : un champ de recherche en français dans toutes les
 * icônes Lucide, une grille, puis « Importer », « Créer » et « Logo d’une marque », et la couleur. Rien n’est
 * enregistré ici : le volet rend un choix, que la fiche garde jusqu’à « Enregistrer ».
 *
 * Chemin de chargement : ce volet et les mots de recherche (`iconWords.json`) se chargent à son ouverture ; la
 * recherche est locale. « Importer » demande au cœur un aperçu, « Créer » un appel au harnais, annulable : le volet
 * reste utilisable pendant l’attente, sa fermeture annule, une panne se dit.
 */
import { ArrowLeft, Sparkles, Stamp, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  Alert,
  Avatar,
  Button,
  FileUpload,
  type Hue,
  HuePicker,
  IconPicker,
  SearchInput,
  Spinner,
  Stack,
  Text,
  TextInput,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { searchIcons, searchWords } from "../../shell/iconSearch";
import { listIcon } from "../../shell/icons";
import type { AgentDrawing } from "./agentDrawing";
import { AGENT_ICONS, AgentIcon } from "./agentIcon";
import { drawIcon, type LookPreview, previewLook } from "./drawIcon";
import { drawingData, libraryDrawing } from "./iconLibrary";
import { THEMES, type Theme } from "./iconThemes";
import words from "./iconWords.json";

/** Ce que la fiche enregistrera. */
export type LookChoice =
  /** Une icône de la liste (`agentIcons.json`). */
  | { kind: "list"; name: string }
  /** Un dessin : une autre icône Lucide (`name`), un SVG importé ou créé. */
  | { kind: "drawing"; name?: string; data: string; glyph: AgentDrawing }
  /** Une image aux couleurs gardées. */
  | { kind: "image"; data: string }
  /** Le logo d’une marque, cherché à l’enregistrement. */
  | { kind: "brand"; brand: string };

/** Taille maximale d’une image d’agent (`section_icons::MAX_BYTES`). */
const MAX_IMAGE = 256 * 1024;
const LIMIT = 40;
const CURRENT = "current";
const NAMES = Object.keys(words);

const readDataUrl = (file: File) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error ?? new Error(file.name));
    reader.readAsDataURL(file);
  });

const choiceOf = (preview: LookPreview): LookChoice =>
  preview.glyph ? { kind: "drawing", data: preview.data, glyph: preview.glyph } : { kind: "image", data: preview.data };

const nameChoice = (name: string): LookChoice | null => {
  if (name in AGENT_ICONS) return { kind: "list", name };
  const glyph = libraryDrawing(name);
  return glyph ? { kind: "drawing", name, glyph, data: drawingData(glyph) } : null;
};

/** Le thème voisin d’une recherche : celui de ses mots, sinon celui de sa première icône. */
function themeOf(query: string, first?: string): Theme | undefined {
  const asked = searchWords(query);
  const themes = Object.keys(THEMES) as Theme[];
  return (
    themes.find((theme) => asked.some((word) => THEMES[theme].words.split(" ").includes(word))) ??
    themes.find((theme) => first && THEMES[theme].icons.split(" ").includes(first))
  );
}

type Drawing = { status: "idle" } | { status: "busy" } | { status: "error"; error: string };

export default function AgentIconPanel({
  agentName,
  value,
  current,
  hue,
  onHue,
  onChoose,
  onDone,
}: {
  agentName: string;
  /** Nom de l’icône choisie, ou rien pour un dessin ou une image. */
  value?: string;
  /** Le dessin de l’agent, à montrer quand il ne porte pas de nom. */
  current?: AgentDrawing;
  hue: Hue | null;
  onHue: (hue: Hue) => void;
  onChoose: (choice: LookChoice) => void;
  /** Ferme le volet. */
  onDone: () => void;
}) {
  const t = useT();
  const f = t.roster.form;
  const look = f.look;
  const labels: Record<string, string> = f.icons;
  const [view, setView] = useState<"search" | "import" | "brand" | "create">("search");
  const [query, setQuery] = useState("");
  const [brand, setBrand] = useState("");
  const [error, setError] = useState<string>();
  const [description, setDescription] = useState("");
  const [drawing, setDrawing] = useState<Drawing>({ status: "idle" });
  const [proposal, setProposal] = useState<LookPreview & { glyph: AgentDrawing }>();
  const abort = useRef<AbortController>(undefined);
  useEffect(() => () => abort.current?.abort(), []);

  const asked = query.trim();
  const found = asked ? searchIcons(asked, NAMES, words).slice(0, LIMIT) : Object.keys(AGENT_ICONS);
  const theme = asked ? themeOf(asked, found[0]) : undefined;
  const near = theme
    ? THEMES[theme].icons.split(" ").filter((name) => !found.includes(name) && NAMES.includes(name))
    : [];

  const option = (name: string) => ({
    value: name,
    label: labels[name] ?? name,
    icon: <AgentIcon id="" icon={name} glyph={name in AGENT_ICONS ? null : libraryDrawing(name)} size={18} />,
  });
  // Son dessin, en tête tant qu’on ne cherche pas : la liste d’office ne le contient pas.
  const own = current && !(value && value in AGENT_ICONS) ? (value ?? CURRENT) : undefined;
  const options = [
    ...(!asked && current && own
      ? [{ value: own, label: look.current, icon: <AgentIcon id="" glyph={current} size={18} /> }]
      : []),
    ...found.map(option),
  ];
  const selected = value ?? own ?? null;
  const pick = (name: string) => {
    const choice = name === CURRENT ? null : nameChoice(name);
    if (choice) onChoose(choice);
  };

  const importFile = async (file: File) => {
    setError(undefined);
    try {
      onChoose(choiceOf(await previewLook({ data: await readDataUrl(file) })));
      setView("search");
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  const create = async (text: string) => {
    abort.current?.abort();
    const controller = new AbortController();
    abort.current = controller;
    setProposal(undefined);
    setDrawing({ status: "busy" });
    try {
      const drawn = await drawIcon(text, controller.signal, look.notADrawing);
      setProposal(drawn);
      setDrawing({ status: "idle" });
    } catch (failure) {
      if (!controller.signal.aborted) setDrawing({ status: "error", error: errorMessage(failure) });
    }
  };
  const cancel = () => {
    abort.current?.abort();
    setDrawing({ status: "idle" });
  };

  const back = (
    <Stack direction="row">
      <Button size="sm" variant="subtle" icon={listIcon(ArrowLeft)} onPress={() => setView("search")}>
        {look.back}
      </Button>
    </Stack>
  );

  if (view === "import") {
    return (
      <Stack gap={12}>
        {back}
        {error ? (
          <Alert tone="danger" announce>
            {error}
          </Alert>
        ) : null}
        <FileUpload
          label={look.import}
          hideLabel
          isRequired
          accept={[".svg", ".png", ".webp", ".ico"]}
          maxSize={MAX_IMAGE}
          onAdd={(files) => {
            const file = files[0];
            if (file) void importFile(file);
          }}
        />
      </Stack>
    );
  }

  if (view === "brand") {
    const use = () => {
      if (!brand.trim()) return;
      onChoose({ kind: "brand", brand: brand.trim() });
      onDone();
    };
    return (
      <Stack gap={12}>
        {back}
        <form
          onSubmit={(event) => {
            event.preventDefault();
            use();
          }}
        >
          <Stack gap={12}>
            <TextInput label={f.brand} autoFocus value={brand} onChange={setBrand} description={f.brandHelp} />
            <Stack direction="row" justify="end">
              <Button type="submit" isDisabled={!brand.trim()}>
                {look.useBrand}
              </Button>
            </Stack>
          </Stack>
        </form>
      </Stack>
    );
  }

  if (view === "create") {
    const busy = drawing.status === "busy";
    return (
      <Stack gap={12}>
        {back}
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (description.trim() && !busy) void create(description.trim());
          }}
        >
          <Stack gap={12}>
            <TextInput label={look.describe} autoFocus value={description} onChange={setDescription} />
            {drawing.status === "error" ? (
              <Alert tone="danger" announce>
                {look.drawFailed(drawing.error)}
              </Alert>
            ) : null}
            {busy ? (
              <Stack direction="row" gap={8} align="center" justify="between">
                <Stack direction="row" gap={8} align="center">
                  <Spinner label={look.drawing} />
                  <Text tone="muted">{look.drawing}</Text>
                </Stack>
                <Button onPress={cancel}>{f.cancel}</Button>
              </Stack>
            ) : proposal ? (
              <Stack direction="row" gap={12} align="center">
                <Avatar
                  isAgent
                  name={look.proposal}
                  size="lg"
                  icon={<AgentIcon id="" glyph={proposal.glyph} size={20} />}
                  {...(hue ? { hue } : {})}
                />
                <Button
                  variant="primary"
                  onPress={() => {
                    onChoose(choiceOf(proposal));
                    onDone();
                  }}
                >
                  {look.keep}
                </Button>
                <Button isDisabled={!description.trim()} onPress={() => void create(description.trim())}>
                  {look.again}
                </Button>
              </Stack>
            ) : (
              <Stack direction="row" justify="end">
                <Button type="submit" variant="primary" isDisabled={!description.trim()}>
                  {look.create}
                </Button>
              </Stack>
            )}
          </Stack>
        </form>
      </Stack>
    );
  }

  return (
    <Stack gap={12}>
      {/* Entrée prend la première icône trouvée, sans attendre le délai de la recherche. */}
      <form
        onSubmit={(event) => event.preventDefault()}
        onKeyDownCapture={(event) => {
          if (event.key !== "Enter" || !(event.target instanceof HTMLInputElement)) return;
          event.preventDefault();
          const [first] = searchIcons(event.target.value, NAMES, words);
          if (!first) return;
          pick(first);
          onDone();
        }}
      >
        <SearchInput label={look.search} onChange={(criteria) => setQuery(criteria.text)} />
      </form>
      {options.length ? (
        <Stack gap={4}>
          {asked ? (
            <Text size="meta" tone="muted">
              {asked.charAt(0).toUpperCase() + asked.slice(1)}
            </Text>
          ) : null}
          <IconPicker label={asked || f.icon} hideLabel options={options} value={selected} onChange={pick} />
        </Stack>
      ) : (
        <Text size="meta" tone="muted">
          {look.none}
        </Text>
      )}
      {theme && near.length ? (
        <Stack gap={4}>
          <Text size="meta" tone="muted">
            {look.near(look.themes[theme])}
          </Text>
          <IconPicker
            label={look.near(look.themes[theme])}
            hideLabel
            options={near.map(option)}
            value={selected}
            onChange={pick}
          />
        </Stack>
      ) : null}
      <Stack direction="row" gap={8} wrap>
        <Button icon={listIcon(Upload)} onPress={() => setView("import")}>
          {look.import}
        </Button>
        <Button
          icon={listIcon(Sparkles)}
          onPress={() => {
            if (drawing.status !== "busy" && !proposal) setDescription(asked || agentName);
            setView("create");
          }}
        >
          {asked ? look.createNamed(asked) : look.create}
        </Button>
        <Button icon={listIcon(Stamp)} onPress={() => setView("brand")}>
          {look.brandLogo}
        </Button>
      </Stack>
      <HuePicker label={f.hue} size="sm" value={hue} onChange={onHue} />
    </Stack>
  );
}
