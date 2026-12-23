import { client } from "@alfred/sdk";

interface Billet {
  id: number;
  titre: string;
  etat: string;
  ouvert_le: string;
}

export default async function () {
  const { body } = await client("guichet").get<Billet[]>("/billets");
  return body;
}
