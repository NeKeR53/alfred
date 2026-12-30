/**
 * « Connecter un nouveau compte », pas à pas, pour quelqu’un qui n’y connaît rien : un nom proposé, la façon de se
 * connecter en clair quand il y en a plusieurs, l’adresse avec un exemple et une vérification immédiate, puis le
 * jeton (« Créer mon jeton » ouvre la bonne page du service, si le module la connaît) ou « Se connecter avec… » dans
 * le navigateur. Le compte est testé aussitôt ; un échec se dit en clair, avec ce qu’il faut faire.
 *
 * Le secret va dans le coffre, comme depuis la fiche du module. Le compte enregistré est remis à l’étape (`onSaved`)
 * dès sa création, même si son test échoue ensuite : la reprise le retrouve.
 */
import { ExternalLink } from "lucide-react";
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { Button, Checkbox, RadioButtonGroup, Stack as SocleStack, TextInput } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { slugify } from "../../lib/fold";
import { openExternal } from "../../lib/native";
import type { ModuleSummary } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { urlError } from "../clients/AccountEditor";
import {
  type AuthType,
  type ClientConfig,
  type ClientInstanceConfig,
  type ClientInstanceItem,
  type ClientItem,
  type ClientMethod,
  type FailureReason,
  probeAddress,
  saveInstance,
  testClient,
} from "../clients/api";
import { createFromTemplate, templateOf } from "../clients/fromTemplate";
import { ParamFields, paramErrors, paramValues } from "../clients/ParamFields";
import type { ClientsController } from "../clients/useClients";
import { listVault, saveVaultEntry, type VaultKind } from "../vault/api";
import type { NeedPlan } from "./flow";

const VAULT_KIND: Partial<Record<AuthType, VaultKind>> = {
  bearer: "token",
  apiKey: "token",
  basic: "basic",
  oauth2: "oauth2",
  clientCredentials: "clientCredentials",
  session: "basic",
  secretUrl: "token",
};

/** Ce que l’utilisateur saisit selon la façon de se connecter. */
function fieldsOf(method: ClientMethod | undefined) {
  const t = messages().setup.wizard.fields;
  switch (method?.type) {
    case "bearer":
      return { secret: { name: "value", label: t.token, missing: t.tokenMissing } };
    case "apiKey":
      return { secret: { name: "value", label: t.key, missing: t.keyMissing } };
    case "basic":
      return {
        login: { name: "username", label: t.login, missing: t.loginMissing },
        secret: { name: "password", label: t.passwordOrToken, missing: t.passwordOrTokenMissing },
      };
    case "session":
      // Alfred se connecte lui-même et garde le jeton obtenu au trousseau.
      return {
        login: { name: "username", label: t.login, missing: t.loginMissing },
        secret: { name: "password", label: t.password, missing: t.passwordMissing },
      };
    case "secretUrl":
      return { secret: { name: "value", label: t.secretUrl, missing: t.secretUrlMissing } };
    case "clientCredentials":
      return {
        login: { name: "clientId", label: t.appId, missing: t.appIdMissing },
        secret: { name: "clientSecret", label: t.appSecret, missing: t.appSecretMissing },
      };
    case "oauth2":
      // L’application du module est connue : rien à saisir, la connexion se fait dans le navigateur.
      return method.clientId ? {} : { login: { name: "clientId", label: t.appId, missing: t.appIdMissing } };
    default:
      return {};
  }
}

/** Ce qu’un échec veut dire, et ce qu’il faut faire, en mots simples. */
export function failureText(
  reason: FailureReason | null | undefined,
  type: AuthType | undefined,
  host: string,
  message: string,
) {
  const t = messages().setup.wizard;
  const where = host || t.thisAddress;
  switch (reason) {
    case "unreachable":
      return t.unreachable(where);
    case "certificate":
      return t.certificate(where);
    case "refused":
      if (type === "basic" || type === "session") return t.refusedLogin;
      if (type === "secretUrl") return t.refusedUrl;
      if (type === "none" || !type) return t.refusedNone;
      return t.refusedToken;
    case "forbidden":
      return t.forbidden;
    case "notFound":
      return t.notFound;
    default:
      return t.other(message);
  }
}

/** Hôte d’une adresse (`api.acme.fr`), ou vide si l’adresse ne se lit pas. */
export const hostOf = (url: string) => {
  try {
    return new URL(url.trim()).host;
  } catch {
    return "";
  }
};

/** Identifiant libre d’un nouveau compte, tiré de son nom. */
function freeId(name: string, client: ClientItem | undefined) {
  const base = slugify(name) || "compte";
  for (let index = 1; ; index += 1) {
    const id = index === 1 ? base : `${base}-${index}`;
    if (!client?.instances.some((instance) => instance.id === id)) return id;
  }
}

type Address = { state: "idle" | "checking" | "ok" | "failed"; reason?: FailureReason | null; message?: string };

export function AccountWizard({
  plan,
  modules,
  services,
  client: known,
  editing,
  help,
  onSaved,
  onConnected,
  onBack,
}: {
  plan: Pick<NeedPlan, "key" | "module" | "need" | "label">;
  modules: ModuleSummary[];
  services: ClientsController;
  /** Service du besoin, s’il existe déjà ; sinon il se crée d’après le modèle du module. */
  client?: ClientItem;
  /** Compte à compléter (secret manquant, test raté) plutôt qu’à créer. */
  editing?: ClientInstanceItem;
  /** Aide du module pour ce compte (`clients[].help`). */
  help?: string;
  /** Le compte est enregistré : l’étape le donne aux onglets de la page. */
  onSaved: (client: ClientItem, instance: string) => Promise<void> | void;
  /** Le compte répond : l’étape continue. */
  onConnected: (client: ClientItem, instance: string) => void;
  onBack?: () => void;
}) {
  const formId = useId();
  const t = useT().setup.wizard;
  const [owner, need] = plan.key.split("/") as [string, string];
  const template = templateOf(modules, owner, need) as Partial<ClientConfig> | undefined;
  const simple = known ? known.simple : !template?.methods?.length;
  /** Façons de se connecter : celles du service, complétées de l’aide que le module a écrite pour chacune. */
  const methods: ClientMethod[] = (() => {
    const declared = template?.methods ?? [];
    if (simple) {
      const auth = known?.auth ?? template?.auth ?? { type: "none" as const };
      return [{ ...auth, id: "default" }];
    }
    const own = known?.methods ?? declared;
    return own.map((method) => ({ ...declared.find((item) => item.id === method.id), ...method }));
  })();
  const fixedUrl = (known?.baseUrl ?? template?.baseUrl ?? "").trim();
  const schemes = known?.schemes ?? template?.schemes ?? [];
  const askUrl = !simple && (!fixedUrl || Boolean(editing?.url));
  const count = known?.instances.length ?? 0;

  const [name, setName] = useState(
    editing?.label ?? (count === 0 ? t.firstName(plan.label) : t.nthName(plan.label, count + 1)),
  );
  const [methodId, setMethodId] = useState(editing?.method ?? methods[0]?.id ?? "");
  const [url, setUrl] = useState(editing?.url ?? "");
  const [login, setLogin] = useState("");
  const [secret, setSecret] = useState("");
  const [trust, setTrust] = useState(Boolean(editing?.insecureTls));
  const [params, setParams] = useState<Record<string, string>>(editing?.params ?? {});
  const [errors, setErrors] = useState<Record<string, string | undefined>>({});
  const [address, setAddress] = useState<Address>({ state: "idle" });
  const [phase, setPhase] = useState<"form" | "saving" | "browser" | "testing">("form");
  const [failure, setFailure] = useState<{ reason?: FailureReason | null; message: string }>();
  /** Compte créé par ce formulaire : un nouvel essai le modifie au lieu d’en créer un autre. */
  const saved = useRef<{ client: ClientItem; instance: ClientInstanceItem | ClientInstanceConfig } | undefined>(
    known && editing ? { client: known, instance: editing } : undefined,
  );

  const method = methods.find((item) => item.id === methodId) ?? methods[0];
  const fields = fieldsOf(method);
  const declaredParams = method?.params;
  const kind = method ? VAULT_KIND[method.type] : undefined;
  const effectiveUrl = (askUrl ? url.trim() : "") || fixedUrl;
  const example = method?.urlExample;
  const [stored, setStored] = useState(Boolean(editing?.hasSecret));
  const keepsSecret = stored;
  const browser = method?.type === "oauth2";

  // L’identifiant enregistré se montre à nouveau quand on reprend un compte ; le secret, jamais.
  const loginField = fields.login?.name;
  useEffect(() => {
    const secretId = editing?.secret;
    if (!secretId || !loginField) return;
    void listVault()
      .then((entries) => {
        const entry = entries.find((item) => item.id === secretId);
        // Un identifiant déjà tapé n’est pas remplacé par celui qui arrive.
        if (entry) setLogin((typed) => typed || (entry.meta[loginField] ?? ""));
      })
      .catch((failure: unknown) =>
        notify({
          title: messages().vault.unreadable,
          description: errorMessage(failure),
          tone: "error",
          dedupeKey: "coffre:lecture",
        }),
      );
  }, [editing?.secret, loginField]);

  const checkAddress = async (value = url, trusted = trust) => {
    const text = value.trim();
    if (!text) return setAddress({ state: "idle" });
    const invalid = urlError(text, "", schemes);
    if (invalid) {
      setErrors((current) => ({ ...current, url: invalid }));
      return setAddress({ state: "idle" });
    }
    setAddress({ state: "checking" });
    const attempt = async () => {
      const result = await probeAddress(text, trusted, schemes);
      setAddress(result.ok ? { state: "ok" } : { state: "failed", reason: result.reason, message: result.message });
    };
    await attempt().catch((failed) => {
      const message = errorMessage(failed);
      setErrors((current) => ({ ...current, url: message }));
      setAddress({ state: "idle" });
    });
  };

  async function runTest() {
    const current = saved.current;
    if (!current) return;
    setPhase("testing");
    const instance = current.client.simple ? undefined : current.instance.id;
    try {
      const result = await testClient(current.client.id, instance);
      await services.load();
      if (result.ok) {
        setFailure(undefined);
        onConnected(current.client, current.instance.id);
        return;
      }
      setFailure({ reason: result.reason, message: result.message });
    } catch (failed) {
      setFailure({ message: errorMessage(failed) });
    }
    setPhase("form");
  }

  // Retour de la connexion dans le navigateur : dès que le compte est connecté, je le teste. Le compte enregistré
  // (`saved`) se lit ici, après l’affichage, jamais pendant.
  const clients = services.overview?.clients;
  useEffect(() => {
    const target = saved.current;
    if (phase !== "browser" || !target) return;
    const live = clients
      ?.find((client) => client.id === target.client.id)
      ?.instances.find((instance) => instance.id === target.instance.id);
    if (live?.status === "ready") void runTest();
  });

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const next: Record<string, string | undefined> = {
      name: !simple && !name.trim() ? t.nameMissing : undefined,
      url: askUrl ? (url.trim() ? urlError(url, "", schemes) : fixedUrl ? undefined : t.addressMissing) : undefined,
      login: fields.login && !login.trim() ? fields.login.missing : undefined,
      secret: fields.secret && !secret && !keepsSecret ? fields.secret.missing : undefined,
    };
    for (const [id, message] of Object.entries(paramErrors(declaredParams, params))) next[`param:${id}`] = message;
    setErrors(next);
    if (Object.values(next).some(Boolean) || !method) return;
    setFailure(undefined);
    setPhase("saving");
    const attempt = async () => {
      let client = saved.current?.client ?? known;
      if (!client) {
        if (!template) throw new Error(t.noTemplate);
        client = await createFromTemplate(template, { key: plan.key, id: need, label: plan.label }, services);
      }
      const label = name.trim() || plan.label;
      const previous = saved.current?.instance;
      let secretId = previous?.secret;
      if (kind) {
        const entry = await saveVaultEntry({
          id: secretId,
          label: simple ? client.label : `${client.label} — ${label}`,
          kind,
          meta: fields.login
            ? { [fields.login.name]: login.trim() }
            : method.clientId
              ? { clientId: method.clientId }
              : {},
          secrets: fields.secret && secret ? { [fields.secret.name]: secret } : {},
        });
        secretId = entry.id;
        if (secret) {
          // Gardé dans le coffre : le champ se vide, et un nouvel essai garde ce secret si l’on n’en colle pas d’autre.
          setStored(true);
          setSecret("");
        }
      }
      const instance: ClientInstanceConfig = simple
        ? { id: "default", label: "", method: "default" }
        : { id: previous?.id ?? freeId(label, client), label, method: method.id };
      if (askUrl && url.trim()) instance.url = url.trim();
      if (kind) instance.secret = secretId;
      if (trust) instance.insecureTls = true;
      const values = paramValues(declaredParams, params);
      if (values) instance.params = values;
      const created = !simple && !previous;
      const next = await saveInstance(client.id, instance, created);
      saved.current = { client: next, instance };
      await services.load();
      // Un compte nouveau devient tout de suite celui de la page, même si son test échoue : la reprise le retrouve.
      if (!previous) await onSaved(next, instance.id);
      if (browser) {
        setPhase("browser");
        await services.connect({
          client: next,
          instance: next.simple ? undefined : next.instances.find((item) => item.id === instance.id),
        });
        return;
      }
      await runTest();
    };
    await attempt().catch((failed) => {
      setFailure({ message: errorMessage(failed) });
      setPhase("form");
    });
  };

  const busy = phase !== "form";
  const tokenPage = method?.tokenPage;
  const tokenLink = tokenPage
    ? tokenPage.includes("{url}")
      ? effectiveUrl
        ? tokenPage.replace("{url}", effectiveUrl.replace(/\/+$/, ""))
        : undefined
      : tokenPage
    : undefined;
  const advice = method?.help || help;
  const certificate = failure?.reason === "certificate" || address.reason === "certificate" || trust;

  return (
    <form id={formId} noValidate onSubmit={submit} aria-label={t.formLabel(plan.label)}>
      <Stack gap="md">
        {!simple ? (
          <TextInput
            label={t.name}
            isRequired
            description={t.nameHint}
            error={errors.name}
            autoComplete="off"
            isDisabled={busy}
            value={name}
            onChange={setName}
          />
        ) : null}
        {methods.length > 1 ? (
          <RadioButtonGroup
            label={t.how}
            isDisabled={busy}
            value={method?.id ?? null}
            onChange={(id) => {
              setMethodId(id);
              setLogin("");
              setSecret("");
              setErrors({});
              setFailure(undefined);
            }}
          >
            {methods.map((item) => (
              <RadioButtonGroup.Option key={item.id} value={item.id}>
                {item.label || item.id}
              </RadioButtonGroup.Option>
            ))}
          </RadioButtonGroup>
        ) : null}
        {askUrl ? (
          <TextInput
            label={t.address}
            isRequired={!fixedUrl}
            description={example ? t.example(example) : fixedUrl ? t.leaveEmptyFor(fixedUrl) : t.addressHint}
            error={errors.url}
            placeholder={example ?? fixedUrl ?? "https://"}
            autoComplete="off"
            isDisabled={busy}
            value={url}
            onChange={(value) => {
              setUrl(value);
              setErrors((current) => ({ ...current, url: undefined }));
              setAddress({ state: "idle" });
            }}
            onBlur={() => void checkAddress()}
          />
        ) : null}
        {address.state === "checking" ? (
          <Text size="meta" tone="muted">
            {t.checkingAddress}
          </Text>
        ) : address.state === "ok" ? (
          <Text size="meta" tone="success">
            {t.addressOk}
          </Text>
        ) : address.state === "failed" ? (
          <Text size="meta" tone="danger">
            {failureText(address.reason, method?.type, hostOf(url), address.message ?? "")}
          </Text>
        ) : null}
        {certificate ? (
          <Checkbox
            isSelected={trust}
            isDisabled={busy}
            onChange={(checked) => {
              setTrust(checked);
              if (address.state === "failed") void checkAddress(url, checked);
            }}
          >
            {t.trust}
          </Checkbox>
        ) : null}
        <ParamFields
          params={declaredParams}
          values={params}
          disabled={busy}
          errors={Object.fromEntries(
            Object.entries(errors)
              .filter(([key]) => key.startsWith("param:"))
              .map(([key, message]) => [key.slice(6), message]),
          )}
          onChange={(id, value) => {
            setParams((current) => ({ ...current, [id]: value }));
            const key = `param:${id}`;
            setErrors((current) => ({ ...current, [key]: undefined }));
          }}
        />
        {advice && (fields.secret || fields.login || browser) ? <Text tone="muted">{advice}</Text> : null}
        {tokenPage && fields.secret ? (
          <Row gap="sm" wrap>
            <Button
              icon={<ExternalLink size={16} aria-hidden="true" />}
              isDisabled={!tokenLink || busy}
              onPress={() => tokenLink && void openExternal(tokenLink)}
            >
              {t.createToken}
            </Button>
            {!tokenLink ? (
              <Text size="meta" tone="muted">
                {t.addressFirst}
              </Text>
            ) : null}
          </Row>
        ) : null}
        {fields.login ? (
          <TextInput
            label={fields.login.label}
            isRequired
            error={errors.login}
            autoComplete="off"
            isDisabled={busy}
            value={login}
            onChange={setLogin}
          />
        ) : null}
        {fields.secret ? (
          <TextInput
            type="password"
            label={fields.secret.label}
            isRequired={!keepsSecret}
            description={keepsSecret ? t.keepStored : t.staysHere}
            error={errors.secret}
            autoComplete="off"
            isDisabled={busy}
            value={secret}
            onChange={setSecret}
          />
        ) : null}
        {browser && !method?.clientId && services.overview?.redirectUri ? (
          <Text size="meta" tone="muted">
            {t.redirect(services.overview.redirectUri)}
          </Text>
        ) : null}
        {phase === "browser" ? <Text tone="muted">{t.browserOpened}</Text> : null}
        {phase === "testing" ? <Text tone="muted">{t.checkingConnection}</Text> : null}
        {failure ? (
          <SocleStack role="alert">
            <Text tone="danger">
              {failureText(failure.reason, method?.type, hostOf(effectiveUrl), failure.message)}
            </Text>
          </SocleStack>
        ) : null}
        <Row justify={onBack ? "between" : "end"}>
          {onBack ? (
            <Button isDisabled={phase === "saving" || phase === "testing"} onPress={onBack}>
              {t.back}
            </Button>
          ) : null}
          <Button
            type="submit"
            variant="primary"
            isPending={phase === "saving" || phase === "testing"}
            isDisabled={phase === "browser"}
          >
            {browser ? t.signInWith(plan.label) : failure ? t.retry : t.connect}
          </Button>
        </Row>
      </Stack>
    </form>
  );
}
