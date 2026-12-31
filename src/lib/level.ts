/** Niveau du micro (RMS) ramené entre 0 et 1 : la voix parlée tourne autour de 0,05 à 0,2. */
export function levelOf(rms: number): number {
  if (!Number.isFinite(rms) || rms <= 0) return 0;
  return Math.min(1, Math.sqrt(rms * 5));
}
