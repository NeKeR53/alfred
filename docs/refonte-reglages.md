# Refonte des Réglages — audit et proposition

## Décisions du 2026-12-23 : nouveaux Réglages, reprise des réglages (lot A0)

Maquette validée par Alexandre le 2026-12-23. La reprise protège les réglages mieux que la lettre du plan, sur ces points :

- **Mémoire, « pas noté »** : rien de nouveau n’est noté, ce qui est déjà noté reste. La reprise n’écrit jamais « jamais »,
  qui sort aussi le passé des synthèses. Effacer passe par « Oublier », avec sa confirmation (`docs/memoire.md`).
- **IA, travail que personne n’a réglé** : il reste sans choix, donc ici. Écrire « ici » couperait le service propre de
  certains modules (`docs/capacites-ia.md`, « Reprise des places »).
- **IA, API incomplète sous un défaut « Sur cet ordinateur » choisi** : elle reste telle quelle. Le travail se fait déjà
  ici, et les modules gardent leur service.
- **Module nouveau** : son service par défaut attend aussi le clic, comme son service recommandé.
- **Réunion** : « La réunion entend Alfred » et « Envoyer mon micro » sont deux réglages indépendants.

## Décisions du 2026-12-23 : le cadre (lot A1)

Les Réglages prennent toute la fenêtre (`SettingsPage` dans un `Modal` de taille `window`, socle-ui 9.2.1). Le menu a 15
rubriques, en quatre groupes : Vous, Alfred, le nom de l’espace, Ordinateur. « Atelier » s’ajoute pour un créateur.
« Premiers pas » disparaît à l’ouverture qui suit sa fin. Les rubriques gardent leur contenu jusqu’à leur lot (A2 à A5).

- **Une seule table** : `src/features/settings/tabs.tsx` dit le nom, le groupe, les onglets, les mots cherchés et le
  chargeur de chaque rubrique. Les anciens liens mènent à la nouvelle place (`currentSettingsTab`, `open.ts`).
- **Chemin de chargement** : le code de la première vue se charge avant la fenêtre, qui se monte une fois, déjà remplie.
  Le code des autres vues suit en arrière-plan, une vue après l’autre. Seul le crochet de la vue ouverte tourne. La
  recherche ne lit que la table et le nom des modules : aucune commande.
- **Panne** : un service muet laisse le menu et la rubrique utilisables. Une rubrique qui plante le dit à sa place, avec
  « Réessayer ».
- **Module** : sa page s’ouvre dans la rubrique « Modules ». Une page qu’il place dans les Réglages s’ouvre depuis la
  ligne « Pages de ce module ». Le lot A4 essaiera de la montrer sur place.
- **Nombre à voir** : à côté du nom, seulement ce qui attend un geste (`counts.ts`), lu en mémoire. Les anciennes
  phrases d’état des rubriques disparaissent.
- **Échap** : la première vide la recherche, la suivante ferme les Réglages.

`tests/settingsRubrics.test.tsx` contrôle que chaque réglage trouvé par la recherche existe dans sa rubrique, et que
chaque vue s’affiche quand le cœur ne répond jamais.

## Décisions du 2026-12-23 : Apparence, Menu, Voix, Raccourcis (lot A2)

Le groupe « Vous » est à la forme de la maquette (socle-ui 9.4.0).

- **Apparence** : une couleur d’accent libre s’écrit au fil du choix, une écriture à la fois ; la dernière couleur gagne.
  La taille du texte s’applique quand le curseur est lâché. Un thème à soi se copie, s’exporte et se supprime dans sa
  fenêtre.
- **Menu** : deux listes, « Dans le menu » et « Masquées ». L’ordre des pages placées dans les Réglages ne se règle plus.
  L’historique d’une page reste dans le menu de son onglet.
- **Voix, trois onglets** : « Alfred parle », « Vous parlez » (dictée, silences, conversation à la voix, venue de
  « Système ») et « En réunion ». La liste des voix de l’ordinateur se lit seulement quand cette voix est choisie.
- **Voix à soi** : l’enregistrement reste connu quand Alfred reprend sa voix (`qwenOwnReference`). Alfred n’enregistre pas
  lui-même cet extrait : il s’ouvre depuis un fichier.
- **Voix d’Alfred choisie sans carte graphique** : elle reste choisie jusqu’à son téléchargement (`voice.settings.set`
  retient la demande), comme dans « Modèles ».
- **Ici ou en ligne** : une seule ligne et un seul état (`src/features/aiModels/works.tsx`). « En ligne » ne remplace
  « ici » qu’après un essai réussi. Une clé connue n’est pas redemandée. Le retour garde le service et le modèle. La liste
  des modèles du service se lit seulement sur demande (« Autres modèles… »).
- **Chemin de chargement** : la dernière valeur connue s’affiche d’abord. La voix, les services et les modèles locaux se
  lisent ensuite, en parallèle. Le micro de réunion se lit à part, dans son onglet.
- **Panne** : un réglage refusé revient à sa valeur et un message le dit. Un état illisible se dit en haut de la rubrique,
  avec « Réessayer ».

## Décisions du 2026-12-23 : Agents, Modèles, Mémoire, Automatisations (lot A3)

Le groupe « Alfred » est à la forme de la maquette (socle-ui 9.4.0).

- **Agents** : une tuile par agent. Elle ouvre sa fiche, où il se supprime ; celles d’Alfred et de Builder ouvrent leur
  fil. « Un nouvel agent est » règle aussi Alfred et chaque agent qui le suit : la page le dit. Les conversations
  archivées n’apparaissent que s’il y en a, les six dernières d’abord.
- **Modèles, « Répondre »** : une carte par harnais, avec la seule chose à faire s’il n’est pas prêt. Ses modèles se
  cochent sur la carte ; au-delà de douze, dans une fenêtre avec recherche. « Peut lire les données secrètes » estampille
  tout le harnais ; un harnais dont seuls certains modèles sont estampillés les nomme. Les API secrètes sont sous
  « Avancé ».
- **Modèles, « Voir, entendre, chercher »** : les neuf travaux, chacun avec sa place et son modèle
  (`src/features/aiModels/SensesTab.tsx`). Le réglage par défaut commun a disparu : chaque travail garde sa place
  d’avant. La vue de tous les modules a disparu aussi : le choix d’un module est sur sa page
  (`src/features/aiModels/moduleFeatures.tsx`).
- **D’où viennent les modèles** : revenir à Hugging Face efface l’adresse du miroir et son jeton. Alfred demande un accord
  si un jeton est rangé.
- **Mémoire** : une barre par semaine sur un an (`memory.weeks`). La poignée règle la durée des textes complets. Alfred
  demande un accord seulement si des textes partent. La pause n’a pas de durée : le cœur connaît « en pause » ou non.
- **Automatisations** : le jour en ligne de temps, puis une seule liste. En cours, en échec, puis par heure. Un échec
  propose « Réparer ».
- **Tailles** : en Go de 1 000, comme `FormattedValue` de socle-ui.
- **Chemin de chargement** : la dernière valeur connue s’affiche d’abord. Alfred paraît avant les fiches de l’espace ; un
  harnais muet n’arrête pas les deux autres ; la mémoire et ses semaines se lisent ensemble.
- **Panne** : un choix refusé ou abandonné remontre la valeur réelle. Un état illisible se dit à sa place, jamais comme une
  absence.

## Décisions du 2026-12-23 : Modules, Skills, Comptes, Accès, Sauvegardes (lot A4)

Le groupe de l’espace est à la forme de la maquette (socle-ui 9.4.0). Un « marketplace » s’appelle « source » à l’écran.

- **Modules, « Installés »** : une tuile par module de l’espace, ceux faits ici et ceux qu’on a masqués compris. Une tuile
  montre la seule chose que le module attend : finir son réglage, se mettre à jour, voir un partage en échec.
- **Modules, « Découvrir »** : un morceau par source. Un module proposé par deux sources n’a qu’une tuile, chez la première.
  Retirer une source demande un accord : ses modules restent.
- **Page d’un module** (`ModuleSettings.tsx`) : ce qui l’attend, ses pages, son agent, ses comptes, ce qu’il peut toucher,
  l’IA et les programmes qu’il utilise, puis ses interrupteurs, ses données et sa version. L’export et l’import de ses
  données sont ici, plus dans Sauvegardes. « En faire ma version » se propose à un créateur, ou si la source n’est plus là.
- **Skills** : trois onglets, l’espace, l’ordinateur, les sources. Un interrupteur coupe un skill sans le retirer.
- **Comptes** (`AccountsRubric.tsx`, `accountRows.ts`) : une ligne par compte ou clé, ceux à réparer d’abord, la réparation
  sous la ligne. « Garder et essayer » garde la clé puis essaie le compte : le cœur ne sait pas essayer une clé qu’il ne
  garde pas. Le menu compte les mêmes lignes à réparer.
- **Accès** (`accesses.tsx`) : un module, un trait, ce qu’il touche. Une croix retire tout de suite, « Annuler » remet
  (`grants.restore`, et le nom du dossier dans `folders.grant`). Un compte relié n’a pas de croix : il se règle dans
  Comptes.
- **Sauvegardes** : la chaîne « ordinateur → disque », une barre par jour, soixante au plus. Un jour à plusieurs copies
  laisse choisir laquelle.
- **Chemin de chargement** : tout vient d’abord du store des modules, déjà en mémoire. Aucun service n’est appelé avant un
  geste. Une source ou un compte muet le dit sur sa ligne et ne retient pas les autres.

## Décisions du 2026-12-23 : Espaces, Système, Atelier, Premiers pas (lot A5)

- **Espaces** : un dossier dessiné par espace, l’ouvert d’abord avec ses modules (`FolderCards`). Le nom se change sur
  place. Le contenu d’un espace fermé n’est pas lu : son dossier est vide.
- **Fermer un espace** : sans confirmation, car rien n’est effacé. S’il y a un travail en cours, la garde habituelle
  demande avant (`confirmLeaving`). L’espace ouvert ne se supprime plus : on le ferme, ou on en ouvre un autre.
- **Supprimer un espace fermé** : la confirmation garde ses deux choix, le retirer de la liste ou le mettre à la
  corbeille.
- **Système** : trois choix dessinés. Une valeur que le système n’a pas su dire ne se montre pas choisie. Un refus rend
  le choix d’avant. « Revoir l’accueil » vient d’Espaces.
- **Créer des modules** : sans le droit d’écrire dans une source, le choix est grisé, dit pourquoi et se vérifie là.
- **Atelier, éditeur** : VS Code, Zed ou une commande. Une commande déjà écrite reste telle quelle. Une commande vide
  retire l’éditeur.
- **Atelier, « Revenir avant »** : la confirmation reste, car les réglages changés depuis sont remplacés sans retour.
- **Atelier, diagnostic** : la copie contient des versions seulement, ni nom, ni chemin, ni clé.
- **Premiers pas** : cinq questions, une à la fois. L’étape « Tester vos comptes » et « Ce qui attend un geste » sont
  retirées : le menu compte déjà ce qui attend, à côté de Modules et de Comptes.
- **Premiers pas, « Où travaille l’IA ? »** : « Sur cet ordinateur » n’écrit rien si l’IA y est déjà. « En ligne » mène à
  Modèles : aucun travail ne part en ligne sans un choix fait là. L’étape est faite si un travail a sa place choisie, ou
  si la question a sa réponse.
- **Premiers pas, « Plus tard »** pour la copie compte comme une réponse. Les réponses se gardent sur cet ordinateur.

## Décisions du 2026-12-23 : nettoyage (lot A6)

- **Écrans retirés** : l’ancienne fiche d’un module, ses pages par compte et l’ancienne fenêtre d’un service. Leur code,
  leurs essais et leurs textes partent dans les cinq langues.
- **Comptes** : la fenêtre d’un compte montre de nouveau l’aide du module (où trouver la clé). Le lot A4 l’avait perdue.
- **« Source »** remplace « marketplace » dans tous les textes de l’écran et du cœur. Le mot reste dans les noms de
  fichiers (`marketplace.json`), dans `plugin@marketplace`, dans les commandes, dans les consignes des agents, et comme
  mot cherché dans les Réglages.
- **Messages du cœur** : chaque chemin cité mène à la rubrique d’aujourd’hui (« Réglages › Comptes »). Un compte à choisir
  pour une page mène à « Refaire la mise en route », sur la page du module.
- **Documentation des agents** : mêmes chemins. Le secret d’un webhook, les tâches de fond et les états sont sur la page
  Activité ; les essais d’une fonction et la publication sont sur la page Création.

Ce qui suit est l’audit du 2026-12-01.

Date : 2026-12-01. Statut : proposition, rien n'est implémenté.

## 1. Constat

### 1.1 Les Réglages portent trois choses différentes

La modale Réglages a 12 rubriques, plus les pages de l'espace. Elles mélangent :

| Nature | Rubriques | Ce que socle-ui prévoit |
|---|---|---|
| Préférences (un choix qui s'applique tout de suite) | Général, Apparence, Ordre du menu, Agent, Voix | `SettingsPage` |
| Collections à gérer (chercher, filtrer, ouvrir une fiche) | Modules, Marketplace, Mots de passe et clés, Scripts de l'agent | `ListPage` + `Drawer` (recette « Liste et fiche ») |
| Suivi de ce qui tourne seul | Automatisations, États, Journal, tâches de fond, partage en équipe | `Page` + `PageGrid` (recette « Tableau de suivi »), `LogViewer` |

La spec de `SettingsPage` exclut « une longue liste qu'on cherche, trie et filtre ». Modules le fait quand même : recherche, filtre en `Select`, écran liste et écran fiche avec un bouton « Tous les modules » ([ModulesSettings.tsx:59](../src/features/modules/ModulesSettings.tsx), [:624](../src/features/modules/ModulesSettings.tsx)). C'est une petite app dans une rubrique.

### 1.2 La fiche d'un module est un assemblage de 8 crochets

La fiche assemble 10 sections venues de 8 fichiers ([ModulesSettings.tsx:281-295](../src/features/modules/ModulesSettings.tsx)). Chaque crochet lit ses données seul, écoute ses événements seul et rend `null` pendant le chargement. Résultat : la fiche se construit par à-coups, et une section peut manquer sans le dire.

La liste des actions d'un module compte jusqu'à 11 entrées (configurer, exporter, figer, modifier sur place, publier, détacher, fusionner, scinder, retirer…) ([:392-451](../src/features/modules/ModulesSettings.tsx)). Huit étiquettes d'état possibles par ligne ([:367-386](../src/features/modules/ModulesSettings.tsx)).

### 1.3 La synchro : pas de couche de données commune

Chaque section appelle `invoke` et écoute des événements natifs elle-même. Problèmes relevés :

1. **Rechargements doublés, sans délai d'attente.** `journal:changed` relance deux lectures dans Automatisations ([AutomationsSettings.tsx:674](../src/features/automations/AutomationsSettings.tsx), [:683](../src/features/automations/AutomationsSettings.tsx)), plus ModuleAutomations et Scripts. Seul le Journal regroupe les événements (250 ms).
2. **Lecture puis événement puis relecture.** Après une action, `act()` relit, puis l'événement relit encore ([AutomationsSettings.tsx:692](../src/features/automations/AutomationsSettings.tsx), [ModuleAutomations.tsx:349](../src/features/automations/ModuleAutomations.tsx)).
3. **Cascade à l'import d'un module.** `refreshSpace` + `loadUpdates` à la main, puis l'effet `installedKey`, puis la signature de `useModuleUpdates` : deux lectures des mises à jour, deux du catalogue ([MarketplaceSettings.tsx:123](../src/features/modules/MarketplaceSettings.tsx), [:160](../src/features/modules/MarketplaceSettings.tsx)).
4. **Deux vérifications réseau des marketplaces** : une à chaque ouverture de la rubrique, une toutes les 30 min ([MarketplaceSettings.tsx:117](../src/features/modules/MarketplaceSettings.tsx), [useModuleUpdates.ts:73](../src/features/modules/useModuleUpdates.ts)). La rubrique Modules en lance une troisième à son ouverture ([ModulesSettings.tsx:170-175](../src/features/modules/ModulesSettings.tsx)).
5. **L'état « à configurer » se calcule dans l'interface** à partir de trois sources : `useModuleSetup`, `useClients` et le snapshot ([ModulesSettings.tsx:324-331](../src/features/modules/ModulesSettings.tsx)). Avant la première lecture du parcours, une autre règle s'applique : l'étiquette peut changer seule.
6. **Tout lire, puis filtrer.** Tâches de fond (200 au plus, tous modules), planifications, webhooks, Python : une tâche d'un module peut sortir de la fenêtre des 200 ([ModuleJobs.tsx:56](../src/features/jobs/ModuleJobs.tsx)).
7. **Partage en équipe** : visible seulement dans la fiche du module ([TeamSync.tsx](../src/features/teamSync/TeamSync.tsx)). Un échec de synchro (toutes les 2 min) ne se voit nulle part ailleurs : ni dans la liste, ni en notification.
8. **Voix : trois sources pour le même état** (`config`, `status`, store `useVoice`), lues de façon différente selon le réglage ([VoiceSettings.tsx:422](../src/features/voice/VoiceSettings.tsx) contre [:431](../src/features/voice/VoiceSettings.tsx)).
9. **États** : changer la fraîcheur ne met pas à jour la colonne du tableau, et l'erreur n'est pas attrapée ([StatesSettings.tsx:140](../src/features/states/StatesSettings.tsx)).
10. **Accès accordés** ne se relit qu'au bouton « Actualiser » : aucun événement ([SpaceSettings.tsx:537](../src/features/space/SpaceSettings.tsx)).

### 1.4 Un même concept, deux endroits

| Concept | Endroit 1 | Endroit 2 |
|---|---|---|
| Automatisations | Rubrique Automatisations (modèle, états, secret webhook) | Section Automatisations de la fiche module (autre modèle, autres états, autre secret) |
| Activer un module | Fiche module, interrupteur | Ordre du menu, « Réafficher » ([NavigationSettings.tsx:142](../src/features/navigation/NavigationSettings.tsx)) |
| Accès aux dossiers | Général › Accès accordés | Fiche module › Dossiers du poste |
| Identifiants | Mots de passe et clés | Fiche module › Comptes |
| Contenu d'un module | Fiche module | Fiche d'une offre du Marketplace, recopiée en lecture seule |
| Exécutions passées | Journal | Historique des automatisations, Exécutions des scripts |

### 1.5 Le choix de l'agent

Rubrique Agent : 7 sections. Avec 3 harnais installés, la section « Modèle et raisonnement » montre jusqu'à 12 listes déroulantes à la suite : modèle et raisonnement par harnais, puis harnais, modèle et raisonnement du nommage ; « Dans les pages » en ajoute 3 ([AgentSettings.tsx:398-449](../src/features/agentSettings/AgentSettings.tsx), [:233-306](../src/features/agentSettings/AgentSettings.tsx)). Le même choix (harnais, modèle, raisonnement) a trois formes :

- dans la conversation : un volet avec boutons radio, une liste et un curseur à crans ([ModelPicker.tsx](../src/features/agent/panel/ModelPicker.tsx), [EffortSlider.tsx](../src/features/agent/panel/EffortSlider.tsx)) ;
- dans les Réglages : une liste par valeur, sur des lignes séparées ;
- pour le nommage et les pages : trois listes qui apparaissent l'une après l'autre.

Le curseur règle 3 à 5 niveaux nommés. Ce n'est pas une valeur approximative : un curseur n'est pas le bon contrôle. L'autonomie est une liste aux libellés longs (« Libre dans ses dossiers, accord ailleurs »). AgentSettings utilise encore `Dialog` et `SearchField`, noms dépréciés.

Note : le volet actuel vient de D-380 (2026-11-24), validé à l'époque. Le changer passe par `/design propose`.

## 2. Proposition

### 2.1 Principe : un lieu par nature de chose

| Lieu | Contenu | Gabarit |
|---|---|---|
| **Réglages** (modale) | Préférences seules : Général, Apparence et menu, Agent, Voix, Accès | `SettingsPage` |
| **Page Modules** (barre latérale) | Onglets fixes : Installés, Catalogue, Comptes et clés | Recette « Liste et fiche » |
| **Page Activité** (barre latérale) | Onglets fixes : Suivi, Historique | Recette « Tableau de suivi », `LogViewer` |

Les Réglages passent de 12 rubriques à 5.

### 2.2 Page Modules

- **Installés** : `ListPage` en tableau. Colonnes typées : nom, origine, version, état (un seul `Badge`, le plus important), partage. Filtres de `ListPage` à la place du `Select` « Afficher ».
- **Fiche** dans le `Drawer` : en-tête (nom, origine, version, action principale « Terminer la configuration » ou « Mettre à jour »), puis sections fixes dans le même ordre pour tous : Configuration, Pages, Comptes, Fonctions, Automatisations, Partage en équipe, Dépendances, Données (dossiers, Python, tâches). Une section vide dit « Aucun… », elle ne disparaît pas.
- **Actions** : 3 visibles au plus ; le reste dans « … », regroupé (Version : figer, détacher, modifier sur place ; Publication : publier ; Organisation : fusionner, scinder ; Retirer, en `danger`).
- **Catalogue** : la même fiche, en lecture seule, avec « Importer ». Un seul composant de fiche, deux modes. Les sources (marketplaces branchés) passent dans « … » de l'en-tête.
- **Comptes et clés** : le coffre et les comptes des services, en une liste. Fin du doublon avec la fiche.
- **Activer un module** : seulement dans la fiche. L'Ordre du menu ne réactive plus de module ; il dit « Module désactivé » avec un lien vers la fiche.

### 2.3 Page Activité

- **Suivi** : un bloc par élément qui tourne seul : automatisations (de l'espace et des modules, **un seul modèle**), états rafraîchis, tâches de fond, partages en équipe, scripts à valider. Filtre `SegmentedControl` : Tout, En échec (n), En cours (n), À valider (n).
- **Historique** : le Journal (`LogViewer`), filtrable par source. Il remplace l'historique des automatisations et les exécutions des scripts.
- Un échec de partage en équipe se voit ici et par une notification.

### 2.4 Rubrique Agent : un seul sélecteur, un seul rythme

**Un composant `AgentChoice`** sert partout : conversation, réglage par défaut, nommage, pages. Deux pastilles `ChatOptionButton`, chacune ouvre un `DropdownMenu` à choix coché (le modèle de D-371, déjà utilisé pour l'autonomie) :

```
[ Opus 5.5 ▾ ]  [ Élevé ▾ ]
```

- Pastille modèle : une section par harnais installé (titre « Claude Code », « Codex », « OpenCode »), un élément par modèle affiché. Le harnais se déduit du modèle : plus de boutons radio. Harnais fixé : les autres sections restent visibles, inactives avec leur raison (`disabledReason`). En pied : « Choisir les modèles affichés… ».
- Pastille raisonnement : les seuls niveaux du modèle, « Par défaut » en premier. Absente si le modèle n'a qu'un niveau.
- Plus de curseur. Plus de `Select` de modèle.

**La rubrique Agent devient :**

| Section | Lignes |
|---|---|
| Harnais | Une ligne `item` par harnais : état en `Badge` (Connecté, Non connecté, Non installé), version, action « Modèles affichés ». |
| Par défaut | Une ligne « Conversations » : `AgentChoice`. Une ligne « Nommage » : `AgentChoice` ou « Comme les conversations ». Une ligne « Pages et fonctions » : idem. |
| Autonomie | Trois choix visibles avec leur description (voir 2.5). |
| Éditeur de texte | Inchangé. |
| Conversations archivées | Inchangé. |

On passe de 12 à 15 listes à 3 lignes de choix.

### 2.5 Règles de rythme pour toute l'app

1. Un contrôle par idée. Une valeur composée (harnais + modèle + raisonnement) = un seul contrôle, le même partout.
2. Une échelle de niveaux nommés = un choix coché, jamais un curseur. Le curseur reste pour une valeur continue (volume, seuil).
3. 2 à 4 choix qu'on veut tous voir, avec description = boutons radio. Une liste déroulante seulement au-delà de 5 choix ou pour des valeurs courtes.
4. Une ligne = un libellé de 4 mots au plus + une description d'une phrase.
5. Un état = un seul `Badge` par ligne (le plus grave). Le détail va dans la fiche.
6. Une section garde sa place, même vide, même en chargement (`Skeleton`).
7. Rien ne s'applique deux fois : une action ne relit pas ce que son événement va relire.

### 2.6 Couche de données (la correction de la synchro)

1. **Un store par domaine** (modules, automatisations, états, agent, voix). Seul le store appelle `invoke` et écoute les événements. Les composants lisent des sélecteurs.
2. **Un regroupement unique** des événements (250 ms) dans chaque store, comme le Journal le fait déjà.
3. **Une action ne relit pas** : elle attend l'événement du cœur. Mise à jour optimiste, retour arrière en cas d'échec.
4. **Le cœur calcule l'état d'un module** : une commande `modules.overview` rend, par module, état de configuration, mise à jour, publication, partage, nombre d'automatisations en échec. Plus de calcul à trois sources dans l'interface.
5. **Une seule vérification réseau des marketplaces**, tenue par le store (ouverture d'Alfred, toutes les 30 min, bouton « Vérifier »).
6. **Lectures par module côté cœur** (`jobs.list { module }`, `schedules.list { module }`…), sans plafond global.
7. Voix : une seule source, `status`.

## 3. Ordre proposé

| Lot | Contenu | Risque | Visible pour l'utilisateur |
|---|---|---|---|
| 0 | `/design check`, puis `/design propose` : `AgentChoice` (remplace D-380), ligne de choix radio dans `SettingsPage` (aujourd'hui absente : « Hors design »), Modules et Activité en pages | Nul | Non |
| 1 | Couche de données (2.6), sans changer l'interface | Moyen | Oui : fin des clignotements et des états faux |
| 2 | `AgentChoice` dans la conversation et la rubrique Agent | Faible | Oui |
| 3 | Page Modules (Installés, Catalogue, Comptes et clés) | Élevé | Oui |
| 4 | Page Activité, fusion des deux modèles d'automatisation | Élevé (cœur) | Oui |
| 5 | Réglages réduits à 5 rubriques, nettoyage (fichiers partagés, noms dépréciés) | Faible | Oui |

Le lot 1 corrige la synchro seul. Il ne dépend d'aucun choix de design.

## 4. Points hors design (à proposer)

- Ligne de réglage à choix radio avec descriptions : `SettingsPage` n'a que `switch`, `select`, `text`, `action`, `item`, `info`.
- `AgentChoice` : deux `ChatOptionButton` + `DropdownMenu` à sections. Les composants existent ; l'assemblage contredit D-380.
- Pied de menu « Choisir les modèles affichés… » dans un `DropdownMenu` à choix coché : à vérifier dans la spec.
