/** Une carte de la pile, nommée : une question par son identifiant, une nouvelle par son numéro. */
import type { PillNotice } from "./core";

export const noticeId = (notice: PillNotice) => (notice.card === "question" ? notice.question.id : notice.id);
