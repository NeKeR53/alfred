# Vidéos d’internet dans la grande vue : étude (AP-179)

Étude seule, le 2026-12-28. Aucun code. Aujourd’hui, un lien YouTube ou web s’ouvre dehors (AP-166).

## Un fichier mp4 en https

La politique de sécurité de la vue n’accepte que `alfred-view:` pour un son ou une vidéo (`media-src`).

| Voie | Effet | Avis |
| --- | --- | --- |
| Ajouter `https:` à `media-src` | La vue charge n’importe quelle adresse écrite par un agent ou une page. Elle révèle l’adresse IP au serveur. | Non |
| Relais par le cœur, derrière `alfred-view` | La vue garde sa politique. Le cœur lit par morceaux (`Range`), avec délais et messages d’erreur. | **Oui** |

Le relais demande un serveur qui accepte `Range`. Sans lui, l’avance est lente ou impossible. Coût estimé : une journée,
avec les essais d’un service lent, absent et très gros.

## Un lecteur YouTube intégré

### Ce que YouTube impose

- Le lecteur doit s’identifier par l’en-tête HTTP `Referer`. Sans lui : **erreur 153**. Dans une application de bureau,
  l’en-tête est vide par défaut ([fonctions minimales](https://developers.google.com/youtube/terms/required-minimum-functionality),
  [API du lecteur](https://developers.google.com/youtube/iframe_api_reference)).
- Rien devant le lecteur : ni bouton, ni cadre, ni sous-titre d’Alfred. Les boutons sont ceux de YouTube.
- Taille : 200 × 200 px au moins. 480 × 270 recommandé.
- Lecture lancée par l’application : seulement quand plus de la moitié du lecteur est visible.
- La publicité reste. L’application ne la bloque pas, ne la remplace pas et ne la masque pas
  ([règles des développeurs](https://developers.google.com/youtube/terms/developer-policies)).
- Pas de cadres imbriqués pour contourner une règle ou cacher la source (même page des règles, révision de 2026).

### Dans Tauri 2

- CSP : `frame-src` devrait ajouter `https://www.youtube-nocookie.com` (aujourd’hui : `alfred-page:` seul).
- macOS : l’origine de la vue est `tauri://localhost`. Ce n’est pas une origine web. L’erreur 153 est probable.
  **Non essayé.**
- Windows (WebView2) : l’origine est `http://tauri.localhost` (`useHttpsScheme` absent). Le `Referer` peut partir.
  **Non essayé.** Changer `useHttpsScheme` change l’origine et perd le stockage de la vue
  ([configuration Tauri](https://v2.tauri.app/reference/config/)).
- Le greffon [`localhost`](https://v2.tauri.app/plugin/localhost/) donnerait une origine web. Tauri le déconseille pour
  la sécurité.
- Voie propre à essayer : une vue web séparée, posée par le cœur, qui charge le lecteur avec l’en-tête `Referer` écrit.
  C’est la technique que YouTube donne pour les applications. Elle n’a aucun accès à Alfred.

### Pilotage à la voix

Le pilotage passe par l’API IFrame de YouTube : lecture, pause, instant, durée. Il faut une page hôte qui parle au
lecteur. Les ordres et le silence d’Alfred d’AP-179 restent les mêmes. La publicité ne se pilote pas : « va à deux
minutes » attend sa fin. Le son de la publicité compte comme le son de la vidéo.

## Recommandation

1. **mp4 en https** : le faire, par le relais du cœur. Environ une journée.
2. **YouTube** : d’abord un essai d’une journée de la vue séparée, sur Mac et sur Windows, pour voir l’erreur 153. S’il
   passe : trois à cinq jours de plus (vue, page hôte, ordres, mise en page sans rien devant le lecteur, dessin dans
   socle-ui). S’il échoue : garder l’ouverture dehors.
