/** Notifications du système et fenêtres de page. */

import { frameBase, notifySystem, openPageWindow } from "../../lib/native";

export const deskCore = {
  openPageWindow: (...args: Parameters<typeof openPageWindow>) => openPageWindow(...args),
  frameBase: (...args: Parameters<typeof frameBase>) => frameBase(...args),
  notifySystem: (...args: Parameters<typeof notifySystem>) => notifySystem(...args),
};
