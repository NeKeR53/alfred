/**
 * Cmd+N (Ctrl+N hors macOS) : nouvelle conversation, comme le « + » de la section Conversations et la palette.
 * Écouté dans la fenêtre principale ; un cadre de page remonte la touche à la coquille (`isShellShortcut`).
 */
import { useEffect } from "react";
import { useShell } from "./store";

type Keys = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "repeat">;

const isMac = () => {
  const platform = useShell.getState().info?.platform;
  if (platform) return platform === "macos";
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
};

/** Cmd+N sous macOS, Ctrl+N ailleurs ; ni Maj, ni Option, ni répétition. */
export function isNewConversationKey(event: Keys, mac: boolean): boolean {
  if (event.key.toLowerCase() !== "n" || event.altKey || event.shiftKey || event.repeat) return false;
  return mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
}

/** Branche le raccourci tant que `onNew` est fourni (aucun agent installé : pas de raccourci). */
export function NewConversationShortcut({ onNew }: { onNew?: () => void }): null {
  useEffect(() => {
    if (!onNew) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isNewConversationKey(event, isMac())) return;
      event.preventDefault();
      onNew();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onNew]);
  return null;
}
