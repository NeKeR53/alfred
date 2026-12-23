import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en espagnol. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Módulo ${name} desactivado`,
  openModule: (name: string) => `Abrir la ficha del módulo ${name}`,
  tabsTitle: (label: string) => `Pestañas de «${label}»`,
  show: (name: string) => `Devolver ${name} al menú`,
  hide: (name: string) => `Ocultar ${name}`,
  nameOf: (name: string) => `Nombre de ${name}`,
  iconOf: (name: string) => `Cambiar el icono de ${name}`,
  openTabs: (name: string) => `Ver las pestañas de ${name}`,
  closeTabs: (name: string) => `Plegar las pestañas de ${name}`,
  shownTitle: "En el menú",
  hiddenTitle: "Ocultas",
  nothingHidden: "No hay nada oculto.",
  allHidden: "Todas sus páginas están ocultas.",
  empty: "El menú se llena con sus módulos",
  chooseModule: "Elegir un módulo",
  inSettings: "En Ajustes",
  pageHistory: {
    change: "Cambio",
    date: "Fecha",
    undoTitle: "¿Volver a la versión anterior a este cambio?",
    undoMessage: (message: string) =>
      `La página recupera el contenido que tenía antes de «${message}». Lo que su archivo ha recibido desde entonces se sustituye. Los demás archivos no cambian.`,
    undoConfirm: "Volver a esta versión",
    undoCancel: "Conservar",
    undone: "Versión anterior recuperada",
    latest: " · última",
    title: (title: string) => `Historial de «${title}»`,
    description: (file: string) => `${file} · versiones guardadas en el historial del espacio`,
    readFailed: "No se ha podido leer el historial",
    emptyTitle: "Ninguna versión guardada para esta página",
    emptyDescription: "Sus cambios aparecen aquí una vez guardados en el historial del espacio.",
    tableLabel: (title: string) => `Cambios de ${title}`,
    undo: "Volver a la versión anterior",
  },
};
