import { type FormEvent, useEffect, useState } from "react";
import { Alert, Button, ComboBox, type ComboBoxItem, Modal, Select, TextInput } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { Stack } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { slugify } from "../../lib/fold";
import { notify } from "../../shell/notifications";
import { type SkillsList, startSkills, useSkills } from "../skills/api";
import {
  ID_PATTERN,
  saveVaultEntry,
  VAULT_KINDS,
  type VaultEntry,
  type VaultKind,
  type VaultOwner,
  vaultKindLabel,
} from "../vault/api";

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

/** Choix « Aucun » : la clé sert aux comptes. */
const NONE = "";
const NONE_ITEM = "aucun";

/** Les skills de l’espace, puis ceux du poste. Le propriétaire actuel y est toujours, même disparu ou rangé derrière un lien. */
function skillItems(list: SkillsList | undefined, owner: VaultOwner | undefined): ComboBoxItem[] {
  const known = [...(list?.space ?? []), ...(list?.local ?? [])];
  const items = known.map((skill) => ({
    id: skill.dir,
    label: skill.name,
    ...(skill.folder ? { description: skill.folder } : {}),
  }));
  if (!owner || items.some((item) => item.id === owner.dir)) return items;
  const homonyms = items.filter((item) => item.label === owner.name);
  // Un seul skill de ce nom, et le propriétaire est là : c’est lui, vu par un autre chemin.
  const others = owner.found && homonyms.length === 1 ? items.filter((item) => item !== homonyms[0]) : items;
  return [{ id: owner.dir, label: owner.name }, ...others];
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
  accounts = [],
  onClose,
  onSaved,
}: {
  /** Entrée à modifier ; absente pour une création. */
  entry?: VaultEntry;
  /** Type imposé à la création (raccourci depuis un client qui attend ce type). */
  fixedKind?: VaultKind;
  /** Valeurs proposées à la création. */
  suggested?: { id?: string; label?: string };
  /** Noms des comptes qui se servent de cette clé : ils la perdent si elle va à un skill. */
  accounts?: string[];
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
  const [skill, setSkill] = useState(entry?.owner?.dir ?? NONE);
  const skills = useSkills((state) => state.list);
  const skillsFailure = useSkills((state) => state.failure);
  useEffect(startSkills, []);

  const owner = entry?.owner;
  // Un skill recréé au même endroit n’est plus le propriétaire : enregistrer le relie à nouveau.
  const moves = skill !== (owner?.dir ?? NONE) || (owner?.found === false && skill !== NONE);
  const loses = skill !== (owner?.dir ?? NONE) ? (owner ? [owner.name] : accounts) : [];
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
        // L’avertissement ci-dessous a nommé celui qui perd la clé.
        ...(moves ? { owner: skill === NONE ? null : { kind: "skill", dir: skill }, take: true } : {}),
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
              if (value === "oauth2") setSkill(NONE);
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
          {kind === "oauth2" ? null : (
            <ComboBox
              label={t.skill}
              items={[{ id: NONE_ITEM, label: t.skillNone }, ...skillItems(skills, owner)]}
              value={skill || NONE_ITEM}
              onChange={(id) => setSkill(id && id !== NONE_ITEM ? id : NONE)}
              description={skill === NONE ? t.skillNoneHint : t.skillHint}
              isLoading={!skills && !skillsFailure}
              loadError={skills ? undefined : skillsFailure}
              onRetry={() => void useSkills.getState().load()}
            />
          )}
          {loses.length ? (
            <Alert tone="warning" announce title={owner ? t.skillLoses(owner.name) : t.accountsLose(loses.join(", "))}>
              {owner ? t.skillLosesText : t.accountsLoseText}
            </Alert>
          ) : null}
        </Stack>
      </form>
    </Modal>
  );
}
