import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en espagnol. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Módulo ${name} desactivado`,
  hidden: "Oculta",
  readOnly: "Solo lectura",
  openModule: (name: string) => `Abrir la ficha del módulo ${name}`,
  show: (subject: string) => `Volver a mostrar ${subject}`,
  hide: (subject: string) => `Ocultar ${subject}`,
  moveUp: (subject: string) => `Subir ${subject}`,
  moveDown: (subject: string) => `Bajar ${subject}`,
  rename: (subject: string) => `Cambiar el nombre de ${subject}`,
  history: (subject: string) => `Historial de ${subject}`,
  pageSubject: (title: string) => `la página ${title}`,
  sectionSubject: (label: string) => `la sección ${label}`,
  renameSectionTitle: (label: string) => `Cambiar el nombre de la sección «${label}»`,
  renamePageTitle: (label: string) => `Cambiar el nombre de la página «${label}»`,
  renameSubmit: "Cambiar el nombre",
  name: "Nombre",
  tabCount: (count: number) => `${count} ${plural(count, "pestaña", "pestañas")}`,
  sectionsTitle: "Secciones del menú",
  sectionsDescription:
    "El orden y el nombre de las secciones del menú de la izquierda. Las páginas se activan desde la ficha de su módulo (Módulos).",
  sectionsEmpty: "Ninguna sección. Pida al agente que cree una página.",
  tabsTitle: (label: string) => `Pestañas de «${label}»`,
  settingsPagesTitle: "Páginas de Ajustes",
  settingsPagesDescription:
    "Las páginas del espacio de trabajo colocadas en Ajustes, después de los apartados integrados.",
  settingsPagesEmpty: "Ninguna página.",
  pageHistory: {
    change: "Cambio",
    date: "Fecha",
    undoTitle: "¿Volver a la versión anterior a este commit?",
    undoMessage: (message: string) =>
      `La página recupera el contenido que tenía antes de «${message}». Lo que su archivo ha recibido desde entonces se sustituye. Los demás archivos no cambian y no se hace ningún commit.`,
    undoConfirm: "Volver a esta versión",
    undoCancel: "Conservar",
    undone: "Versión anterior recuperada",
    latest: " · última",
    title: (title: string) => `Historial de «${title}»`,
    description: (file: string) => `${file} · commits de su repositorio git; Alfred no crea ninguno`,
    readFailed: "No se ha podido leer el historial",
    emptyTitle: "Ningún commit para esta página",
    emptyDescription: "Sus cambios aparecen aquí una vez confirmados en el repositorio git del espacio.",
    tableLabel: (title: string) => `Cambios de ${title}`,
    undo: "Volver a la versión anterior",
  },
};
