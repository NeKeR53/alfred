import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en espagnol. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  columns: { access: "Acceso", since: "Desde" },
  revokeTitle: (who: string, what: string) => `¿Retirar el acceso de ${who} a ${what}?`,
  revokeMessage: "La próxima vez que se use, Alfred volverá a pedirle su consentimiento antes de permitirlo.",
  revokeConfirm: "Retirar",
  revoked: "Acceso retirado",
  notRevoked: "No se ha retirado el acceso",
  revoke: "Retirar el acceso",
  grantsTitle: "Accesos concedidos",
  grantsDescription:
    "Cuando una página o una función quiere usar un cliente o la función de otro módulo, Alfred le pide su consentimiento una vez y luego lo recuerda.",
  grantsReadFailed: "No se han podido leer los accesos concedidos",
  grantsLoading: "Cargando los accesos…",
  grantsEmptyTitle: "Ningún acceso concedido",
  grantsEmptyDescription: "Ninguna página ha pedido todavía acceso a un cliente o a una función de otro módulo.",
  foldersTitle: "Carpetas del equipo",
  foldersDescription:
    "Carpetas de su ordenador que los módulos pueden leer, modificar y gestionar con Git. Un acceso se retira aquí o en la ficha del módulo.",
  foldersReadFailed: "No se han podido leer las carpetas",
  foldersLoading: "Cargando las carpetas…",
  foldersEmpty: "Ninguna carpeta del equipo está concedida a un módulo.",
  folderDescription: (path: string, module: string, byAgent: boolean, date: string) =>
    `${path} · módulo ${module} · concedida${byAgent ? " por el agente" : ""} el ${date}`,
  revokeFolder: (label: string) => `Retirar el acceso a ${label}`,
  revokeFolderTitle: (label: string) => `¿Retirar el acceso a «${label}»?`,
  revokeFolderMessage: (module: string, path: string) =>
    `${module} ya no podrá leer ni modificar ${path}. Los archivos se quedan en su ordenador.`,
  noSpaceTitle: "Ningún espacio de trabajo abierto",
  noSpaceDescription: "Los accesos pertenecen a un espacio de trabajo: abra uno desde la pantalla de inicio de Alfred.",
};
