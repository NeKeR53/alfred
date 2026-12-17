import { type FormEvent, useState } from "react";
import { Button, Modal, Select, TextInput } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { Stack } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import {
  ID_PATTERN,
  saveVaultEntry,
  slugify,
  VAULT_KINDS,
  type VaultEntry,
  type VaultKind,
  vaultKindLabel,
} from "./api";

interface KindFields {
  /** Champ non secret, rangé dans `meta`. */
  meta?: { name: string; label: string; missing: string };
  secret: { name: string; label: string; required: boolean; missing: string };
}

/** Champs de chaque type d’entrée, avec leurs libellés dans la langue en cours. */
function fieldsOf(t: AlfredMessages["vault"]["fields"]): Record<VaultKind, KindFields> {
  const clientId = { name: "clientId", label: t.clientId, missing: t.clientIdMissing };
  return {
    token: { secret: { name: "value", label: t.value, required: true, missing: t.valueMissing } },
    basic: {
      meta: { name: "username", label: t.username, missing: t.usernameMissing },
      secret: { name: "password", label: t.password, required: true, missing: t.passwordMissing },
    },
    oauth2: {
      meta: clientId,
      secret: { name: "clientSecret", label: t.clientSecretOptional, required: false, missing: "" },
    },
    clientCredentials: {
      meta: clientId,
      secret: { name: "clientSecret", label: t.clientSecret, required: true, missing: t.clientSecretMissing },
    },
  };
}

type Errors = Partial<Record<"label" | "id" | "meta" | "secret", string>>;

/**
 * Création ou édition d’une entrée du coffre. Le champ secret n’est jamais prérempli : Alfred ne renvoie pas la
 * valeur enregistrée, et le laisser vide la conserve.
 */
export function VaultEntryDialog({
  entry,
  fixedKind,
  suggested,
  onClose,
  onSaved,
}: {
  /** Entrée à modifier ; absente pour une création. */
  entry?: VaultEntry;
  /** Type imposé à la création (raccourci depuis un client qui attend ce type). */
  fixedKind?: VaultKind;
  /** Valeurs proposées à la création. */
  suggested?: { id?: string; label?: string };
  onClose: () => void;
  onSaved: (entry: VaultEntry) => void;
}) {
  const t = useT().vault;
  const formId = "coffre-entree";
  const [label, setLabel] = useState(entry?.label ?? suggested?.label ?? "");
  const [id, setId] = useState(entry?.id ?? suggested?.id ?? "");
  // Tant que l’identifiant n’a pas été saisi à la main, il suit le libellé.
  const [idEdited, setIdEdited] = useState(Boolean(entry || suggested?.id));
  const [kind, setKind] = useState<VaultKind>(entry?.kind ?? fixedKind ?? "token");
  const fields = fieldsOf(t.fields)[kind];
  const [meta, setMeta] = useState(fields.meta ? (entry?.meta[fields.meta.name] ?? "") : "");
  const [secret, setSecret] = useState("");
  const [errors, setErrors] = useState<Errors>({});
  const [pending, setPending] = useState(false);

  const resolvedId = entry ? entry.id : idEdited ? id.trim() : slugify(label);
  const keepsSecret = Boolean(entry?.hasSecret);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const next: Errors = {
      label: label.trim() ? undefined : t.labelMissing,
      id: ID_PATTERN.test(resolvedId) ? undefined : t.idInvalid,
      meta: !fields.meta || meta.trim() ? undefined : fields.meta.missing,
      secret: !fields.secret.required || secret || keepsSecret ? undefined : fields.secret.missing,
    };
    setErrors(next);
    if (Object.values(next).some(Boolean)) return;
    setPending(true);
    const attempt = async () => {
      const saved = await saveVaultEntry({
        id: resolvedId,
        label: label.trim(),
        kind,
        meta: fields.meta ? { [fields.meta.name]: meta.trim() } : {},
        secrets: secret ? { [fields.secret.name]: secret } : {},
      });
      notify({ title: entry ? t.saved : t.added, tone: "success" });
      onSaved(saved);
      onClose();
    };
    await attempt().catch((error) => {
      notify({
        title: entry ? t.notSaved : t.notAdded,
        description: errorMessage(error),
        tone: "error",
      });
      setPending(false);
    });
  };

  return (
    <Modal
      isOpen
      title={entry ? t.editTitle(entry.label) : t.newTitle}
      // Pas de fermeture pendant l’écriture au trousseau : le résultat doit rester visible.
      isBusy={pending}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose} isDisabled={pending}>
            {t.cancel}
          </Button>
          <Button type="submit" form={formId} variant="primary" isPending={pending}>
            {entry ? t.save : t.create}
          </Button>
        </>
      }
    >
      <form id={formId} noValidate onSubmit={submit}>
        <Stack gap="md">
          <TextInput
            label={t.label}
            isRequired
            autoComplete="off"
            error={errors.label}
            value={label}
            onChange={(value) => {
              setLabel(value);
              setErrors((current) => ({ ...current, label: undefined }));
            }}
          />
          <TextInput
            label={t.id}
            isRequired
            isDisabled={Boolean(entry)}
            autoComplete="off"
            description={entry ? t.idFixed : t.idHint}
            error={errors.id}
            value={resolvedId}
            onChange={(value) => {
              setId(value);
              setIdEdited(true);
              setErrors((current) => ({ ...current, id: undefined }));
            }}
          />
          <Select
            label={t.type}
            isDisabled={Boolean(entry || fixedKind)}
            value={kind}
            options={VAULT_KINDS.map((item) => ({ id: item.kind, label: vaultKindLabel(item.kind) }))}
            onChange={(value) => {
              if (!value) return;
              setKind(value as VaultKind);
              setMeta("");
              setSecret("");
              setErrors({});
            }}
          />
          {fields.meta ? (
            <TextInput
              label={fields.meta.label}
              isRequired
              autoComplete="off"
              error={errors.meta}
              value={meta}
              onChange={(value) => {
                setMeta(value);
                setErrors((current) => ({ ...current, meta: undefined }));
              }}
            />
          ) : null}
          <TextInput
            type="password"
            label={fields.secret.label}
            isRequired={fields.secret.required && !keepsSecret}
            autoComplete="new-password"
            description={keepsSecret ? t.keepSecret : t.secretHint}
            error={errors.secret}
            value={secret}
            onChange={(value) => {
              setSecret(value);
              setErrors((current) => ({ ...current, secret: undefined }));
            }}
          />
        </Stack>
      </form>
    </Modal>
  );
}
