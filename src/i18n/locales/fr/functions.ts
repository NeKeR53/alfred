/** Libellés de la rubrique `functions`, en français : la référence des autres langues (`../<langue>/functions.ts`). */
const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

export const functions = {
  // Ligne d’une fonction
  // Essai d’une fonction
  jsonInvalid: (error: string) => `Saisissez une entrée en JSON valide (${error}).`,
  tryTitle: (id: string) => `Essayer « ${id} »`,
  close: "Fermer",
  run: "Exécuter",
  realCall:
    "L’appel est réel : la fonction s’exécute avec ses clients et sa base, et l’exécution s’inscrit au journal.",
  input: "Entrée (JSON)",
  inputPrefilled: "Préremplie d’après le schéma d’entrée de la fonction.",
  inputUndescribed: "La fonction ne décrit pas son entrée.",
  running: "Exécution en cours…",
  output: "Sortie",
  noOutput: "(aucune sortie)",
  runFailed: "Échec de l’exécution",
  error: "Erreur",
  // Vérification des tests
  blockedMissing: "Fonction pas encore écrite.",
  blockedBroken: "La fonction ne compile pas.",
  badges: {
    running: "En cours",
    passed: "Réussi",
    failed: "Échec",
    skipped: "Passé",
    waiting: "En attente",
  },
  outputReceived: "Sortie reçue",
  launchWritesTitle: (count: number) => `Lancer ${count} ${plural(count, "test", "tests")} d’écriture ?`,
  launchWritesMessage:
    "Ces tests modifient vraiment le service (création, commentaire, changement d’état…), sur les cibles que vous avez indiquées. Ils ne se lancent qu’une fois, maintenant.",
  launch: "Lancer",
  verifyTitle: (module: string) => `Vérifier les fonctions de ${module}`,
  verifyIntro: (count: number) =>
    `Alfred lance les ${count} ${plural(count, "test déclaré", "tests déclarés")} par ces fonctions, l’un après l’autre. Rien à faire : ce sont des lectures, elles ne changent rien chez le service.`,
  verifyIntroWrites: (count: number) =>
    `Alfred lance les ${count} ${plural(count, "test déclaré", "tests déclarés")} par ces fonctions. Les lectures partent tout de suite. Pour les écritures : indiquez une cible de test, puis « Lancer les écritures ».`,
  verifyProgress: "Avancement",
  readsHint: "Lancées à l’ouverture : elles ne changent rien chez le service.",
  writesStartedHint: "Lancées avec votre accord, sur les cibles indiquées.",
  outputsHint: "Ce que la fonction a rendu, pour comprendre l’échec.",
  launchWrites: "Lancer les écritures",
  progress: (passed: number, failed: number) =>
    `Vérification en cours : ${passed} ${plural(passed, "réussi", "réussis")}, ${failed} en échec.`,
  result: (passed: number, failed: number, total: number) =>
    `${passed} ${plural(passed, "réussi", "réussis")}, ${failed} en échec, sur ${total} ${plural(total, "test", "tests")}.`,
  declared: (count: number) => `${count} ${plural(count, "test déclaré", "tests déclarés")}.`,
  readTests: "Tests de lecture",
  reads: "Lectures",
  writeTests: "Tests d’écriture",
  writes: "Écritures",
  writesWarning:
    "Ces tests modifient le service : ils ne se lancent qu’avec votre accord. Indiquez pour chacun une cible de test (un ticket ou un message jetable).",
  targetFor: (target: string, test: string) => `${target} pour « ${test} »`,
  // Bilan d’un groupe
};
