import { useCallback, useEffect, useState } from "react";
import { Alert, type SettingsSection, useConfirm, useOpenForm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";

export interface ModelSource {
  /** Adresse effectivement utilisée. */
  endpoint: string;
  host: string;
  /** D’où elle vient : le réglage d’Alfred, la variable `HF_ENDPOINT`, ou Hugging Face par défaut. */
  origin: "setting" | "env" | "default";
  /** Adresse saisie dans Alfred, s’il y en a une. */
  custom: string | null;
  /** Un jeton est rangé dans le trousseau pour cette adresse (jamais sa valeur). */
  hasToken: boolean;
  envEndpoint: boolean;
  envToken: boolean;
  loginToken: boolean;
  cacheDir: string;
}

const HUGGING_FACE = "huggingface";
const CUSTOM = "custom";

export function describeSource(source: ModelSource): string {
  const s = messages().aiModels.source;
  const where =
    source.origin === "setting"
      ? s.setHere(source.host, source.hasToken)
      : source.origin === "env"
        ? s.fromVariable(source.host)
        : "Hugging Face (huggingface.co).";
  return `${where} ${s.cache(source.cacheDir)}`;
}

const normalize = (address: string) => address.trim().replace(/\/+$/, "");

/**
 * D’où viennent les modèles locaux (recherche par le sens, décisions) : Hugging Face, ou le miroir de l’entreprise
 * (Artifactory…), avec un jeton facultatif rangé dans le trousseau. `edit` ouvre le formulaire en modale, sur l’origine
 * demandée ; `leaveMirror` y revient sans formulaire.
 */
export function useModelSource() {
  const [source, setSource] = useLastKnown<ModelSource | undefined>("modeles/source", undefined);
  const [error, setError] = useState<string>();
  const openForm = useOpenForm();
  const confirm = useConfirm();

  const load = useCallback(async () => {
    try {
      setSource(await invoke<ModelSource>("models.source"));
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setSource]);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async (args: { endpoint: string | null; token?: string | null }) => {
    setSource(await invoke<ModelSource>("models.setSource", args));
    notify({ title: messages().aiModels.source.saved, tone: "success" });
  };

  const edit = async (origin?: string) => {
    if (!source) return;
    const s = messages().aiModels.source;
    await openForm({
      title: s.title,
      description: source.envEndpoint ? s.variableApplies : undefined,
      submitLabel: s.save,
      initialValues: {
        origin: origin ?? (source.custom ? CUSTOM : HUGGING_FACE),
        endpoint: source.custom ?? "",
        token: "",
      },
      fields: [
        {
          name: "origin",
          type: "select",
          label: s.origin,
          isRequired: true,
          options: [
            { id: HUGGING_FACE, label: "Hugging Face (huggingface.co)" },
            { id: CUSTOM, label: s.mirror },
          ],
        },
        {
          name: "endpoint",
          label: s.address,
          type: "url",
          placeholder: "https://",
          autoComplete: "off",
          description: s.addressHelp,
          validate: (value, values) =>
            values.origin === CUSTOM && !/^https?:\/\/\S+$/i.test(value.trim()) ? s.addressInvalid : null,
        },
        {
          name: "token",
          label: s.token,
          type: "password",
          autoComplete: "new-password",
          description: source.hasToken ? s.tokenKept : s.tokenHelp,
        },
      ],
      onSubmit: async (values) => {
        const address = normalize(String(values.endpoint ?? ""));
        const token = String(values.token ?? "");
        // Changer d’adresse sans ressaisir le jeton l’efface : il allait avec l’ancienne.
        const keepsToken = source.hasToken && address === (source.custom ?? "");
        await save(
          values.origin !== CUSTOM
            ? { endpoint: null, token: null }
            : token
              ? { endpoint: address, token }
              : keepsToken
                ? { endpoint: address }
                : { endpoint: address, token: null },
        );
      },
    });
  };

  /** Revient à Hugging Face. Le jeton rangé part avec l’adresse : un geste sans retour, donc confirmé. */
  const leaveMirror = async () => {
    if (!source?.custom) return;
    const s = messages().aiModels.source;
    if (
      source.hasToken &&
      !(await confirm({ title: s.leaveTitle(source.host), message: s.leaveMessage, confirmLabel: s.leave }))
    )
      return;
    await save({ endpoint: null, token: null });
  };

  return { source, error, reload: load, edit, leaveMirror };
}

/** Section « Les modèles d’ici viennent de » : Hugging Face, ou une autre adresse et son jeton. */
export function useModelSourceSections(): SettingsSection[] {
  const { source, error, edit, leaveMirror } = useModelSource();
  // L’origine demandée, tant que le geste n’est pas fini : y renoncer remontre l’origine réelle.
  const [wanted, setWanted] = useState<string>();
  const t = useT().aiModels;
  const s = t.source;
  const change = (origin: string) => {
    setWanted(origin);
    void (origin === CUSTOM ? edit(CUSTOM) : leaveMirror())
      .catch((failure) => notify({ title: t.notSaved, description: errorMessage(failure), tone: "error" }))
      .finally(() => setWanted(undefined));
  };
  return [
    {
      id: "source",
      settings: source
        ? [
            {
              id: "source",
              type: "choice",
              display: "segments",
              label: s.from,
              ...(source.origin === "env" ? { description: s.fromVariable(source.host) } : {}),
              value: wanted ?? (source.custom ? CUSTOM : HUGGING_FACE),
              options: [
                { id: HUGGING_FACE, label: "Hugging Face" },
                { id: CUSTOM, label: s.other },
              ],
              onChange: change,
            },
            ...(source.custom
              ? [
                  {
                    id: "mirror",
                    type: "item" as const,
                    label: source.host,
                    description: source.hasToken ? s.withToken : s.withoutToken,
                    actions: [{ id: "edit", label: s.change, primary: true, onPress: () => edit() }],
                  },
                ]
              : []),
          ]
        : [],
      isLoading: !source && !error,
      content: error ? (
        <Alert tone="danger" title={s.readFailed}>
          {error}
        </Alert>
      ) : undefined,
    },
  ];
}
