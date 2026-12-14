/** Libellés de la rubrique `functions`, en français : la référence des autres langues (`../<langue>/functions.ts`). */
const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

export const functions = {
  testStates: {
    none: "Sans test",
    toVerify: "À vérifier",
    failed: "En échec",
    partial: "Écritures à vérifier",
    passed: "Vérifiée",
  },
  // Ligne d’une fonction
  tags: {
    toValidate: "À valider",
    fromModule: "Module",
    unused: "Aucune page",
    fromSkill: (skill: string) => `Skill ${skill}`,
    fromAgent: "Gardé par l’agent",
    write: "Écriture",
    missing: "Pas encore écrite",
    noInterpreter: "Interpréteur absent",
    noCompile: "Ne compile pas",
  },
  accepted: (id: string) => `Fonction « ${id} » acceptée`,
  acceptFailed: "L’accord n’a pas été enregistré",
  errorLine: (line: number) => `Ligne ${line}`,
  errorColumn: (column: number) => `, colonne ${column}`,
  errorAt: (place: string, message: string) => `${place} : ${message}`,
  noDescription: "Aucune description.",
  missingHint: "Déclarée dans le module, mais son fichier n’existe pas encore : demandez à l’agent de l’écrire.",
  keptHint: "Script gardé par l’agent : il ne tourne qu’après votre accord. Toute modification le remet à valider.",
  accept: "Accepter",
  try: "Essayer…",
  remove: "Supprimer la fonction…",
  removeTitle: (id: string) => `Supprimer la fonction « ${id} » ?`,
  removeMessage:
    "Son fichier et sa déclaration sont retirés du module ; les pages qui l’appellent échoueront. La suppression est enregistrée dans l’historique de l’espace et peut y être annulée.",
  delete: "Supprimer",
  removeFailed: "La fonction n’a pas été supprimée",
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
  noTestDeclared: "aucun test déclaré",
  verified: (count: number) => `${count} ${plural(count, "vérifiée", "vérifiées")}`,
  failing: (count: number) => `${count} en échec`,
  toVerify: (count: number) => `${count} à vérifier`,
  withoutTest: (count: number) => `${count} sans test`,
  readCount: (count: number) => `${count} en lecture`,
  writeCount: (count: number) => `${count} en écriture`,
  verify: (group: string) => `Vérifier : ${group}`,
};
