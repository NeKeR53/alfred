/**
 * Boîte de la coquille qui affiche une valeur scellée (`secrets.reveal` d’une page) : la page ne reçoit jamais la
 * valeur. La boîte dit d’où elle vient, puis la montre sur « Afficher » ou la copie sur « Copier » ; Alfred note au
 * journal qu’elle a été affichée, sans la valeur. Fermée, la valeur est oubliée.
 */

import { Copy, Eye } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, Code, Modal, Stack as SocleStack } from "socle-ui";
import { useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import { copyText } from "../../lib/clipboard";
import { errorMessage } from "../../lib/errors";
import { core } from "./core";

interface RevealSubject {
  kind: string;
  module: string;
  reference: string;
}

interface RevealRequest {
  subject: RevealSubject;
  ref: string;
  label?: string;
  /** Qui demande, en clair (« La page « Secrets » (secrets/coffre) »). */
  from: string;
  done: (shown: boolean) => void;
}

const queue: RevealRequest[] = [];
const listeners = new Set<() => void>();

/** Demande l’affichage d’une valeur scellée ; rend vrai si l’utilisateur l’a affichée ou copiée. */
export function requestReveal(request: Omit<RevealRequest, "done">): Promise<boolean> {
  return new Promise((resolve) => {
    queue.push({ ...request, done: resolve });
    for (const listener of listeners) listener();
  });
}

export function SecretRevealHost() {
  const [, setVersion] = useState(0);
  useEffect(() => {
    const listener = () => setVersion((version) => version + 1);
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, []);
  const current = queue[0];
  if (!current) return null;
  return (
    <SecretRevealDialog
      key={current.ref}
      request={current}
      onClose={(shown) => {
        queue.shift();
        current.done(shown);
        setVersion((version) => version + 1);
      }}
    />
  );
}

function SecretRevealDialog({ request, onClose }: { request: RevealRequest; onClose: (shown: boolean) => void }) {
  const [origin, setOrigin] = useState<{ client: string; instance: string } | null>(null);
  const [value, setValue] = useState<string | null>(null);
  const [error, setError] = useState<string>();
  const [copied, setCopied] = useState(false);
  const shown = useRef(false);
  const t = useT().vault.reveal;

  useEffect(() => {
    void core
      .secretsDescribe<{ client: string; instance: string }>({
        subject: request.subject,
        reference: request.ref,
      })
      .then(setOrigin, (failed) => setError(errorMessage(failed)));
  }, [request]);

  const fetchValue = async () => {
    if (value !== null) return value;
    const result = await core.secretsReveal<{ value: string }>({
      subject: request.subject,
      reference: request.ref,
      ...(request.label ? { label: request.label } : {}),
    });
    shown.current = true;
    return result.value;
  };

  const show = async () => {
    try {
      setValue(await fetchValue());
    } catch (failed) {
      setError(errorMessage(failed));
    }
  };

  const copy = async () => {
    try {
      await copyText(await fetchValue());
      setCopied(true);
    } catch (failed) {
      setError(errorMessage(failed));
    }
  };

  const name = request.label ? t.named(request.label) : t.secretValue;
  const close = () => {
    // La valeur n’est gardée nulle part une fois la boîte fermée.
    setValue(null);
    onClose(shown.current);
  };
  return (
    <Modal
      isOpen
      title={t.title(name)}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button icon={<Copy size={16} aria-hidden="true" />} isDisabled={Boolean(error)} onPress={() => void copy()}>
            {t.copy}
          </Button>
          {value === null ? (
            <Button
              variant="primary"
              icon={<Eye size={16} aria-hidden="true" />}
              isDisabled={Boolean(error)}
              onPress={() => void show()}
            >
              {t.show}
            </Button>
          ) : (
            <Button variant="primary" onPress={close}>
              {t.close}
            </Button>
          )}
        </>
      }
    >
      <Stack gap="md">
        <Text>{t.message(request.from, name, origin ? t.origin(origin.instance, origin.client) : "")}</Text>
        {value !== null ? (
          <output aria-label={request.label ?? t.value}>
            <Code block label={request.label ?? t.value}>
              {value}
            </Code>
          </output>
        ) : null}
        {copied ? (
          <Text size="meta" tone="success">
            {t.copied}
          </Text>
        ) : null}
        {error ? (
          <SocleStack role="alert">
            <Text tone="danger">{error}</Text>
          </SocleStack>
        ) : null}
      </Stack>
    </Modal>
  );
}
