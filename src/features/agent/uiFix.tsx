/**
 * « Corriger un élément » : l’utilisateur capture toute la fenêtre d’Alfred (barre de gauche, page, panneau de
 * droite), encadre l’élément qui ne va pas, et une
 * conversation d’agent s’ouvre dans la page Agent avec la capture annotée et la description de l’élément déjà
 * jointes. Il n’a plus qu’à écrire ce qu’il veut changer.
 */

import { Crosshair } from "lucide-react";
import { type RefObject, useEffect, useRef, useState } from "react";
import { IconButton, RegionPicker } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import type { ResolvedPage } from "../../lib/types";
import { type AppScreenshot, inspectApp, screenshotApp } from "../../shell/appScreenshot";
import { notify } from "../../shell/notifications";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { isCreator, useShell } from "../../shell/store";
import { BUILDER_AGENT } from "../roster/store";
import { flushComposerDrafts, setComposerDraft, useComposerDrafts } from "./drafts";
import { saveBlob } from "./files";
import { pageBrief } from "./pageBrief";
import { useAgents } from "./store";
import { fixContext, type Rect } from "./uiFixModel";

type Phase =
  | { kind: "idle" }
  | { kind: "capturing" }
  | { kind: "selecting"; shot: AppScreenshot; url: string }
  | { kind: "preparing" };

function loadImage(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error(messages().agent.uiFix.unreadable));
    image.src = url;
  });
}

/** La capture avec la zone choisie cerclée de rouge et le reste assombri. */
async function annotate(url: string, rect: Rect | null, scale = 1): Promise<Blob> {
  const image = await loadImage(url);
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const context = canvas.getContext("2d");
  if (!context) throw new Error(messages().agent.uiFix.noCanvas);
  context.drawImage(image, 0, 0);
  if (rect) {
    // Le dessin de la capture suit les tokens Socle : voile et cadre de l’élément.
    const tokens = getComputedStyle(document.documentElement);
    context.fillStyle = tokens.getPropertyValue("--scrim").trim() || "black";
    context.beginPath();
    context.rect(0, 0, canvas.width, canvas.height);
    // Le cadre est en pixels CSS ; l’image est à la densité de l’écran.
    const [x, y, w, h] = [rect.x * scale, rect.y * scale, rect.width * scale, rect.height * scale];
    context.rect(x, y, w, h);
    context.fill("evenodd");
    context.strokeStyle = tokens.getPropertyValue("--danger").trim() || "red";
    context.lineWidth = 3 * scale;
    context.strokeRect(x - 1.5 * scale, y - 1.5 * scale, w + 3 * scale, h + 3 * scale);
  }
  return new Promise((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error(messages().agent.uiFix.notEncoded))), "image/png"),
  );
}

function failure(title: string, error: unknown) {
  notify({ title, description: errorMessage(error), tone: "error" });
}

/** Bouton de la barre du haut et calque de sélection posé sur la page. */
export function UiFixTool({ page }: { page: ResolvedPage; container: RefObject<HTMLElement | null> }) {
  const t = useT();
  const u = t.agent.uiFix;
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  // Le calque de sélection : il est exclu de la description de l’élément.
  const pickerLayer = useRef<HTMLDivElement | null>(null);

  // L’image vit jusqu’à la fin de l’annotation (confirm) ou l’annulation ; une fermeture de la page la libère aussi.
  const imageUrl = useRef<string | null>(null);
  useEffect(
    () => () => {
      if (imageUrl.current) URL.revokeObjectURL(imageUrl.current);
    },
    [],
  );
  const release = () => {
    if (imageUrl.current) URL.revokeObjectURL(imageUrl.current);
    imageUrl.current = null;
  };

  const start = async () => {
    if (phase.kind !== "idle") return;
    setPhase({ kind: "capturing" });
    try {
      const shot = await screenshotApp();
      const bytes = Uint8Array.from(atob(shot.data), (character) => character.charCodeAt(0));
      const url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
      imageUrl.current = url;
      setPhase({ kind: "selecting", shot, url });
    } catch (error) {
      setPhase({ kind: "idle" });
      failure(u.captureFailed, error);
    }
  };

  const confirm = async (rect: Rect | null) => {
    if (phase.kind !== "selecting") return;
    const { shot, url: keep } = phase;
    setPhase({ kind: "preparing" });
    const attempt = async () => {
      const region = rect ? await inspectApp(rect, pickerLayer.current).catch(() => null) : null;
      const blob = await annotate(keep, rect, shot.scale);
      const agents = useAgents.getState();
      if (!agents.ready) await agents.load();
      const conversation = useAgents.getState().create({
        title: u.conversationTitle(page.title),
        // Corriger une page est le métier de Builder (AP-35).
        ...(isCreator(useShell.getState()) ? { agent: BUILDER_AGENT } : {}),
        origin: { reference: page.reference, title: page.title },
      });
      const [attachment, brief] = await Promise.all([
        saveBlob(conversation.id, new File([blob], `capture-${page.id}.png`, { type: "image/png" })),
        // Fichiers, module et erreurs de la page : l’agent n’a plus à les chercher.
        pageBrief(page.reference),
      ]);
      setComposerDraft(conversation.id, {
        attachments: [attachment],
        contexts: [
          {
            id: crypto.randomUUID(),
            title: rect ? u.elementContext(page.title) : u.pageContext(page.title),
            text: fixContext(page, shot, rect, region, attachment.path, brief),
            // Pour l’agent seul : l’utilisateur ne voit que la capture (demande d’Alexandre).
            hidden: true,
          },
        ],
      });
      if (isSecondaryWindow()) {
        // La conversation s’ouvre dans la fenêtre principale : le brouillon y est avant elle.
        await useComposerDrafts.getState().load();
        await flushComposerDrafts();
      }
      // Page Agent, pas le panneau de droite de la page : la capture y est lisible en grand (demande d’Alexandre).
      await useAgents.getState().show(conversation.id);
    };
    await attempt().catch((error) => {
      failure(u.notOpened, error);
    });
    release();
    setPhase({ kind: "idle" });
  };

  const busy = phase.kind === "capturing" || phase.kind === "preparing";
  return (
    <>
      <IconButton
        icon={<Crosshair size={15} />}
        label={u.button}
        isPending={busy}
        isDisabled={page.missing}
        onPress={() => void start()}
      />
      {phase.kind === "selecting" ? (
        // Le calque du socle couvre toute la fenêtre : la barre de gauche et le panneau de droite se corrigent aussi.
        <RegionPicker
          src={phase.url}
          width={phase.shot.width}
          height={phase.shot.height}
          label={u.pickerLabel}
          hint={u.pickerHint}
          wholeLabel={u.wholeWindow}
          onLayer={(element) => {
            pickerLayer.current = element;
          }}
          onConfirm={(rect) => void confirm(rect)}
          onCancel={() => {
            release();
            setPhase({ kind: "idle" });
          }}
        />
      ) : null}
    </>
  );
}
