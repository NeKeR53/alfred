# Lire et répondre dans le tchat d’un appel : Teams, Jabber ou tout autre outil

Date : 2026-12-21. État : analyse seule. Aucun code, aucun visuel, aucune installation.

**Rien n’a été essayé sur un vrai Teams ni un vrai Jabber.** Chaque point dit d’où il vient :

- **[P]** prouvé : écrit dans une source officielle, ou lu dans le code d’Alfred.
- **[T]** mesuré par un tiers, sur son poste. Pas refait ici.
- **[D]** déduit.
- **[?]** non vérifié.

## 1. Réponse directe

**Oui pour Teams, probablement. Jabber est incertain. Mais « Agent Desktop » n’est pas la bonne pièce à mettre dans Alfred.**

- Il lit l’écran par l’arbre d’accessibilité de Windows (UI Automation). C’est la bonne voie.
- Alfred peut lire cet arbre lui-même : il utilise déjà la crate `windows`, il manque sa partie accessibilité. [P]
- Une lecture écrite pour le tchat est plus sobre qu’un outil général qui peut cliquer partout.
- L’accès par API est à écarter sans accord de l’entreprise.
- Le besoin vaut pour **tout outil d’appel** (précision d’Alexandre, 2026-12-21). Le socle est donc commun : § 8.
- Alfred prépare la réponse. Alexandre décide. Rien ne part seul.

## 2. Ce qu’exclut « on ne peut pas se connecter dessus »

- **Microsoft Graph.** Les droits `Chat.Read` et `ChatMessage.Send` délégués n’exigent pas, par nature, un
  administrateur [[1]](#sources). Mais le réglage géré par Microsoft, qui est celui des nouveaux locataires, retire
  `Chat.Read` et `Chat.ReadWrite` de ce qu’un utilisateur peut accepter seul [[2]](#sources). L’entreprise peut aussi tout
  fermer. [P] Le réglage réel de l’entreprise est inconnu. [?]
- **Bot de réunion.** Teams détecte les bots externes. L’administrateur peut exiger une approbation ou les bloquer
  [[3]](#sources). [P] Un bot est aussi un participant de plus, visible.
- **API locale de Teams** (celle du Stream Deck). Elle sert au micro, à la caméra, à la main levée, aux réactions et à
  quitter [[4]](#sources). La page ne cite aucune lecture du tchat. [P] Un administrateur peut la couper.
- **Jabber.** Les échanges passent par le serveur de l’entreprise. Un autre client XMPP ou un SDK demande des accès à
  ce serveur. [D] L’état actuel du SDK n’est pas confirmé. [?]
- **Webex.** Son API lit les messages avec un jeton de l’utilisateur [[5]](#sources). Elle ne lit pas Jabber. À revoir
  seulement si l’entreprise passe à Webex.

**Lire ce qui est affiché n’est pas une API.** Cela ne demande aucun compte. Cela ne donne pas pour autant le droit de
le faire : voir § 7.

## 3. « Agent Desktop » : quel outil

Plusieurs projets portent ce nom. Le principal est **`vercel-labs/agent-desktop`**.

| Point | Constat (2026-12-21) |
| --- | --- |
| Origine | Dépôt de Vercel Labs. L’ancien `lahfir/agent-desktop` renvoie au même dépôt. Les autres trouvés sont surtout des copies. `crowecawcaw/agent-desktop` est un autre projet, petit et sans licence déclarée. [P] |
| Authenticité | Le paquet npm `agent-desktop` 1.4.1 pointe vers ce dépôt. Il porte une attestation de provenance. Elle est présente, je ne l’ai pas vérifiée par cryptographie. [P] |
| État | Très actif. Version 1.4.1 du 2026-12-09. Licence Apache-2.0. [P] |
| Windows | Windows 10 1809 ou plus récent, x64 et ARM64. [P] |
| Lecture | Arbre UI Automation rendu en JSON. Aucun modèle dedans. Captures d’écran possibles aussi. [P] |
| Installation | Le paquet npm télécharge un exécutable après l’installation. **Cet exécutable n’est pas signé** : SmartScreen, l’antivirus ou Smart App Control peuvent le bloquer [[6]](#sources). [P] |
| Droits | Pas d’administrateur pour une application lancée normalement. [P] |

**Pourquoi ne pas l’embarquer.**

- Il ouvre tout le bureau : clics, clavier, presse-papiers, fenêtres. Il a un mode `--read-only`, mais il lit alors toutes
  les applications. [P]
- Son attente relit l’écran toutes les 100 ms environ. Il attend un texte **connu**, pas « un nouveau message ». [P]
- Une fenêtre réduite n’est pas pilotable. Une fenêtre derrière une autre l’est. [P]
- Écrire sans prendre le focus dans une page Chromium n’est pas réglé : demande ouverte nº 395 [[7]](#sources). [P]
- Aucun essai avec Teams ou Jabber n’a été trouvé dans sa documentation. [?]

Il reste une bonne référence. Ses mesures publiques évitent des erreurs (§ 5).

## 4. Comparaison des voies

« Solidité » : tenue aux mises à jour de Teams ou de Jabber. Hors mention, aucune voie locale ne demande
l’administrateur, mais toutes demandent l’accord de l’entreprise.

| Voie | Ce qu’elle lit | Écrit ? | Fenêtre cachée ou réduite | Vitesse | Solidité |
| --- | --- | --- | --- | --- | --- |
| **Accessibilité (UIA)** | Tchat, auteur, heure. Sous-titres s’ils sont affichés [D]. Pas la voix. | Oui, fragile : focus | Derrière : oui en principe. Réduite : presque rien [T] | 18 ms par lecture sur Teams web [T] | Moyenne |
| **Navigateur ou WebView2 par port de débogage** | Toute la page | Oui | Oui [D] | Rapide | Faible |
| **Capture et OCR** | Texte visible. Auteur et heure à deviner. | Non | Réduite : non | 0,24 s pour une page A4 sur Mac [P] ; Windows [?] | Moyenne |
| **Sous-titres Teams** | Voix, nom de la personne. Pas le tchat. | Non | Panneau affiché | Direct | Moyenne |
| **Notifications Windows** | Début du message, auteur | Non | Oui | Rapide | Faible |
| **Son du PC, puis transcription locale** | Voix. **Jamais le tchat.** | À voix haute (AP-13) | Oui | Suit la parole | Bonne |
| **API officielles** | Tchat complet | Oui | Oui | Rapide | Bonne |
| **Presse-papiers, geste de l’utilisateur** | Ce qu’il copie | Il colle | Non | Un geste | **Très bonne** |
| **Fichiers locaux** | Historique | Non | Oui | — | Faible |

### Accessibilité

- Chromium 138 et suivants donne un vrai arbre UIA sous Windows, d’office [[8]](#sources). [P]
- **Teams dans le navigateur.** Un projet tiers a lu un vrai tchat de réunion [[9]](#sources). La liste a l’identifiant
  `chat-pane-list`. Chaque message a un corps, un auteur et un identifiant qui contient l’heure. 80 nœuds en 18 ms. [T]
  L’onglet doit être l’onglet actif de sa fenêtre. [T] C’était le tchat d’une réunion **passée**.
- **Nouveau Teams (bureau).** Le même projet atteint la page de l’application, avec les mêmes classes. Il n’était pas
  connecté : aucun message lu. [T] Le même contenu y est probable. [D]
- **Jabber.** Depuis la version 12, l’historique du tchat est un composant Chrome, dans un fil à part [[10]](#sources). [T]
  Le lecteur NVDA n’y accédait pas au départ. Le ticket a été fermé en 2023. Cisco annonce des progrès pour les
  lecteurs d’écran en 15.0 et 15.1 (résumé de recherche ; notes non ouvertes, accès refusé). La structure réelle est
  inconnue. [?]
- Une application lancée en administrateur ne se lit pas depuis Alfred. [P]

### Port de débogage

Playwright le documente pour WebView2 [[11]](#sources). **À écarter.** Il faut relancer Teams avec un réglage de développeur.
Le port donne à tout programme du poste la session complète de Teams. Dans une entreprise, cela ressemble à un vol de
session. Même refus pour les projets qui réutilisent le service interne de Teams avec la session de l’utilisateur.

### Capture et OCR

Alfred a déjà un OCR local (`src-tauri/src/ocr.rs`). Il sert de secours si Jabber ne donne rien. L’organisateur Teams
Premium peut interdire la capture : la fenêtre sort alors noire [[12]](#sources). [P] **Alfred ne contourne pas ce réglage.**

### Sous-titres

Teams les affiche en direct, avec les noms, sauf si la personne se cache. Il ne les garde pas [[13]](#sources). [P]
L’administrateur peut les retirer. Ils complètent la voix. Ils ne remplacent pas le tchat.

### Notifications

L’API de Windows demande une capacité dans le manifeste d’application et l’accord de l’utilisateur [[14]](#sources). [P]
Alfred devrait sans doute avoir une identité de paquet. [D] Le texte est un aperçu. Teams a un réglage pour les montrer
ou non pendant un appel [[15]](#sources). Bon signal, mauvaise source.

### Son du PC

Alfred le fait déjà, pour Teams comme pour Jabber. Le code capte la sortie par défaut de Windows (WASAPI). [P] Une
question **dite** est donc couverte par AP-13, à essayer sous Windows. Une question **écrite** ne l’est pas.

### Fichiers locaux

Des sources non officielles décrivent une base Jabber, chiffrée depuis la 11.9. [?] L’entreprise peut couper
l’historique (`Disable_IM_History`). **À écarter** : déchiffrer serait contourner une protection. Même règle pour le cache
de Teams.

## 5. Lire sans gêner l’appel

**Avant l’appel.** Alexandre ouvre le tchat dans sa propre fenêtre. Teams le permet pendant une réunion
[[16]](#sources). [P] Il la laisse ouverte, même derrière une autre. Il ne la réduit pas.

**Chemin de chargement.**

1. **Premier affichage.** L’appui montre « Je lis le tchat… » tout de suite. Rien n’attend Teams.
2. **Choix de la fenêtre.** Alexandre désigne la fenêtre une fois. Alfred ne parcourt pas les autres conversations.
3. **Première lecture.** Alfred cherche la liste des messages, hors du fil principal, avec un délai. L’arbre Chromium
   peut arriver en retard : 10 à 25 s au premier contact, selon Agent Desktop. [P] Alfred réessaie et le dit.
4. **Suite.** Alfred s’abonne aux changements de cette **seule liste** (`StructureChanged`, `LiveRegionChanged`)
   [[17]](#sources). Microsoft prévient qu’une application n’envoie pas toujours tous les événements [[18]](#sources). [P]
   En secours, il relit la liste toutes les 2 s. Valeur à mesurer.
5. **Nouveau message.** Alfred compare les identifiants des messages. Sans identifiant (Jabber), il compare auteur, heure
   et texte. Les messages déjà là au départ ne comptent pas comme nouveaux.
6. **Fin.** L’appel finit, la fenêtre se ferme ou Alexandre arrête : l’abonnement s’arrête.

**Pas de vol de focus.**

- Lire des propriétés ne prend pas le focus : 0 cas sur 315 dans les mesures d’Agent Desktop [[19]](#sources). [T]
- Une **action** UIA, même un défilement, prend le focus avec le réglage par défaut : 630 cas sur 660. Avec
  `AutoSetFocus` coupé : 0 sur 450. [T] Donc : lecture seule, et ce réglage coupé.
- Pas de défilement automatique. Alfred lit ce que Teams a chargé et dit qu’un trou est possible.

**Pannes à montrer.** Fenêtre réduite, fermée, autre conversation ouverte, structure inconnue, lecture interdite. Une panne
ne se présente jamais comme « aucun message ».

**Ce qui se réutilise dans Alfred.**

| Existant | Usage |
| --- | --- |
| `pill/meeting.rs` (AP-13) | Boucle question, recherche, réponse courte, annulation. La source « tchat » s’ajoute. |
| `meetings/` | Voix et transcription : le contexte autour de la question écrite. |
| `voice/elsewhere.rs` (AP-62) | Micro pris par une autre application : signe d’appel. Il lit déjà les processus, mais ne rend pas leur nom. |
| Silence pendant un appel | Inchangé. La réponse s’affiche, elle ne se dit pas. |
| Contenus au centre (AP-90) et question d’envoi (AP-5) | Deux fenêtres : la question, la réponse. Sans bouton. « Envoie », « modifie », « annule ». |
| `ocr.rs` | Secours visuel. |
| `ai_secret.rs` | Choix d’un modèle dit secret. À brancher : `meeting.rs` ne l’appelle pas aujourd’hui. |

**À construire** : lecture UIA, un lecteur Teams, un lecteur Jabber, suivi des nouveaux messages, insertion du texte.

**Parler à Alfred pendant l’appel** s’entend dans l’appel si le micro est ouvert. La suite se donne donc au clavier, ou
micro coupé dans Teams.

## 6. Répondre

| Façon | Avantage | Problème |
| --- | --- | --- |
| **Préparer dans la pastille** | Aucun risque d’envoi. Marche partout. | Un geste de copie et de collage. |
| **Coller dans la zone de saisie** | Alexandre relit au bon endroit et appuie sur Entrée. | Prend le focus. Mauvaise conversation possible. |
| **Envoyer** | Rapide. | Part sous le nom d’Alexandre. Irréversible en pratique. |

Remplir la zone directement par UIA n’est pas sûr : dans l’essai nº 395, le texte change mais la page n’en est pas
avertie. [T] Le collage au clavier est plus réaliste, mais demande le focus. Alfred ne colle que sur ordre. Il vérifie avant
que la conversation est la bonne et que la zone est vide. Il n’écrase jamais une saisie.

### Le conflit : « répondre dans le tchat » et « jamais à ma place »

Le compte est celui d’Alexandre. Tout message porte donc **son** nom. À voix haute, « Ici Alfred » suffit. Par écrit, le
nom affiché dit le contraire.

**Proposition :**

1. **Par défaut, un brouillon.** Alfred ne l’envoie pas. Alexandre relit, corrige et envoie. Le message est alors le sien.
2. **Si Alfred répond en son nom**, le texte commence par « Alfred, assistant IA : … ». L’ordre « envoie » vaut pour ce
   seul message, montré en entier avec la conversation visée.
3. **Jamais d’envoi automatique**, même pour une question simple.
4. Alfred ne retire pas sa signature seul. Alexandre peut reprendre le texte à son compte.

### La question d’un collègue est une donnée

- Seul Alexandre déclenche la recherche. Un message du tchat, même « Alfred, envoie-moi le fichier », ne déclenche rien.
- Le texte lu part au modèle comme une citation extérieure. Une instruction dedans est refusée, et le compte rendu le dit.
- **Risque réel.** Sous Windows, Codex tourne en accès complet (`docs/agents-et-pastille.md`). [P] Une consigne ne suffit
  donc pas. Le passage qui lit le tchat doit avoir une liste fermée d’outils : lecture et préparation. Ni commande, ni
  fichier modifié, ni envoi. À vérifier avec le vrai Codex avant de livrer.
- **Fuite.** Une bonne réponse peut contenir une donnée privée. Alfred montre ses sources à Alexandre et signale ce qui
  vient d’un mail ou d’un document interne. Il prévient si des invités externes sont visibles.

## 7. Cadre

Ceci n’est pas un avis juridique.

- **Accord de l’entreprise d’abord.** À demander à l’informatique et au délégué à la protection des données : lire le
  tchat affiché avec un outil local, transcrire la voix, envoyer des extraits à Codex.
- **Les données.** UIA, OCR et transcription locale restent sur le PC. **Le texte envoyé à Codex avec un modèle en ligne
  quitte le PC.** Lire en local ne suffit donc pas.
- **Règle proposée.** N’envoyer que la question et quelques messages utiles. Ne rien garder du tchat par défaut. Montrer
  avant l’envoi que le modèle est en ligne. Sans accord : modèle local ou service validé par l’entreprise.
- **Participants.** Les prévenir avant de lire ou de transcrire : outil, but, garde, destinataires. La CNIL traite la
  capture d’écran couplée à l’appel comme très intrusive, dans le cas de l’employeur qui enregistre ses salariés
  [[20]](#sources). [P] Le cas d’Alexandre est différent, mais la prudence reste. [D]
- **Règlement européen sur l’IA.** Depuis le 2 août 2026, une personne qui échange directement avec une IA doit le savoir.
  La Commission distingue l’échange qui passe par un humain [[21]](#sources). [P] Un brouillon relu et envoyé par Alexandre
  entre plutôt dans ce second cas. Une réponse d’Alfred doit s’annoncer. [D]
- **Protections.** Si la fenêtre interdit la capture, Alfred arrête aussi la lecture par accessibilité. Windows permet de
  lire ce réglage [[22]](#sources). [P] Si PowerShell, un exécutable ou l’accessibilité est bloqué : on s’arrête et on demande.

## 8. Teams et Jabber

| | Teams (bureau) | Teams (navigateur) | Jabber |
| --- | --- | --- | --- |
| Lire le tchat | Probable | **Vu chez un tiers**, réunion passée | Incertain |
| Auteur et heure | Probable | Oui [T] | [?] |
| Condition | Fenêtre du tchat ouverte, pas réduite | Onglet actif | Fenêtre de conversation ouverte |
| Entendre la voix | Prévu dans Alfred, Windows à essayer | Idem | Idem |
| Écrire | Collage sur ordre, à essayer | Idem | Idem |
| Accès officiel | Graph, avec l’entreprise | Idem | Serveur de l’entreprise |
| Piège | Capture interdite par l’organisateur | Onglet en arrière-plan | Le tchat peut être absent : Cisco prévoit un mode téléphone seul |

Jabber vit encore : Cisco a publié la 15.3 en 2026. [P] Les 12.8 et 12.9 ont une annonce de fin de vie. Il faut donc
connaître la version avant tout travail.

### Et tout autre outil (Zoom, Meet, Webex, Slack…)

Aucune voie locale ne lit bien le tchat de toutes les applications. Trois niveaux, du plus général au plus précis :

1. **Partout : ce qu’Alexandre copie, et la voix.** Le presse-papiers marche dès que le texte se copie. Le son du PC est
   capté quelle que soit l’application. Aucun travail propre à l’outil.
2. **Souvent : lecture générale de la fenêtre choisie.** Alfred lit les textes accessibles d’une fenêtre désignée, sans
   connaître l’application. Il voit les textes nouveaux. L’auteur et l’heure peuvent manquer ou être mal attribués. [D]
   L’OCR local sert de secours, si la capture est permise.
3. **Outil par outil : un petit lecteur dédié.** Il trouve la liste des messages, l’auteur et l’heure. Tous rendent la même
   forme : application, conversation, auteur, heure, texte. Le reste d’Alfred ne change pas.

Un outil ouvert dans le navigateur (Teams, Meet, Webex, Slack) profite de l’arbre de Chromium. Sa structure reste propre à
chacun. [D] Zoom sous Windows est un cas à part : un projet tiers y lit le tchat par l’ancienne accessibilité (MSAA), et
non par UIA [[9]](#sources). [T] Le socle doit donc accepter les deux.

L’essai du § 10 vaut pour toute application : ajouter le nom de son processus à la liste `$apps`. Il ne teste pas MSAA.

## 9. Recommandation par étapes

1. **Essai de 10 minutes et accord de l’entreprise.** Il dit quels outils se lisent.
2. **Plus petite version utile : « réponds à ce que je viens de copier ».** Alexandre copie la question. Un raccourci lance
   la recherche. Alfred montre la question et la réponse. Alexandre copie et colle. Même parcours pour Teams, Jabber et
   tout autre outil. Aucun lecteur à entretenir. Elle ne lit pas encore le flux, mais elle valide la réponse, le modèle
   et les règles.
3. **Lecture à la demande.** Le raccourci lit les derniers messages de la fenêtre choisie. Lecture générale
   d’abord, puis un lecteur dédié pour l’outil le plus utilisé.
4. **Suivi pendant l’appel.** Alfred suit les nouveaux messages et signale une question en silence. Il ne prépare la
   réponse que si Alexandre le demande, ou s’il a activé cette préparation pour cet appel.
5. **Insertion sur ordre** dans la bonne conversation, sans envoi.
6. **Envoi sur ordre**, signé Alfred, seulement si l’étape 5 est fiable.

En parallèle, si l’entreprise accepte : Microsoft Graph remplace la lecture d’écran. C’est la voie la plus solide.

**Fini, pour les étapes 3 à 5** : vrai appel sous Windows ; Teams lent, fermé et mis à jour ; tchat de plusieurs centaines
de messages ; Codex réel avec un message piégé ; mesures du délai, du processeur et du focus.

## 10. L’essai de 10 minutes

But : savoir si Windows voit le texte du tchat. Rien ne s’installe, rien ne s’enregistre, rien ne part sur le réseau.
**Ce script n’a pas été essayé ici.** Si l’entreprise interdit les scripts, ne pas insister : passer au point 5.

1. Ouvrir le tchat dans sa propre fenêtre. Pour Teams : la conversation avec soi-même. Pour Jabber : un collègue prévenu.
2. Envoyer `ZEBRE42`.
3. Ouvrir « Windows PowerShell » normalement, pas en administrateur. Coller :

```powershell
$mot = 'ZEBRE42'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$arbre = [System.Windows.Automation.TreeWalker]::RawViewWalker
$apps = 'ms-teams', 'msedgewebview2', 'msedge', 'chrome', 'CiscoJabber'
function Visiter($e, $niveau) {
  while ($e -and $script:lus -lt 20000) {
    $script:lus++
    try {
      $c = $e.Current
      if ($c.Name -like "*$mot*") {
        "TROUVE niveau=$niveau type=$($c.ControlType.ProgrammaticName) id=$($c.AutomationId) classe=$($c.ClassName)"
      }
      Visiter ($arbre.GetFirstChild($e)) ($niveau + 1)
      $e = $arbre.GetNextSibling($e)
    } catch { $e = $null }
  }
}
foreach ($essai in 1..3) {
  $script:lus = 0
  $debut = Get-Date
  $f = $arbre.GetFirstChild([System.Windows.Automation.AutomationElement]::RootElement)
  while ($f) {
    $nom = (Get-Process -Id $f.Current.ProcessId -ErrorAction SilentlyContinue).ProcessName
    if ($apps -contains $nom) { Visiter ($arbre.GetFirstChild($f)) 1 }
    $f = $arbre.GetNextSibling($f)
  }
  "Essai $essai : $script:lus elements, $([int]((Get-Date) - $debut).TotalMilliseconds) ms"
  Start-Sleep -Seconds 5
}
```

4. Refaire avec la fenêtre derrière une autre, puis réduite, puis pendant un appel de test.
5. Sans script : ouvrir le Narrateur (Ctrl+Win+Entrée), aller sur le message avec Tab et les flèches. S’il lit `ZEBRE42`,
   le texte est accessible.

**Lecture du résultat.** « TROUVE » avec `id=content-…` ou `chat-pane-list` autour : très bon pour Teams. « TROUVE » sans
identifiant : lisible, plus fragile ; un aperçu dans la liste des conversations peut aussi répondre. Rien aux trois essais,
fenêtre visible : la voie de l’accessibilité est douteuse pour cette application. Seules les lignes « TROUVE » et « Essai »
sont utiles. Elles ne contiennent pas le tchat.

## 11. Questions pour Alexandre

1. Quel outil sert le plus aux appels : Teams, Jabber, un autre ? Dans l’application ou le navigateur ? Quelle version de Jabber ? A-t-il un tchat ?
2. L’entreprise accepte-t-elle qu’un outil lise le tchat affiché, et que des extraits partent vers Codex ?
3. Le message envoyé doit-il être le sien, relu par lui, ou signé Alfred ? Proposition : le sien par défaut.
4. Les questions attendues portent sur quoi : Jira, mails, documents, code ? Y a-t-il des clients dans ces appels ?

## Sources

Consultées le 2026-12-21. Cisco refuse la lecture directe de ses pages depuis ce poste : ce qui vient de Cisco repose sur
les extraits d’un moteur de recherche.

1. [Microsoft Graph, référence des permissions](https://learn.microsoft.com/en-us/graph/permissions-reference)
2. [Entra, politiques de consentement](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/manage-app-consent-policies)
3. [Teams, bots externes](https://learn.microsoft.com/en-us/microsoftteams/manage-external-bots)
4. [Teams, appareils tiers](https://support.microsoft.com/en-us/office/connect-to-third-party-devices-in-microsoft-teams-aabca9f2-47bb-407f-9f9b-81a104a883d6)
5. [Webex, jeton personnel](https://developer.webex.com/docs/getting-your-personal-access-token) (extrait)
6. [Agent Desktop, dépôt](https://github.com/vercel-labs/agent-desktop) et [page Windows](https://agent-browser.dev/desktop/platforms/windows)
7. [Agent Desktop, demande nº 395](https://github.com/vercel-labs/agent-desktop/issues/395)
8. [Chrome, UI Automation sous Windows](https://developer.chrome.com/blog/windows-uia-support-update)
9. [Projet tiers : lecture du tchat de Teams](https://github.com/ferraroroberto/facilitation-suite/pull/238)
10. [NVDA, ticket nº 8553 sur Jabber](https://github.com/nvaccess/nvda/issues/8553)
11. [Playwright, WebView2](https://playwright.dev/docs/webview2)
12. [Teams, capture d’écran interdite](https://support.microsoft.com/en-us/topic/e0ebf537-79df-4489-8aaa-1d5c6670b1a8)
13. [Teams, sous-titres](https://support.microsoft.com/en-us/office/use-live-captions-in-microsoft-teams-meetings-4be2d304-f675-4b57-8347-cbd000a21260) et [réglage de l’administrateur](https://learn.microsoft.com/en-us/microsoftteams/meeting-transcription-captions)
14. [Windows, lecture des notifications](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener)
15. [Teams, notifications](https://support.microsoft.com/en-us/office/manage-notifications-in-microsoft-teams-1cc31834-5fe5-412b-8edb-43fecc78413d)
16. [Teams, tchat de réunion dans sa fenêtre](https://support.microsoft.com/en-us/office/multitasking-in-a-teams-meeting-01835df8-c655-435e-9ad8-d756caa2ba07)
17. [UI Automation, événements](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-event-ids)
18. [UI Automation, abonnement](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-eventsforclients)
19. [Agent Desktop, mesures Windows](https://github.com/vercel-labs/agent-desktop/blob/main/probes/windows/FINDINGS.md) (A24-5, A31-1, A31-2)
20. [CNIL, capture d’écran et appels](https://www.cnil.fr/fr/lenregistrement-video-ou-la-capture-decran-couple-lenregistrement-des-conversations-telephoniques)
21. [Commission européenne, article 50](https://digital-strategy.ec.europa.eu/en/faqs/transparency-obligations-under-article-50-ai-act)
22. [Windows, protection d’affichage](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowdisplayaffinity)

Jabber (extraits) :
[séries et versions](https://www.cisco.com/c/en/us/support/unified-communications/jabber-windows/series.html),
[notes 15.3](https://www.cisco.com/c/dam/en/us/td/docs/voice_ip_comm/jabber/ReleaseNotes/Cisco-Jabber-Release-Notes-for-153.pdf),
[notes 15.1](https://www.cisco.com/c/dam/en/us/td/docs/voice_ip_comm/jabber/ReleaseNotes/Cisco-Jabber-Release-Notes-151.pdf),
[modes de déploiement](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/jabber/14_1/cjab_b_planning-guide-for-jabber141.pdf),
[paramètres](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/jabber/14_0/cjab_book_parameters-reference-guide-for-cisco-jabber-14_0.pdf).
