import type { functions as reference } from "../fr/functions";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés de la rubrique `functions` en espagnol. Mêmes clés et arguments que `../fr/functions.ts`. */
export const functions: typeof reference = {
  testStates: {
    none: "Sin prueba",
    toVerify: "Por verificar",
    failed: "Con fallos",
    partial: "Escrituras por verificar",
    passed: "Verificada",
  },
  tags: {
    toValidate: "Por validar",
    write: "Escritura",
    missing: "Aún no escrita",
    noInterpreter: "Falta el intérprete",
    noCompile: "No compila",
  },
  accepted: (id: string) => `Función «${id}» aceptada`,
  acceptFailed: "La aprobación no se ha guardado",
  errorLine: (line: number) => `Línea ${line}`,
  errorColumn: (column: number) => `, columna ${column}`,
  errorAt: (place: string, message: string) => `${place}: ${message}`,
  noDescription: "Sin descripción.",
  missingHint: "Declarada en el módulo, pero su archivo aún no existe: pida al agente que la escriba.",
  keptHint:
    "Script conservado por el agente: solo se ejecuta tras su aprobación. Cualquier modificación lo deja de nuevo por validar.",
  accept: "Aceptar",
  try: "Probar…",
  remove: "Eliminar la función…",
  removeTitle: (id: string) => `¿Eliminar la función «${id}»?`,
  removeMessage:
    "Su archivo y su declaración se retiran del módulo; las páginas que la llaman fallarán. La eliminación se guarda en el historial del espacio y se puede deshacer allí.",
  delete: "Eliminar",
  removeFailed: "La función no se ha eliminado",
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
  noTestDeclared: "ninguna prueba declarada",
  verified: (count: number) => `${count} ${plural(count, "verificada", "verificadas")}`,
  failing: (count: number) => `${count} con fallo`,
  toVerify: (count: number) => `${count} por verificar`,
  withoutTest: (count: number) => `${count} sin prueba`,
  readCount: (count: number) => `${count} de lectura`,
  writeCount: (count: number) => `${count} de escritura`,
  verify: (group: string) => `Verificar: ${group}`,
};
