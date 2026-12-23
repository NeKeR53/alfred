import type { functions as reference } from "../fr/functions";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés de la rubrique `functions` en espagnol. Mêmes clés et arguments que `../fr/functions.ts`. */
export const functions: typeof reference = {
  jsonInvalid: (error: string) => `Introduzca una entrada en JSON válido (${error}).`,
  tryTitle: (id: string) => `Probar «${id}»`,
  close: "Cerrar",
  run: "Ejecutar",
  realCall:
    "La llamada es real: la función se ejecuta con sus clientes y su base de datos, y la ejecución queda en el registro.",
  input: "Entrada (JSON)",
  inputPrefilled: "Rellenada a partir del esquema de entrada de la función.",
  inputUndescribed: "La función no describe su entrada.",
  running: "Ejecución en curso…",
  output: "Salida",
  noOutput: "(ninguna salida)",
  runFailed: "La ejecución ha fallado",
  error: "Error",
  blockedMissing: "Función aún no escrita.",
  blockedBroken: "La función no compila.",
  badges: {
    running: "En curso",
    passed: "Superada",
    failed: "Fallo",
    skipped: "Omitida",
    waiting: "En espera",
  },
  outputReceived: "Salida recibida",
  launchWritesTitle: (count: number) => `¿Lanzar ${count} ${plural(count, "prueba", "pruebas")} de escritura?`,
  launchWritesMessage:
    "Estas pruebas modifican de verdad el servicio (creación, comentario, cambio de estado…), sobre los destinos que ha indicado. Solo se lanzan una vez, ahora.",
  launch: "Lanzar",
  verifyTitle: (module: string) => `Verificar las funciones de ${module}`,
  verifyIntro: (count: number) =>
    `Alfred ejecuta ${plural(count, "la prueba declarada", `las ${count} pruebas declaradas`)} por estas funciones, una tras otra. Nada que hacer: solo leen, no cambian nada en el servicio.`,
  verifyIntroWrites: (count: number) =>
    `Alfred ejecuta ${plural(count, "la prueba declarada", `las ${count} pruebas declaradas`)} por estas funciones. Las lecturas empiezan enseguida. Para las escrituras: indique un objetivo de prueba y luego « Lanzar las escrituras ».`,
  verifyProgress: "Progreso",
  readsHint: "Lanzadas al abrir: no cambian nada en el servicio.",
  writesStartedHint: "Lanzadas con su acuerdo, sobre los objetivos indicados.",
  outputsHint: "Lo que devolvió la función, para entender el fallo.",
  launchWrites: "Lanzar las escrituras",
  progress: (passed: number, failed: number) =>
    `Verificación en curso: ${passed} ${plural(passed, "superada", "superadas")}, ${failed} con fallo.`,
  result: (passed: number, failed: number, total: number) =>
    `${passed} ${plural(passed, "superada", "superadas")}, ${failed} con fallo, de ${total} ${plural(total, "prueba", "pruebas")}.`,
  declared: (count: number) => `${count} ${plural(count, "prueba declarada", "pruebas declaradas")}.`,
  readTests: "Pruebas de lectura",
  reads: "Lecturas",
  writeTests: "Pruebas de escritura",
  writes: "Escrituras",
  writesWarning:
    "Estas pruebas modifican el servicio: solo se lanzan con su aprobación. Indique para cada una un destino de prueba (un ticket o un mensaje desechable).",
  targetFor: (target: string, test: string) => `${target} para «${test}»`,
};
