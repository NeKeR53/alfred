/**
 * Appels à Tauri : fenêtre courante, glisser-déposer, inspecteur, boîte de dialogue. Sans `lib/native` : les réglages de
 * socle-ui le chargent, et ne doivent pas l’entraîner avec eux.
 */

export type TauriWindow = import("@tauri-apps/api/window").Window;

export const tauriCore = {
  currentWindow: async (): Promise<TauriWindow> => {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return getCurrentWindow();
  },
  onDragDrop: (handler: (payload: unknown) => void) =>
    import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview().onDragDropEvent((event) => handler(event.payload)),
    ),
  openDevtools: () => import("@tauri-apps/api/core").then(({ invoke }) => invoke("alfred_open_devtools")),
  closeHides: async () => {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<boolean>("alfred_close_hides");
  },
  ask: async (...args: Parameters<typeof import("@tauri-apps/plugin-dialog").ask>) => {
    const { ask } = await import("@tauri-apps/plugin-dialog");
    return ask(...args);
  },
};
