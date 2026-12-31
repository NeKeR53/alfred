/** Fenêtres courtes de la page Modules : relier un module au dépôt de son équipe, brancher un marketplace. */
import { type FormEvent, useState } from "react";
import { Alert, Button, Modal, TextInput } from "socle-ui";
import { useT } from "../../../i18n";
import { Stack } from "../../../kit";
import { errorMessage } from "../../../lib/errors";
import type { ModuleSummary } from "../../../lib/types";
import { notify } from "../../../shell/notifications";
import { moduleActions, useModules } from "../../moduleStore/api";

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
  const t = useT();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const formId = "modules-adresse";
  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (!url.trim()) {
      setError(t.modules.address.missing);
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
            {t.common.cancel}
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
            placeholder={t.modules.address.placeholder}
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
  const t = useT();
  return (
    <AddressDialog
      title={t.modules.address.shareTitle(module.name)}
      description={t.modules.address.shareHint}
      label={t.modules.address.shareLabel}
      confirmLabel={t.modules.address.link}
      onClose={onClose}
      onConfirm={async (url) => {
        await moduleActions.shareLink(module.id, url);
        notify({ title: t.modules.address.shared(module.name), tone: "success" });
      }}
    />
  );
}

/** Branche un marketplace : un dépôt git qui propose des modules. */
export function AddMarketplaceDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  return (
    <AddressDialog
      title={t.modules.dialogs.addMarketplace}
      description={t.modules.address.marketplaceHint}
      label={t.modules.address.marketplaceLabel}
      confirmLabel={t.modules.address.add}
      onClose={onClose}
      onConfirm={async (url) => {
        const added = await useModules.getState().addMarketplace(url);
        notify({ title: t.modules.address.marketplaceAdded(added.name), tone: "success" });
      }}
    />
  );
}
