// L'heure du serveur dans la barre du haut : son nom et son heure à l'image près, dans son fuseau.
// L'écart avec l'horloge du navigateur est mesuré au serveur (aller-retour compté pour moitié) ;
// le dessin est celui de la bibliothèque commune.
import { useEffect, useRef, useState } from 'react';
import { ServerClock as Clock, t } from '@strata/ui';
import { api } from './api';

export function ServerClock({ name }: { name: string }) {
  const offset = useRef(0);
  const [tz, setTz] = useState<string | undefined>(undefined);
  // L'écart avec le serveur et son fuseau : au départ, puis chaque minute.
  useEffect(() => {
    let alive = true;
    const measure = async () => {
      try {
        const t0 = Date.now();
        const me = await api<{ now?: number; timezone?: string | null }>('GET', '/api/me');
        const t1 = Date.now();
        if (!alive) return;
        if (me.now) offset.current = me.now - (t0 + t1) / 2;
        if (me.timezone) setTz(me.timezone);
      } catch {
        /* l'heure du navigateur en attendant */
      }
    };
    void measure();
    const id = setInterval(() => void measure(), 60_000);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, []);
  return <Clock name={name} now={() => Date.now() + offset.current} tz={tz} title={t('Server time')} />;
}
