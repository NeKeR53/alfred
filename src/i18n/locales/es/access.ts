import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en espagnol. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  list: "Lo que cada módulo puede tocar",
  none: "Ningún módulo toca sus carpetas ni sus cuentas.",
  readsAndWrites: "lee y escribe",
  removed: (module: string, what: string) => `${module} ya no toca «${what}»`,
  notRestored: "No se ha restablecido el acceso",
  notRevoked: "No se ha retirado el acceso",
  grantsTitle: "Accesos concedidos",
  grantsReadFailed: "No se han podido leer los accesos concedidos",
  grantsLoading: "Cargando los accesos…",
  foldersTitle: "Carpetas del ordenador",
  foldersReadFailed: "No se han podido leer las carpetas",
  noSpaceTitle: "Ningún espacio de trabajo abierto",
  noSpaceDescription: "Los accesos pertenecen a un espacio de trabajo: abra uno desde la pantalla de inicio de Alfred.",
};
