import { useShell } from "../../shell/store";

type Keys = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "repeat">;

const isMac = () => {
  const platform = useShell.getState().info?.platform;
  if (platform) return platform === "macos";
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
};

/** Cmd+Maj+D sous macOS, Ctrl+Maj+D ailleurs ; ni Option, ni répétition. */
export function isDictationKey(event: Keys, mac = isMac()): boolean {
  if (event.key.toLowerCase() !== "d" || !event.shiftKey || event.altKey || event.repeat) return false;
  return mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
}
