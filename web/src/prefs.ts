// Ce que Network garde dans le navigateur, par utilisateur (l'ordre et le tri des colonnes) :
// chacun retrouve sa page comme il l'a laissée. Rien n'est gardé en navigation privée.
import { useState } from 'react';
let user = '';

/** L'utilisateur connecté (avant de lire ou d'écrire). */
export function setPrefUser(u: string) {
  user = u;
}

const key = (k: string) => `network.${user}.${k}`;

export function getPref(k: string): string | null {
  try {
    return localStorage.getItem(key(k));
  } catch {
    return null;
  }
}

export function setPref(k: string, v: string | null) {
  try {
    if (v == null) localStorage.removeItem(key(k));
    else localStorage.setItem(key(k), v);
  } catch {
    /* navigation privée : rien de gardé */
  }
}

/** Une préférence gardée (JSON), comme un état React ; `null` l'efface. */
export function usePref<T>(k: string, init: T): [T, (v: T | null) => void] {
  const [v, setV] = useState<T>(() => {
    try {
      const raw = getPref(k);
      return raw == null ? init : (JSON.parse(raw) as T);
    } catch {
      return init;
    }
  });
  const set = (x: T | null) => {
    setPref(k, x == null ? null : JSON.stringify(x));
    setV(x == null ? init : x);
  };
  return [v, set];
}
