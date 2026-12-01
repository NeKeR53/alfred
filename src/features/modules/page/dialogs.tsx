/** Fenêtres courtes de la page Modules : relier un module au dépôt de son équipe, brancher un marketplace. */
import { type FormEvent, useState } from "react";
import { Alert, Button, Modal, TextInput } from "socle-ui";
import { Stack } from "../../../kit";
import type { ModuleSummary } from "../../../lib/types";
import { notify } from "../../../shell/notifications";
import { errorMessage } from "../api";
import { moduleActions, useModules } from "../store";

/** Une adresse git et un bouton : la fenêtre reste ouverte et montre l’erreur si l’opération échoue. */
function AddressDialog({
  title,
  description,
  label,
  confirmLabel,
  onClose,
  onConfirm,
}: {
  title: string;
  description: string;
  label: string;
  confirmLabel: string;
  onClose: () => void;
  onConfirm: (url: string) => Promise<void>;
}) {
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const formId = "modules-adresse";
  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (!url.trim()) {
      setError("Indiquez l’adresse git.");
      return;
    }
    setBusy(true);
    setError(undefined);
    try {
      await onConfirm(url.trim());
      onClose();
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  };
  return (
    <Modal
      isOpen
      title={title}
      description={description}
      isBusy={busy}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            Annuler
          </Button>
          <Button variant="primary" type="submit" form={formId} isPending={busy}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={(event) => void submit(event)}>
        <Stack gap="md">
          <TextInput
            label={label}
            value={url}
            onChange={setUrl}
            placeholder="git@exemple.fr:equipe/depot.git"
            autoComplete="off"
            isRequired
          />
          {error ? (
            <Alert announce tone="danger">
              {error}
            </Alert>
          ) : null}
        </Stack>
      </form>
    </Modal>
  );
}

/** Relie un module au dépôt git de son équipe ; la première synchronisation dit tout de suite si l’adresse est bonne. */
export function ShareLinkDialog({ module, onClose }: { module: ModuleSummary; onClose: () => void }) {
  return (
    <AddressDialog
      title={`Partager ${module.name} en équipe`}
      description="Chaque membre relie le module au même dépôt git. Alfred y range les lignes des tables partagées et synchronise toutes les 2 minutes."
      label="Adresse du dépôt de l’équipe"
      confirmLabel="Relier"
      onClose={onClose}
      onConfirm={async (url) => {
        await moduleActions.shareLink(module.id, url);
        notify({ title: `${module.name} est partagé`, tone: "success" });
      }}
    />
  );
}

/** Branche un marketplace : un dépôt git qui propose des modules. */
export function AddMarketplaceDialog({ onClose }: { onClose: () => void }) {
  return (
    <AddressDialog
      title="Ajouter un marketplace"
      description="Un marketplace est un dépôt git qui propose des modules. Alfred le copie sur ce poste et vérifie ses mises à jour."
      label="Adresse git du marketplace"
      confirmLabel="Ajouter"
      onClose={onClose}
      onConfirm={async (url) => {
        const added = await useModules.getState().addMarketplace(url);
        notify({ title: `Marketplace ${added.name} ajouté`, tone: "success" });
      }}
    />
  );
}
