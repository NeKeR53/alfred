import { db } from "@alfred/sdk";

interface Contact {
  id: string;
  nom: string;
  ville: string;
  naissance: string;
}

export default async function () {
  return db.query<Contact>("SELECT id, nom, ville, naissance FROM contacts_contacts ORDER BY nom");
}
