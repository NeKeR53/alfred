# Rappeler à une date ou autour d’un rendez-vous
Quand : « mardi à 9 h 50 », « le 5 janvier », « 10 minutes avant chaque réunion », « après mon rendez-vous », « quand une réunion change ».

Une automatisation va à l’agent dont c’est le métier (`owner`) : il la montre dans sa liste. Pour « dans 10 minutes », prends `alfred desk`. `wait_for_event` sert à attendre un événement, pas une date.

## Étapes

1. Une date : `{"kind": "once", "at": "2027-01-05T09:50"}`, heure locale ou avec un décalage (`+01:00`).
2. Un rendez-vous : `{"kind": "calendar", "source": "<agent>/scripts/agenda.ts", "minutes": -10}`. La source est un script gardé qui reçoit `{ from, to }` et rend `{ events: [{ id, title, start, end, allDay?, cancelled?, guests?, place?, link? }] }`. Chaque occurrence a son `id`. Il lève une erreur quand la lecture échoue : une liste vide voudrait dire « tout est annulé ».
3. Essaie la source : `alfred run <agent>/scripts/agenda.ts --input @fenetre.json`, avec `{"from": "…", "to": "…"}`.
4. `alfred create_automation --json "@<fichier>"`.
5. Compte rendu : quand elle part, et « quand je suis ouvert » (fermé, rien ne part).

## Exemple complet : une date

`{"name": "Appeler le garage", "trigger": {"kind": "once", "at": "2027-01-05T09:50"}, "action": {"kind": "steps", "steps": [{"capability": "shell.notify", "input": {"title": "Appelle le garage"}}]}}`

`lateMinutes` : retard accepté après une veille ou une fermeture. Partie, elle est « Faite » ; une nouvelle date future la réactive.

## Exemple complet : un agenda Google

`<agent>/scripts/agenda.ts` :

```js
// Source d’agenda. input : { from, to }
const r = await api.skills.gog(["calendar", "events", "primary", "--account", "moi@exemple.fr", "--from", input.from, "--to", input.to, "--max", "250", "--all-pages", "--json", "--no-input", "--readonly"]);
if (r.code !== 0) throw new Error(r.stderr);
return {
  events: (r.json.events ?? []).map((e) => ({
    id: e.id,
    title: e.summary ?? "",
    start: e.start.dateTime ?? e.start.date,
    end: e.end.dateTime ?? e.end.date,
    allDay: !e.start.dateTime,
    cancelled: e.status === "cancelled",
    guests: (e.attendees ?? []).filter((a) => !a.self && !a.resource).map((a) => a.email),
    place: e.location,
    link: e.hangoutLink ?? e.htmlLink,
  })),
};
```

`{"name": "Avant chaque réunion", "trigger": {"kind": "calendar", "source": "<agent>/scripts/agenda.ts", "minutes": -10, "withGuests": true}, "action": {"kind": "steps", "steps": [{"capability": "shell.notify", "input": {"title": "$event.title", "description": "Dans 10 minutes."}}]}}`

- `minutes` : négatif avant, positif après ; `anchor` : `start` (défaut) ou `end`.
- `event` : un seul rendez-vous, par son `id`. `title` : un mot du titre. `allDay: true` : les journées entières aussi. `lateMinutes` : retard accepté.
- `"on": "change"` : part quand un rendez-vous est ajouté, déplacé, modifié ou annulé ; `$event` vaut `{ change, before, event }`. Sinon `$event` est le rendez-vous entier.
- La source est relue toutes les 5 minutes et juste avant un départ.
