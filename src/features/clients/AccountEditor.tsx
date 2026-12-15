/**
 * Un compte chez un service, du point de vue de l’utilisateur : ses identifiants, et rien d’autre.
 *
 * La façon de se connecter (adresse du service, type d’authentification, en-têtes, chemin de test) est décrite par
 * le module, donc par l’agent : l’utilisateur ne la voit ni ne la change. Il ne donne que ce qui lui est propre :
 * l’adresse de son compte quand le service n’en a pas une fixe, la façon de se connecter quand le module en propose
 * plusieurs, et son identifiant, son mot de passe ou son jeton. Le nom et l’identifiant technique du compte, comme
 * l’entrée du coffre qui garde le secret, se déduisent seuls.
 */
import { type FormEvent, useEffect, useState } from "react";
import { Accordion, Alert, Button, Checkbox, Select, TextArea, TextInput } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { notify } from "../../shell/notifications";
import { errorMessage, listVault, saveVaultEntry, type VaultEntry, type VaultKind } from "../vault/api";
import {
  AUTH_TYPES,
  type AuthType,
  type ClientConfig,
  type ClientInstanceConfig,
  type ClientInstanceItem,
  type ClientItem,
  methodLabel,
  saveInstance,
} from "./api";
import { ParamFields, paramErrors, paramValues } from "./ParamFields";

const SECURE_URL = /^https:\/\/[^\s/?#]+[^\s?#]*$/i;
const LOCAL_URL = /^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(:\d+)?(\/[^\s?#]*)?$/i;

/** Adresse en https:// (ou locale), sans paramètres ni ancre ; pour un service joint par un outil (broker MQTT),
 * une adresse de l’un de ses schémas (`mqtt://hote:1883`). */
export function urlError(value: string, missing: string, schemes: string[] = []): string | undefined {
  const text = value.trim();
  if (!text) return missing;
  if (schemes.length) {
    const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(text)?.[1]?.toLowerCase();
    const shaped = /^[a-z][a-z0-9+.-]*:\/\/[^\s/?#@]+(\/[^\s?#]*)?$/i.test(text);
    return scheme && schemes.includes(scheme) && shaped ? undefined : toolUrlInvalid(schemes);
  }
  return SECURE_URL.test(text) || LOCAL_URL.test(text) ? undefined : messages().clients.urlInvalid;
}

const toolUrlInvalid = (schemes: string[]) =>
  messages().clients.urlInvalidTool(schemes.map((scheme) => `${scheme}://`).join(", "));

/** Ce que l’utilisateur saisit, selon la façon de se connecter. */
interface Fields {
  /** Champ visible (non secret), rangé à part du secret. */
  login?: { name: string; label: string; missing: string };
  secret?: { name: string; label: string; required: boolean; missing: string };
}

function fieldsOf(type: AuthType | undefined): Fields {
  const t = messages().clients.fields;
  switch (type) {
    case "bearer":
      return { secret: { name: "value", label: t.token, required: true, missing: t.tokenMissing } };
    case "apiKey":
      return { secret: { name: "value", label: t.apiKey, required: true, missing: t.apiKeyMissing } };
    case "basic":
    case "session":
      return {
        login: { name: "username", label: t.login, missing: t.loginMissing },
        secret: { name: "password", label: t.password, required: true, missing: t.passwordMissing },
      };
    case "secretUrl":
      return { secret: { name: "value", label: t.secretUrl, required: true, missing: t.secretUrlMissing } };
    case "oauth2":
      return {
        login: { name: "clientId", label: t.clientId, missing: t.clientIdMissing },
        secret: { name: "clientSecret", label: t.clientSecretOptional, required: false, missing: "" },
      };
    case "clientCredentials":
      return {
        login: { name: "clientId", label: t.clientId, missing: t.clientIdMissing },
        secret: { name: "clientSecret", label: t.clientSecret, required: true, missing: t.clientSecretMissing },
      };
    default:
      return {};
  }
}

const vaultKindOf = (type: AuthType | undefined): VaultKind | undefined =>
  AUTH_TYPES.find((item) => item.type === type)?.vaultKind;

/** Identifiant libre pour un nouveau compte : « compte », puis « compte-2 »… */
function freeInstanceId(client: ClientItem): string {
  for (let index = 1; ; index += 1) {
    const id = index === 1 ? "compte" : `compte-${index}`;
    if (!client.instances.some((instance) => instance.id === id)) return id;
  }
}

/** Nom d’un nouveau compte, déduit de ce que l’utilisateur a saisi. */
function accountName(client: ClientItem, login: string, url: string): string {
  if (login.trim()) return login.trim();
  try {
    if (url.trim()) return new URL(url.trim()).host;
  } catch {
    // Adresse illisible : le nom par défaut suffit.
  }
  const t = messages().clients;
  return client.instances.length === 0 ? t.mainAccount : t.nthAccount(client.instances.length + 1);
}

/** Ce qu’un service à une seule adresse enregistre, repris de sa vue. */
export function configOf(client: ClientItem): ClientConfig {
  return {
    id: client.id,
    label: client.label,
    baseUrl: client.baseUrl,
    auth: client.auth,
    headers: client.headers,
    testPath: client.testPath,
    ...(client.schemes?.length ? { schemes: client.schemes } : {}),
  };
}

/** En-têtes saisis un par ligne, « Nom: valeur ». */
function parseHeaders(text: string): { headers: Record<string, string>; error?: string } {
  const headers: Record<string, string> = {};
  for (const line of text
    .split("\n")
    .map((item) => item.trim())
    .filter(Boolean)) {
    const at = line.indexOf(":");
    const name = at > 0 ? line.slice(0, at).trim() : "";
    if (!name || !/^[A-Za-z0-9!#$%&'*+.^_`|~-]+$/.test(name)) {
      return { headers, error: messages().clients.headerLine(line) };
    }
    headers[name] = line.slice(at + 1).trim();
  }
  return { headers };
}

const headersText = (headers: Record<string, string> | undefined) =>
  Object.entries(headers ?? {})
    .map(([name, value]) => `${name}: ${value}`)
    .join("\n");

type Errors = Partial<Record<"url" | "login" | "secret" | "headers", string>> & {
  params?: Record<string, string>;
};

/**
 * Titre et phrase de la section qui porte le formulaire (`SettingsSection` de Socle) : « Ajouter un compte Jira »
 * pour un ajout, « Votre compte Jira » sinon.
 */
export function accountEditorHeading(
  client: ClientItem,
  initial: ClientInstanceItem | undefined,
): { title: string; description: string } {
  const adding = !client.simple && !initial;
  const t = messages().clients;
  return {
    title: adding ? t.addAccountTitle(client.label) : t.yourAccountTitle(client.label),
    description: t.editorDescription,
  };
}

/** Formulaire du compte. Son titre est celui de la section qui le porte (`accountEditorHeading`). */
export function AccountEditor({
  client,
  initial,
  help,
  redirectUri,
  created = false,
  onCancel,
  onSaved,
}: {
  client: ClientItem;
  /** Compte à modifier ; absent pour un ajout. Le compte d’un service à une seule adresse est toujours modifié. */
  initial?: ClientInstanceItem;
  /** Aide du module : où trouver la clé, quel compte utiliser. */
  help?: string;
  redirectUri: string | null;
  /** Le compte vient d’être ajouté : le bouton de sortie devient « Terminer ». */
  created?: boolean;
  onCancel: () => void;
  /** `created` : le compte est nouveau ; `saved`, le service tel qu’il est maintenant. */
  onSaved: (result: { saved: ClientItem; instance: string; created: boolean }) => void;
}) {
  const t = useT();
  const simple = client.simple;
  const editing = simple ? client.instances[0] : initial;
  const [method, setMethod] = useState(editing?.method ?? client.methods[0]?.id ?? "");
  const [url, setUrl] = useState(simple ? "" : (initial?.url ?? ""));
  const [login, setLogin] = useState("");
  const [secret, setSecret] = useState("");
  const [headers, setHeaders] = useState(headersText(editing?.headers));
  const [insecureTls, setInsecureTls] = useState(Boolean(editing?.insecureTls));
  const [params, setParams] = useState<Record<string, string>>(editing?.params ?? {});
  const [entries, setEntries] = useState<VaultEntry[]>();
  const [errors, setErrors] = useState<Errors>({});
  const [pending, setPending] = useState(false);

  const type: AuthType | undefined = simple
    ? client.auth?.type
    : client.methods.find((known) => known.id === method)?.type;
  const kind = vaultKindOf(type);
  const fields = fieldsOf(type);
  const declaredParams = simple ? undefined : client.methods.find((known) => known.id === method)?.params;
  const secretId = simple ? client.auth?.secret : editing?.secret;
  const stored = entries?.find((entry) => entry.id === secretId && entry.kind === kind);

  useEffect(() => {
    void listVault()
      .then(setEntries)
      // Coffre non lu : on ne sait pas si un secret est enregistré ; le formulaire ne dit pas qu’il n’y en a pas.
      .catch((failure: unknown) =>
        notify({
          title: messages().vault.unreadable,
          description: failure instanceof Error ? failure.message : String(failure),
          tone: "error",
          dedupeKey: "coffre:lecture",
        }),
      );
  }, []);
  // L’identifiant déjà enregistré se montre ; le secret, jamais (Alfred ne le renvoie pas).
  const loginField = fields.login?.name;
  useEffect(() => {
    // Un identifiant déjà tapé n’est pas remplacé par celui qui arrive.
    if (stored && loginField) setLogin((typed) => typed || (stored.meta[loginField] ?? ""));
  }, [stored, loginField]);

  /** L’adresse du compte ne se demande que si le module n’en fixe pas une. */
  const askUrl = !simple && (!client.baseUrl || Boolean(initial?.url));
  const keepsSecret = Boolean(stored?.hasSecret);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const next: Errors = {
      url: !askUrl
        ? undefined
        : url.trim()
          ? urlError(url, "", client.schemes)
          : client.baseUrl
            ? undefined
            : t.clients.urlMissing,
      login: fields.login && !login.trim() ? fields.login.missing : undefined,
      secret: fields.secret?.required && !secret && !keepsSecret ? fields.secret.missing : undefined,
      headers: parseHeaders(headers).error,
    };
    const missingParams = paramErrors(declaredParams, params);
    if (Object.keys(missingParams).length > 0) next.params = missingParams;
    setErrors(next);
    if (Object.values(next).some(Boolean)) return;
    setPending(true);
    try {
      const name =
        editing && !(simple && editing.label === "Principale") ? editing.label : accountName(client, login, url);
      let entryId = secretId;
      if (kind && fields.secret) {
        const saved = await saveVaultEntry({
          // Une entrée d’un autre type (la façon de se connecter a changé) ne se réutilise pas.
          id: secretId && (!entries?.some((entry) => entry.id === secretId) || stored) ? secretId : undefined,
          label: simple ? client.label : `${client.label} — ${name}`,
          kind,
          meta: fields.login ? { [fields.login.name]: login.trim() } : {},
          secrets: secret ? { [fields.secret.name]: secret } : {},
        });
        entryId = saved.id;
      }
      // Le compte d’un service à une seule adresse est son instance « default », sans nom.
      const instance: ClientInstanceConfig = simple
        ? { id: "default", label: "", method: "default" }
        : { id: initial?.id ?? freeInstanceId(client), label: name, method };
      if (url.trim()) instance.url = url.trim();
      if (kind) instance.secret = entryId;
      const extra = parseHeaders(headers).headers;
      if (Object.keys(extra).length > 0) instance.headers = extra;
      if (insecureTls) instance.insecureTls = true;
      const values = paramValues(declaredParams, params);
      if (values) instance.params = values;
      const saved = await saveInstance(client.id, instance, !simple && !initial);
      notify({
        title: editing && (simple || initial) ? t.clients.accountSaved : t.clients.accountAdded,
        tone: "success",
      });
      onSaved({ saved, instance: instance.id, created: !simple && !initial });
    } catch (failure) {
      notify({ title: t.clients.accountNotSaved, description: errorMessage(failure), tone: "error" });
      setPending(false);
    }
  };

  const clear = (key: keyof Errors) => setErrors((current) => ({ ...current, [key]: undefined }));
  const adding = !simple && !initial;

  return (
    <form noValidate onSubmit={submit}>
      <Stack gap="md">
        {help ? <Text tone="muted">{help}</Text> : null}
        {askUrl ? (
          <TextInput
            label={t.clients.address}
            isRequired={!client.baseUrl}
            description={client.baseUrl ? t.clients.leaveEmptyFor(client.baseUrl) : t.clients.addressHint}
            error={errors.url}
            placeholder={client.baseUrl || t.clients.addressPlaceholder}
            autoComplete="off"
            value={url}
            onChange={(value) => {
              setUrl(value);
              clear("url");
            }}
          />
        ) : null}
        {!simple && client.methods.length > 1 ? (
          <Select
            label={t.clients.connection}
            value={method}
            options={client.methods.map((known) => ({ id: known.id, label: methodLabel(known) }))}
            onChange={(id) => {
              if (!id) return;
              setMethod(id);
              setLogin("");
              setSecret("");
              setErrors({});
            }}
          />
        ) : null}
        <ParamFields
          params={declaredParams}
          values={params}
          errors={errors.params}
          onChange={(id, value) => {
            setParams((current) => ({ ...current, [id]: value }));
            setErrors((current) => ({ ...current, params: { ...current.params, [id]: "" } }));
          }}
        />
        {fields.login ? (
          <TextInput
            label={fields.login.label}
            isRequired
            autoComplete="off"
            error={errors.login}
            value={login}
            onChange={(value) => {
              setLogin(value);
              clear("login");
            }}
          />
        ) : null}
        {fields.secret ? (
          <TextInput
            type="password"
            label={fields.secret.label}
            isRequired={fields.secret.required && !keepsSecret}
            description={keepsSecret ? t.clients.keepSecret : undefined}
            error={errors.secret}
            autoComplete="off"
            value={secret}
            onChange={(value) => {
              setSecret(value);
              clear("secret");
            }}
          />
        ) : null}
        {type === "oauth2" && redirectUri ? <Alert tone="info">{t.clients.redirect(redirectUri)}</Alert> : null}
        <Accordion title={t.clients.advanced} defaultExpanded={Boolean(errors.headers || insecureTls || headers)}>
          <Stack gap="md">
            <TextArea
              label={t.clients.headers}
              description={t.clients.headersHint}
              error={errors.headers}
              minRows={3}
              placeholder="X-Tenant: acme"
              value={headers}
              onChange={(value) => {
                setHeaders(value);
                clear("headers");
              }}
            />
            <Stack gap="xs">
              <Checkbox isSelected={insecureTls} onChange={setInsecureTls}>
                {t.clients.insecure}
              </Checkbox>
              <Text size="meta" tone="muted">
                {t.clients.insecureHint}
              </Text>
            </Stack>
          </Stack>
        </Accordion>
        <Row gap="sm" justify="end">
          <Button onPress={onCancel} isDisabled={pending}>
            {created ? t.clients.finish : t.clients.cancel}
          </Button>
          <Button type="submit" variant="primary" isPending={pending}>
            {adding ? t.clients.add : t.clients.save}
          </Button>
        </Row>
      </Stack>
    </form>
  );
}
