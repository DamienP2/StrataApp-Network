// Maquette seulement : le choix de la proposition montrée pour le plan multicast (sans défilement
// horizontal), et son sélecteur flottant.
import { useSyncExternalStore } from 'react';
import { Segmented } from '@strata/ui';

export type Variant = 'stack' | 'rows' | 'now';

let current: Variant = 'stack';
const subs = new Set<() => void>();

export function setVariant(v: Variant) {
  current = v;
  subs.forEach((f) => f());
}

export const useVariant = () =>
  useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => subs.delete(f);
    },
    () => current,
  );

/** Le sélecteur, en bas à droite, sur la page Multicast seulement. */
export function VariantSwitch({ show }: { show: boolean }) {
  const v = useVariant();
  if (!show) return null;
  return (
    <div className="mq-variant">
      <Segmented<Variant>
        value={v}
        onChange={setVariant}
        options={[
          { value: 'stack', label: 'A/B empilés' },
          { value: 'rows', label: 'Une ligne par essence' },
          { value: 'now', label: 'Actuel' },
        ]}
      />
    </div>
  );
}
