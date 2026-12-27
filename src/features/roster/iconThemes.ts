/** « Proche : sport » (AP-164) : les icônes voisines d’une recherche, par thème. Mots sans accent, au singulier. */
export const THEMES = {
  sport: {
    words: "badminton sport tennis foot football volley ballon musculation gym match tournoi volant raquette",
    icons: "shuttlecock trophy medal volleyball dumbbell timer goal bike",
  },
  cooking: {
    words: "cuisine cuisiner repas recette restaurant manger nourriture",
    icons: "chef-hat utensils cooking-pot salad pizza croissant coffee apple",
  },
  travel: {
    words: "voyage vacance avion train hotel trajet",
    icons: "plane train-front car bike map luggage hotel compass",
  },
  work: {
    words: "travail bureau reunion projet tache",
    icons: "briefcase calendar clipboard-list presentation square-kanban laptop building-2 users",
  },
  home: {
    words: "maison logement menage meuble jardin",
    icons: "house sofa lamp key-round washing-machine bed wrench shopping-cart",
  },
  health: {
    words: "sante medecin medicament hopital",
    icons: "heart-pulse stethoscope pill hospital syringe activity apple thermometer",
  },
  money: {
    words: "argent budget banque facture compta impot",
    icons: "wallet coins receipt piggy-bank landmark credit-card euro chart-line",
  },
  nature: {
    words: "nature plante animal jardin foret chien chat",
    icons: "sprout leaf tree-pine flower-2 paw-print sun bird fish",
  },
  music: {
    words: "musique audio son podcast voix",
    icons: "music headphones mic radio guitar piano speaker disc-3",
  },
  talk: {
    words: "message mail courrier discussion appel telephone",
    icons: "mail message-square phone send inbox bell at-sign mailbox",
  },
} as const;

export type Theme = keyof typeof THEMES;
