/** L’heure, rafraîchie régulièrement : « il y a 3 min » avance seul (page Activité, fiche d’un module). */
import { useEffect, useState } from "react";

export function useNow(every = 30_000) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(timer);
  }, [every]);
  return now;
}
